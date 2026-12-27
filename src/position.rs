use std::cell::OnceCell;

use crate::attacks;
use crate::bitboard::Bitboard;
use crate::types::{Colour, Move, MoveKind, Piece, PieceType, Square};
use crate::zobrist;

pub const START_FEN: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

const MAX_PIECES: usize = 32;
const RULE50_KEY_START: u32 = 14;
const RULE50_KEY_STEP: u32 = 8;

const fn castling_bit(us: Colour, kingside: bool) -> u8 {
    1 << castling_index(us, kingside)
}

const fn castling_index(us: Colour, kingside: bool) -> usize {
    us.index() * 2 + !kingside as usize
}

fn castled_squares(us: Colour, kingside: bool) -> (Square, Square) {
    let (king_file, rook_file) = if kingside { (6, 5) } else { (2, 3) };
    (
        Square::new(king_file, 0).relative(us),
        Square::new(rook_file, 0).relative(us),
    )
}

#[derive(Clone, Copy, Debug)]
struct Pins {
    blockers: Bitboard,
    pinners: Bitboard,
}

#[derive(Clone, Copy, Debug)]
pub struct CheckSquares {
    pawn: Bitboard,
    knight: Bitboard,
    bishop: Bitboard,
    rook: Bitboard,
}

impl CheckSquares {
    pub fn of(&self, kind: PieceType) -> Bitboard {
        match kind {
            PieceType::Pawn => self.pawn,
            PieceType::Knight => self.knight,
            PieceType::Bishop => self.bishop,
            PieceType::Rook => self.rook,
            PieceType::Queen => self.bishop | self.rook,
            PieceType::King => Bitboard::EMPTY,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Placed {
    pub piece: Piece,
    pub sq: Square,
}

// All pieces leave before any arrive, because a Chess960 king and rook can swap
// squares.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Change {
    pub left: Placed,
    pub also_left: Option<Placed>,
    pub arrived: Placed,
    pub also_arrived: Option<Placed>,
}

#[derive(Clone, Copy, Debug)]
struct Visit {
    key: u64,
    repetition: i32,
}

#[derive(Clone, Debug)]
pub struct Line(Vec<Visit>);

impl Line {
    // The distance in plies to the previous occurrence, or zero if there is none.
    // It is negative if that occurrence was already a repetition.
    fn repetition(&self, key: u64, reversible_plies: u32) -> i32 {
        let current = self.0.len();
        (4..=reversible_plies as usize)
            .step_by(2)
            .find_map(|distance| {
                let visit = self.0[current - distance];
                let distance = distance as i32;
                (visit.key == key).then_some(if visit.repetition == 0 {
                    distance
                } else {
                    -distance
                })
            })
            .unwrap_or(0)
    }
}

#[derive(Clone, Debug)]
pub struct Position {
    by_type: [Bitboard; 6],
    by_colour: [Bitboard; 2],
    board: [Option<Piece>; 64],
    key: u64,
    checkers: Bitboard,
    height: u32,
    rule50: u32,
    plies_from_null: u32,
    repetition: i32,
    side_to_move: Colour,
    ep_square: Option<Square>,
    castling_rights: u8,
    castling_rooks: [Square; 4],
    pins: [OnceCell<Pins>; 2],
    check_squares: OnceCell<CheckSquares>,
    change: Option<Change>,
}

impl Position {
    pub fn side_to_move(&self) -> Colour {
        self.side_to_move
    }

    pub fn piece_on(&self, sq: Square) -> Option<Piece> {
        self.board[sq.index()]
    }

    pub fn moved_piece(&self, m: Move) -> Piece {
        self.piece_on(m.src()).expect("a move starts on a piece")
    }

    pub fn occupied(&self) -> Bitboard {
        self.by_colour[0] | self.by_colour[1]
    }

    pub fn colour(&self, colour: Colour) -> Bitboard {
        self.by_colour[colour.index()]
    }

    pub fn kind(&self, kind: PieceType) -> Bitboard {
        self.by_type[kind.index()]
    }

    pub fn pieces(&self, colour: Colour, kind: PieceType) -> Bitboard {
        self.colour(colour) & self.kind(kind)
    }

    pub fn king(&self, colour: Colour) -> Square {
        self.pieces(colour, PieceType::King).first()
    }

    fn rook_sliders(&self) -> Bitboard {
        self.kind(PieceType::Rook) | self.kind(PieceType::Queen)
    }

    fn bishop_sliders(&self) -> Bitboard {
        self.kind(PieceType::Bishop) | self.kind(PieceType::Queen)
    }

    pub fn checkers(&self) -> Bitboard {
        self.checkers
    }

    // What the last move did to the board. The first position of a line and the
    // position after a null move have no change.
    pub fn change(&self) -> Option<Change> {
        self.change
    }

    pub fn in_check(&self) -> bool {
        self.checkers.any()
    }

    pub fn ep_square(&self) -> Option<Square> {
        self.ep_square
    }

    pub fn rule50(&self) -> u32 {
        self.rule50
    }

    pub fn has_castling_rights(&self) -> bool {
        self.castling_rights != 0
    }

    pub fn has_non_pawn_material(&self, colour: Colour) -> bool {
        let others = self.kind(PieceType::Pawn) | self.kind(PieceType::King);
        (self.colour(colour) & !others).any()
    }

    pub fn is_capture(&self, m: Move) -> bool {
        (self.piece_on(m.dst()).is_some() && !m.is_castling()) || m.is_en_passant()
    }

    pub fn key(&self) -> u64 {
        mix_rule50(self.key, self.rule50)
    }

    // Exact for ordinary moves only. A wrong guess costs one useless prefetch.
    pub fn key_after(&self, m: Move) -> u64 {
        let (src, dst) = (m.src(), m.dst());
        let piece = self.moved_piece(m);
        let key =
            self.key ^ zobrist::KEYS.side ^ zobrist::piece(piece, src) ^ zobrist::piece(piece, dst);
        match self.piece_on(dst) {
            Some(captured) => key ^ zobrist::piece(captured, dst),
            None => mix_rule50(key, self.rule50 + 1),
        }
    }

    fn pins(&self, colour: Colour) -> &Pins {
        self.pins[colour.index()].get_or_init(|| self.find_pins(colour))
    }

    fn find_pins(&self, colour: Colour) -> Pins {
        let king = self.king(colour);
        let snipers = ((attacks::rook(king, Bitboard::EMPTY) & self.rook_sliders())
            | (attacks::bishop(king, Bitboard::EMPTY) & self.bishop_sliders()))
            & self.colour(!colour);
        let occupied = self.occupied() ^ snipers;
        let mut pins = Pins {
            blockers: Bitboard::EMPTY,
            pinners: Bitboard::EMPTY,
        };
        for sniper in snipers {
            let between = attacks::between(king, sniper) & occupied;
            if between.any() && !between.many() {
                pins.blockers |= between;
                if between.overlaps(self.colour(colour)) {
                    pins.pinners |= Bitboard::of(sniper);
                }
            }
        }
        pins
    }

    pub fn blockers(&self, colour: Colour) -> Bitboard {
        self.pins(colour).blockers
    }

    pub fn check_squares(&self) -> &CheckSquares {
        self.check_squares.get_or_init(|| {
            let them = !self.side_to_move;
            let king = self.king(them);
            let occupied = self.occupied();
            CheckSquares {
                pawn: attacks::pawn(them, king),
                knight: attacks::knight(king),
                bishop: attacks::bishop(king, occupied),
                rook: attacks::rook(king, occupied),
            }
        })
    }

    fn slider_attackers(&self, sq: Square, occupied: Bitboard) -> Bitboard {
        (attacks::rook(sq, occupied) & self.rook_sliders())
            | (attacks::bishop(sq, occupied) & self.bishop_sliders())
    }

    fn attackers(&self, sq: Square, occupied: Bitboard) -> Bitboard {
        (attacks::pawn(Colour::Black, sq) & self.pieces(Colour::White, PieceType::Pawn))
            | (attacks::pawn(Colour::White, sq) & self.pieces(Colour::Black, PieceType::Pawn))
            | (attacks::knight(sq) & self.kind(PieceType::Knight))
            | (attacks::king(sq) & self.kind(PieceType::King))
            | self.slider_attackers(sq, occupied)
    }

    fn is_attacked(&self, sq: Square, occupied: Bitboard, by: Colour) -> bool {
        self.attackers(sq, occupied).overlaps(self.colour(by))
    }

    // Capturing en passant takes two pawns off one rank, so it can open a line
    // that neither pawn blocked alone.
    fn en_passant_exposes(&self, m: Move, king: Square, to: Colour) -> bool {
        let gone = Bitboard::of(m.src()) | Bitboard::of(m.dst().behind(self.side_to_move));
        let occupied = (self.occupied() ^ gone) | Bitboard::of(m.dst());
        self.slider_attackers(king, occupied)
            .overlaps(self.colour(to))
    }

    fn can_castle(&self, us: Colour, kingside: bool) -> bool {
        self.castling_rights & castling_bit(us, kingside) != 0
    }

    fn castling_rook(&self, us: Colour, kingside: bool) -> Square {
        self.castling_rooks[castling_index(us, kingside)]
    }

    fn is_castling_blocked(&self, us: Colour, kingside: bool) -> bool {
        let (king, rook) = (self.king(us), self.castling_rook(us, kingside));
        let (king_dst, rook_dst) = castled_squares(us, kingside);
        let path = attacks::between(king, king_dst) | attacks::between(rook, rook_dst);
        let movers = Bitboard::of(king) | Bitboard::of(rook);
        (path & !movers).overlaps(self.occupied())
    }

    pub fn castling_moves(&self) -> impl Iterator<Item = Move> {
        let us = self.side_to_move;
        [true, false]
            .into_iter()
            .filter(move |&kingside| {
                self.can_castle(us, kingside) && !self.is_castling_blocked(us, kingside)
            })
            .map(move |kingside| {
                let rook = self.castling_rook(us, kingside);
                Move::new(self.king(us), rook, MoveKind::Castling)
            })
    }

    fn is_castling_safe(&self, king: Square, rook: Square) -> bool {
        let us = self.side_to_move;
        let (king_dst, _) = castled_squares(us, rook > king);
        let path = attacks::between(king, king_dst) & !Bitboard::of(king);
        let rook_shields_king = self.blockers(us).contains(rook);
        !rook_shields_king
            && path
                .into_iter()
                .all(|sq| !self.is_attacked(sq, self.occupied(), !us))
    }

    pub fn is_legal(&self, m: Move) -> bool {
        let us = self.side_to_move;
        let (src, dst) = (m.src(), m.dst());
        let king = self.king(us);
        match m.kind() {
            MoveKind::EnPassant => !self.en_passant_exposes(m, king, !us),
            MoveKind::Castling => self.is_castling_safe(src, dst),
            _ if src == king => !self.is_attacked(dst, self.occupied() ^ Bitboard::of(src), !us),
            _ => !self.blockers(us).contains(src) || attacks::line(src, dst).contains(king),
        }
    }

    fn pawn_reaches(&self, src: Square, dst: Square) -> bool {
        let us = self.side_to_move;
        let empty = !self.occupied();
        let captures = attacks::pawn(us, src) & self.colour(!us);
        let once = Bitboard::of(src).push(us) & empty;
        let twice = (once & Bitboard::rank(2, us)).push(us) & empty;
        (captures | once | twice).contains(dst)
    }

    fn evades_check(&self, piece: Piece, src: Square, dst: Square) -> bool {
        let us = self.side_to_move;
        if self.checkers.is_empty() {
            return true;
        }
        if piece.kind() == PieceType::King {
            return !self.is_attacked(dst, self.occupied() ^ Bitboard::of(src), !us);
        }
        !self.checkers.many()
            && attacks::between(self.king(us), self.checkers.first()).contains(dst)
    }

    // Hash and killer moves come from other positions, so anything can be wrong
    // with them.
    pub fn is_pseudo_legal(&self, m: Move) -> bool {
        let us = self.side_to_move;
        let (src, dst) = (m.src(), m.dst());
        let Some(piece) = self.piece_on(src).filter(|piece| piece.colour() == us) else {
            return false;
        };
        let to_last_rank = Bitboard::BACK_RANKS.contains(dst);
        match (piece.kind(), m.kind()) {
            (PieceType::Pawn, MoveKind::Normal | MoveKind::Promotion(_)) => {
                to_last_rank == m.is_promotion()
                    && self.pawn_reaches(src, dst)
                    && self.evades_check(piece, src, dst)
            }
            (PieceType::Pawn, MoveKind::EnPassant) => {
                self.ep_square == Some(dst)
                    && attacks::pawn(us, src).contains(dst)
                    && self.is_legal(m)
            }
            (PieceType::King, MoveKind::Castling) => {
                let kingside = dst > src;
                self.checkers.is_empty()
                    && self.can_castle(us, kingside)
                    && self.castling_rook(us, kingside) == dst
                    && !self.is_castling_blocked(us, kingside)
            }
            (kind, MoveKind::Normal) => {
                !self.colour(us).contains(dst)
                    && attacks::piece(kind, us, src, self.occupied()).contains(dst)
                    && self.evades_check(piece, src, dst)
            }
            _ => false,
        }
    }

    pub fn is_playable(&self, m: Move) -> bool {
        self.is_pseudo_legal(m) && self.is_legal(m)
    }

    pub fn gives_check(&self, m: Move) -> bool {
        let us = self.side_to_move;
        let (src, dst) = (m.src(), m.dst());
        let check_squares = self.check_squares();
        if check_squares.of(self.moved_piece(m).kind()).contains(dst) {
            return true;
        }
        let their_king = self.king(!us);
        if self.blockers(!us).contains(src) {
            return !attacks::line(src, dst).contains(their_king) || m.is_castling();
        }
        match m.kind() {
            MoveKind::Normal => false,
            MoveKind::Promotion(to) => {
                let occupied = self.occupied() ^ Bitboard::of(src);
                attacks::piece(to, us, dst, occupied).contains(their_king)
            }
            MoveKind::EnPassant => self.en_passant_exposes(m, their_king, us),
            MoveKind::Castling => {
                let (_, rook_dst) = castled_squares(us, dst > src);
                check_squares.rook.contains(rook_dst)
            }
        }
    }

    fn change_by(&self, m: Move) -> Change {
        let us = self.side_to_move;
        let (src, dst) = (m.src(), m.dst());
        let piece = self.moved_piece(m);
        let on = |sq| self.piece_on(sq).map(|piece| Placed { piece, sq });
        let change = Change {
            left: Placed { piece, sq: src },
            also_left: None,
            arrived: Placed { piece, sq: dst },
            also_arrived: None,
        };
        match m.kind() {
            MoveKind::Normal => Change {
                also_left: on(dst),
                ..change
            },
            MoveKind::Promotion(to) => Change {
                also_left: on(dst),
                arrived: Placed {
                    piece: Piece::new(us, to),
                    sq: dst,
                },
                ..change
            },
            MoveKind::EnPassant => Change {
                also_left: on(dst.behind(us)),
                ..change
            },
            MoveKind::Castling => {
                let (king_dst, rook_dst) = castled_squares(us, dst > src);
                let rook = Piece::new(us, PieceType::Rook);
                Change {
                    also_left: on(dst),
                    arrived: Placed {
                        piece,
                        sq: king_dst,
                    },
                    also_arrived: Some(Placed {
                        piece: rook,
                        sq: rook_dst,
                    }),
                    ..change
                }
            }
        }
    }

    fn toggle(&mut self, Placed { piece, sq }: Placed) {
        let bit = Bitboard::of(sq);
        self.by_type[piece.kind().index()] ^= bit;
        self.by_colour[piece.colour().index()] ^= bit;
        self.key ^= zobrist::piece(piece, sq);
    }

    fn remove(&mut self, placed: Placed) {
        self.toggle(placed);
        self.board[placed.sq.index()] = None;
    }

    fn put(&mut self, placed: Placed) {
        self.toggle(placed);
        self.board[placed.sq.index()] = Some(placed.piece);
    }

    fn castling_rights_after(&self, m: Move, piece: Piece) -> u8 {
        if self.castling_rights == 0 {
            return 0;
        }
        let mut lost = 0;
        if piece.kind() == PieceType::King {
            let us = piece.colour();
            lost |= castling_bit(us, true) | castling_bit(us, false);
        }
        for (i, &rook) in self.castling_rooks.iter().enumerate() {
            if rook == m.src() || rook == m.dst() {
                lost |= 1 << i;
            }
        }
        self.castling_rights & !lost
    }

    // `line` holds the positions that led to this one. Entries past it belong to
    // moves that were tried earlier, and playing a move drops them.
    pub fn play(&self, m: Move, line: &mut Line) -> Position {
        let us = self.side_to_move;
        let gives_check = self.gives_check(m);
        let change = self.change_by(m);
        let piece = change.left.piece;
        let is_irreversible =
            piece.kind() == PieceType::Pawn || (change.also_left.is_some() && !m.is_castling());
        let castling_rights = self.castling_rights_after(m, piece);

        let mut next = Position {
            by_type: self.by_type,
            by_colour: self.by_colour,
            board: self.board,
            key: self.key
                ^ zobrist::KEYS.side
                ^ zobrist::en_passant(self.ep_square)
                ^ zobrist::castling(self.castling_rights)
                ^ zobrist::castling(castling_rights),
            checkers: Bitboard::EMPTY,
            height: self.height + 1,
            rule50: if is_irreversible { 0 } else { self.rule50 + 1 },
            plies_from_null: self.plies_from_null + 1,
            repetition: 0,
            side_to_move: !us,
            ep_square: None,
            castling_rights,
            castling_rooks: self.castling_rooks,
            pins: [const { OnceCell::new() }; 2],
            check_squares: OnceCell::new(),
            change: Some(change),
        };
        next.remove(change.left);
        if let Some(placed) = change.also_left {
            next.remove(placed);
        }
        next.put(change.arrived);
        if let Some(placed) = change.also_arrived {
            next.put(placed);
        }

        if piece.kind() == PieceType::Pawn && m.src().index() ^ m.dst().index() == 16 {
            let skipped = m.dst().behind(us);
            if attacks::pawn(us, skipped).overlaps(next.pieces(!us, PieceType::Pawn)) {
                next.ep_square = Some(skipped);
                next.key ^= zobrist::en_passant(next.ep_square);
            }
        }
        if gives_check {
            next.checkers = next.attackers(next.king(!us), next.occupied()) & next.colour(us);
        }
        next.record(line);
        next
    }

    fn record(&mut self, line: &mut Line) {
        line.0.truncate(self.height as usize);
        self.repetition = line.repetition(self.key, self.rule50.min(self.plies_from_null));
        line.0.push(Visit {
            key: self.key,
            repetition: self.repetition,
        });
    }

    pub fn play_null(&self, line: &mut Line) -> Position {
        debug_assert!(!self.in_check());
        let mut next = self.clone();
        next.key ^= zobrist::KEYS.side ^ zobrist::en_passant(self.ep_square);
        next.ep_square = None;
        next.height += 1;
        next.rule50 += 1;
        next.plies_from_null = 0;
        next.side_to_move = !self.side_to_move;
        next.check_squares = OnceCell::new();
        next.change = None;
        next.record(line);
        next
    }

    // Plays out the captures on one square, cheapest piece first. `swap` is the
    // material that the side to move has to win back. `wins` says whether the side
    // that started comes out ahead if the captures stop here.
    fn wins_exchange(
        &self,
        sq: Square,
        mut stm: Colour,
        mut occupied: Bitboard,
        mut swap: i32,
    ) -> bool {
        let mut wins = true;
        let mut attackers = self.attackers(sq, occupied);
        loop {
            attackers &= occupied;
            let mut ours = attackers & self.colour(stm);
            if ours.is_empty() {
                return wins;
            }
            let pins = self.pins(stm);
            if occupied.overlaps(pins.pinners) {
                ours &= !pins.blockers;
                if ours.is_empty() {
                    return wins;
                }
            }
            let cheapest = PieceType::ALL
                .into_iter()
                .find(|&kind| ours.overlaps(self.kind(kind)))
                .expect("every piece has a type");
            if cheapest == PieceType::King {
                let king_would_be_taken = attackers.overlaps(self.colour(!stm));
                return wins == king_would_be_taken;
            }
            swap = cheapest.value() - swap;
            let is_decided = if wins { swap < 0 } else { swap <= 0 };
            if is_decided {
                return !wins;
            }
            occupied ^= (ours & self.kind(cheapest)).lowest();
            if matches!(
                cheapest,
                PieceType::Pawn | PieceType::Bishop | PieceType::Queen
            ) {
                attackers |= attacks::bishop(sq, occupied) & self.bishop_sliders();
            }
            if matches!(cheapest, PieceType::Rook | PieceType::Queen) {
                attackers |= attacks::rook(sq, occupied) & self.rook_sliders();
            }
            stm = !stm;
            wins = !wins;
        }
    }

    // Whether the captures that follow a move gain at least `threshold`. Castling,
    // promotions and en passant count as an even exchange.
    pub fn see_at_least(&self, m: Move, threshold: i32) -> bool {
        if m.kind() != MoveKind::Normal {
            return threshold <= 0;
        }
        let (src, dst) = (m.src(), m.dst());
        let gain = self.piece_on(dst).map_or(0, Piece::value) - threshold;
        if gain < 0 {
            return false;
        }
        let risk = self.moved_piece(m).value() - gain;
        if risk <= 0 {
            return true;
        }
        let occupied = self.occupied() ^ Bitboard::of(src) ^ Bitboard::of(dst);
        self.wins_exchange(dst, !self.side_to_move, occupied, risk)
    }

    pub fn is_threefold(&self) -> bool {
        self.repetition < 0
    }

    fn has_dead_material(&self) -> bool {
        let knights = self.kind(PieceType::Knight);
        let bishops = self.kind(PieceType::Bishop);
        if (self.kind(PieceType::Pawn) | self.rook_sliders()).any() {
            return false;
        }
        let one_colour_complex =
            !bishops.overlaps(Bitboard::DARK_SQUARES) || !bishops.overlaps(!Bitboard::DARK_SQUARES);
        !(knights | bishops).many() || (knights.is_empty() && one_colour_complex)
    }

    // One repetition inside the search is enough for a draw. Repetitions of
    // positions from before the root need a third occurrence.
    pub fn is_draw(&self, ply: usize) -> bool {
        (self.rule50 > 99 && self.checkers.is_empty())
            || (self.repetition != 0 && self.repetition < ply as i32)
            || self.has_dead_material()
    }

    pub fn start() -> (Position, Line) {
        Position::from_fen(START_FEN).expect("the start position is valid")
    }

    pub fn from_fen(fen: &str) -> Result<(Position, Line), &'static str> {
        let fields: Vec<&str> = fen.split_whitespace().collect();
        let [board, side, castling, ep_square, clocks @ ..] = fields.as_slice() else {
            return Err("Invalid FEN format");
        };
        let side_to_move = match *side {
            "w" => Colour::White,
            "b" => Colour::Black,
            _ => return Err("Invalid FEN side to move"),
        };
        let mut pos = Position {
            by_type: [Bitboard::EMPTY; 6],
            by_colour: [Bitboard::EMPTY; 2],
            board: [None; 64],
            key: match side_to_move {
                Colour::White => 0,
                Colour::Black => zobrist::KEYS.side,
            },
            checkers: Bitboard::EMPTY,
            height: 0,
            rule50: parse_rule50(clocks)?,
            plies_from_null: 0,
            repetition: 0,
            side_to_move,
            ep_square: None,
            castling_rights: 0,
            castling_rooks: [Square::from_index(0); 4],
            pins: [const { OnceCell::new() }; 2],
            check_squares: OnceCell::new(),
            change: None,
        };
        pos.place_pieces(board)?;
        if *castling != "-" {
            for letter in castling.bytes() {
                pos.add_castling(letter)?;
            }
        }
        if *ep_square != "-" {
            let sq = Square::parse(ep_square)
                .filter(|sq| matches!(sq.rank(), 2 | 5))
                .ok_or("Invalid FEN en passant square")?;
            pos.ep_square = Some(sq).filter(|&sq| pos.is_en_passant_possible(sq));
        }
        pos.key ^= zobrist::en_passant(pos.ep_square) ^ zobrist::castling(pos.castling_rights);
        let us = pos.side_to_move;
        if pos.is_attacked(pos.king(!us), pos.occupied(), us)
            || pos.kind(PieceType::Pawn).overlaps(Bitboard::BACK_RANKS)
        {
            return Err("Illegal position");
        }
        pos.checkers = pos.attackers(pos.king(us), pos.occupied()) & pos.colour(!us);
        let line = Line(vec![Visit {
            key: pos.key,
            repetition: 0,
        }]);
        Ok((pos, line))
    }

    fn place_pieces(&mut self, board: &str) -> Result<(), &'static str> {
        let ranks: Vec<&str> = board.split('/').collect();
        if ranks.len() != 8 {
            return Err("Invalid FEN board");
        }
        for (rank, pieces) in (0..8).rev().zip(ranks) {
            let mut file = 0;
            for letter in pieces.bytes() {
                if let b'1'..=b'8' = letter {
                    file += letter - b'0';
                    continue;
                }
                let piece = Piece::from_letter(letter).ok_or("Invalid FEN placement")?;
                if file >= 8 {
                    return Err("Invalid FEN board");
                }
                self.put(Placed {
                    piece,
                    sq: Square::new(file, rank),
                });
                file += 1;
            }
            if file != 8 {
                return Err("Invalid FEN board");
            }
        }
        let has_one_king = |colour| self.pieces(colour, PieceType::King).count() == 1;
        if !Colour::ALL.into_iter().all(has_one_king) || self.occupied().count() > MAX_PIECES {
            return Err("Invalid FEN board");
        }
        Ok(())
    }

