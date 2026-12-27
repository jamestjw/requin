use arrayvec::ArrayVec;

use crate::attacks;
use crate::bitboard::Bitboard;
use crate::position::Position;
use crate::types::{Move, MoveKind, PieceType, Square};

pub type MoveList = ArrayVec<Move, 256>;

const OFFICERS: [PieceType; 4] = [
    PieceType::Knight,
    PieceType::Bishop,
    PieceType::Rook,
    PieceType::Queen,
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Wanted {
    // Captures and all queen promotions.
    Captures,
    // Everything else, including underpromotions without a capture.
    Quiets,
    // Quiet moves that attack the king with the moved piece.
    DirectChecks,
    Evasions,
    All,
}

struct Generator<'a, 'm> {
    pos: &'a Position,
    wanted: Wanted,
    // Where a piece other than the king may land.
    target: Bitboard,
    moves: &'m mut MoveList,
}

pub fn legal(pos: &Position) -> MoveList {
    let wanted = if pos.in_check() {
        Wanted::Evasions
    } else {
        Wanted::All
    };
    generate(pos, wanted)
}

pub fn generate(pos: &Position, wanted: Wanted) -> MoveList {
    debug_assert_eq!(wanted == Wanted::Evasions, pos.in_check());
    let us = pos.side_to_move();
    let king = pos.king(us);
    let target = match wanted {
        Wanted::Evasions => attacks::between(king, pos.checkers().first()),
        Wanted::All => !pos.colour(us),
        Wanted::Captures => pos.colour(!us),
        Wanted::Quiets | Wanted::DirectChecks => !pos.occupied(),
    };
    let mut moves = MoveList::new();
    let mut generator = Generator {
        pos,
        wanted,
        target,
        moves: &mut moves,
    };
    if !pos.checkers().many() {
        generator.add_pawns();
        for kind in OFFICERS {
            generator.add_officers(kind);
        }
        let pinned = pos.blockers(us) & pos.colour(us);
        if pinned.any() || pos.ep_square().is_some() {
            generator.moves.retain(|m| pos.is_legal(*m));
        }
    }
    generator.add_king(king);
    moves
}

impl Generator<'_, '_> {
    fn add_from(&mut self, src: Square, targets: Bitboard) {
        self.moves
            .extend(targets.into_iter().map(|dst| Move::normal(src, dst)));
    }

    fn add_pawn_moves(&mut self, targets: Bitboard, src_of: impl Fn(Square) -> Square) {
        let moves = targets
            .into_iter()
            .map(|dst| Move::normal(src_of(dst), dst));
        self.moves.extend(moves);
    }

    fn add_promotions(
        &mut self,
        targets: Bitboard,
        is_capture: bool,
        src_of: impl Fn(Square) -> Square,
    ) {
        let (to_queen, to_others) = match self.wanted {
            Wanted::Evasions | Wanted::All => (true, true),
            Wanted::Captures => (true, is_capture),
            Wanted::Quiets => (false, !is_capture),
            Wanted::DirectChecks => (false, false),
        };
        for dst in targets {
            let promote = |to| Move::new(src_of(dst), dst, MoveKind::Promotion(to));
            if to_queen {
                self.moves.push(promote(PieceType::Queen));
            }
            if to_others {
                self.moves.push(promote(PieceType::Knight));
                self.moves.push(promote(PieceType::Bishop));
                self.moves.push(promote(PieceType::Rook));
            }
        }
    }

    fn add_pawns(&mut self) {
        let pos = self.pos;
        let us = pos.side_to_move();
        let empty = !pos.occupied();
        let seventh = Bitboard::rank(6, us);
        let all_pawns = pos.pieces(us, PieceType::Pawn);
        let (promoting, pawns) = (all_pawns & seventh, all_pawns & !seventh);
        let enemies = if self.wanted == Wanted::Evasions {
            pos.checkers()
        } else {
            pos.colour(!us)
        };
        let push_target = match self.wanted {
            Wanted::Evasions => self.target,
            Wanted::DirectChecks => pos.check_squares().of(PieceType::Pawn),
            _ => !Bitboard::EMPTY,
        };
        let one_back = |dst: Square| dst.behind(us);
        let right_source =
            |dst: Square| dst.behind(us).offset(if us.index() == 0 { -1 } else { 1 });
        let left_source = |dst: Square| dst.behind(us).offset(if us.index() == 0 { 1 } else { -1 });

        if self.wanted != Wanted::Captures {
            let once = pawns.push(us) & empty;
            let twice = (once & Bitboard::rank(2, us)).push(us) & empty;
            self.add_pawn_moves(once & push_target, one_back);
            self.add_pawn_moves(twice & push_target, |dst| dst.behind(us).behind(us));
        }
        if promoting.any() {
            let pushes = promoting.push(us) & empty & push_target;
            self.add_promotions(promoting.capture_right(us) & enemies, true, right_source);
            self.add_promotions(promoting.capture_left(us) & enemies, true, left_source);
            self.add_promotions(pushes, false, one_back);
        }
        if matches!(self.wanted, Wanted::Quiets | Wanted::DirectChecks) {
            return;
        }
        self.add_pawn_moves(pawns.capture_right(us) & enemies, right_source);
        self.add_pawn_moves(pawns.capture_left(us) & enemies, left_source);
        if let Some(ep_square) = pos.ep_square() {
            // If the double push discovered the check, capturing the pawn does not
            // block it. The line then crosses the square that the pawn came from.
            let discovered_check =
                self.wanted == Wanted::Evasions && self.target.contains(ep_square.behind(!us));
            if !discovered_check {
                for src in pawns & attacks::pawn(!us, ep_square) {
                    self.moves
                        .push(Move::new(src, ep_square, MoveKind::EnPassant));
                }
            }
        }
    }

    fn add_officers(&mut self, kind: PieceType) {
        let us = self.pos.side_to_move();
        let occupied = self.pos.occupied();
        let target = if self.wanted == Wanted::DirectChecks {
            self.target & self.pos.check_squares().of(kind)
        } else {
            self.target
        };
        for src in self.pos.pieces(us, kind) {
            self.add_from(src, attacks::piece(kind, us, src, occupied) & target);
        }
    }

    fn add_king(&mut self, king: Square) {
        let us = self.pos.side_to_move();
        let target = match self.wanted {
            Wanted::DirectChecks => return,
            Wanted::Evasions => !self.pos.colour(us),
            _ => self.target,
        };
        for dst in attacks::king(king) & target {
            let m = Move::normal(king, dst);
            if self.pos.is_legal(m) {
                self.moves.push(m);
            }
        }
        if self.pos.has_castling_rights() && matches!(self.wanted, Wanted::Quiets | Wanted::All) {
            let castles = self.pos.castling_moves();
            self.moves.extend(castles.filter(|m| self.pos.is_legal(*m)));
        }
    }
}

pub fn has_legal_move(pos: &Position) -> bool {
    if pos.in_check() {
        return !legal(pos).is_empty();
    }
    let us = pos.side_to_move();
    let king = pos.king(us);
    // A pawn that shares no line with its king cannot be pinned.
    let free_pawns = pos.pieces(us, PieceType::Pawn) & !attacks::queen(king, Bitboard::EMPTY);
    if (free_pawns.push(us) & !pos.occupied()).any() {
        return true;
    }
    let king_targets = attacks::king(king) & !pos.colour(us);
    king_targets
        .into_iter()
        .any(|dst| pos.is_legal(Move::normal(king, dst)))
        || !legal(pos).is_empty()
}