    // Accepts standard, Shredder and X-FEN castling letters. A letter with no
    // matching king and rook grants no right.
    fn add_castling(&mut self, letter: u8) -> Result<(), &'static str> {
        let us = if letter.is_ascii_lowercase() {
            Colour::Black
        } else {
            Colour::White
        };
        let back_rank = |file| Square::new(file, 0).relative(us);
        let is_rook = |sq: &Square| self.piece_on(*sq) == Some(Piece::new(us, PieceType::Rook));
        let rook = match letter.to_ascii_uppercase() {
            b'K' => (0..8).rev().map(back_rank).find(is_rook),
            b'Q' => (0..8).map(back_rank).find(is_rook),
            file @ b'A'..=b'H' => Some(back_rank(file - b'A')).filter(is_rook),
            _ => return Err("Invalid FEN castling rights"),
        };
        let king = self.king(us);
        if let Some(rook) = rook.filter(|rook| rook.rank() == king.rank()) {
            let kingside = rook > king;
            self.castling_rights |= castling_bit(us, kingside);
            self.castling_rooks[castling_index(us, kingside)] = rook;
        }
        Ok(())
    }

    fn is_en_passant_possible(&self, sq: Square) -> bool {
        let us = self.side_to_move;
        Bitboard::rank(5, us).contains(sq)
            && self.pieces(!us, PieceType::Pawn).contains(sq.behind(us))
            && self.piece_on(sq).is_none()
            && self.piece_on(sq.behind(!us)).is_none()
            && attacks::pawn(!us, sq).overlaps(self.pieces(us, PieceType::Pawn))
    }
}

fn parse_rule50(clocks: &[&str]) -> Result<u32, &'static str> {
    let number = |field: &str| {
        let is_number = field.bytes().all(|b| b.is_ascii_digit());
        field.parse::<u16>().ok().filter(|_| is_number)
    };
    match clocks {
        [] => Ok(0),
        [rule50] | [rule50, _] if clocks.iter().all(|clock| number(clock).is_some()) => {
            Ok(number(rule50).unwrap_or(0).into())
        }
        _ => Err("Invalid FEN clocks"),
    }
}

// Splits the hash entries of positions near the fifty-move rule by their clock,
// in groups of eight plies.
fn mix_rule50(key: u64, rule50: u32) -> u64 {
    if rule50 < RULE50_KEY_START {
        return key;
    }
    let bucket = (rule50 - RULE50_KEY_START) / RULE50_KEY_STEP;
    key ^ u64::from(bucket)
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407)
}

#[cfg(test)]
mod tests;
