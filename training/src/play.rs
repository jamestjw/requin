use std::collections::HashSet;
use std::fs;
use std::io::{BufWriter, Write};
use std::path::Path;
use std::sync::atomic::Ordering::Relaxed;

use bullet_lib::game::formats::bulletformat::ChessBoard;
use rand::{Rng, prelude::IndexedRandom, rngs::StdRng, seq::SliceRandom};
use requin::{
    correction::Corrections,
    history::History,
    movegen,
    nnue::Network,
    position::{Line, Position},
    search::{Engine, Limits, Signals},
    syzygy::Tablebase,
    time::Budget,
    tt::TranspositionTable,
    types::{Colour, MATE_IN_MAX_PLY, MAX_PLY, Move, PieceType},
};
use serde::{Deserialize, Serialize};
use shakmaty::{
    CastlingMode, Chess, EnPassantMode, Position as _,
    fen::{Epd, Fen},
    uci::UciMove,
    zobrist::Zobrist64,
};

const OPENING_PLIES: usize = 8;
const EXPLORATION_PLIES: usize = 60;
const MAX_GAME_PLIES: usize = 320;
/// Bytes of a saved position that Bullet leaves free.
pub const RANDOM_MOVES_LEFT: usize = 0;
pub const SHUFFLED_START: usize = 1;
const PIECES_PER_SIDE: usize = 8;

/// How training games start and stop. The default reproduces the original protocol.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Variety {
    /// Share of games that start from independently shuffled back ranks, as in double Chess960.
    pub shuffled: f64,
    /// Fewest and most random opening plies.
    pub plies: [usize; 2],
    /// Skip openings that the first search scores further from equal than this.
    pub balance_cp: Option<i32>,
    /// Award the game once both players agree on a lead this large for `decided_plies`.
    pub decided_cp: Option<i32>,
    pub decided_plies: usize,
    /// Share of games played to the end despite `decided_cp`.
    pub finish: f64,
}

impl Default for Variety {
    fn default() -> Self {
        Self {
            shuffled: 0.0,
            plies: [OPENING_PLIES; 2],
            balance_cp: None,
            decided_cp: None,
            decided_plies: 8,
            finish: 0.1,
        }
    }
}

impl Variety {
    pub fn is_valid(&self) -> bool {
        (0.0..=1.0).contains(&self.shuffled)
            && (0.0..=1.0).contains(&self.finish)
            && (1..=self.plies[1]).contains(&self.plies[0])
            && self.plies[1] < EXPLORATION_PLIES
            && self.balance_cp.is_none_or(|cp| cp > 0)
            && self.decided_cp.is_none_or(|cp| cp > 0)
            && self.decided_plies > 0
    }

    fn opening(&self, rng: &mut StdRng) -> Opening {
        // The default must not draw random numbers, or saved seeds would play other games.
        let plies = match self.plies {
            [low, high] if low == high => low,
            [low, high] => rng.random_range(low..=high),
        };
        let is_shuffled = self.shuffled > 0.0 && rng.random_bool(self.shuffled);
        let start = is_shuffled.then(|| shuffled_start(rng));
        Opening::sample(Split::Train, start.as_deref(), plies, rng)
    }
}

fn shuffled_start(rng: &mut StdRng) -> String {
    let [black, white] = [(); 2].map(|()| back_rank(rng));
    format!(
        "{black}/pppppppp/8/8/8/8/PPPPPPPP/{} w KQkq - 0 1",
        white.to_uppercase()
    )
}

/// Bishops on opposite colours and the king between the rooks, as in Chess960.
fn back_rank(rng: &mut StdRng) -> String {
    loop {
        let mut rank = *b"rnbqkbnr";
        rank.shuffle(rng);
        let find = |piece| (0..PIECES_PER_SIDE).filter(move |&i| rank[i] == piece);
        let bishops: usize = find(b'b').sum();
        let king = find(b'k').sum::<usize>();
        if bishops % 2 == 1 && find(b'r').filter(|&rook| rook < king).count() == 1 {
            return String::from_utf8_lossy(&rank).into_owned();
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Split {
    Train,
    HeldOut,
}

impl Split {
    fn of(pos: &Chess) -> Self {
        if pos
            .zobrist_hash::<Zobrist64>(EnPassantMode::Legal)
            .0
            .is_multiple_of(8)
        {
            Self::HeldOut
        } else {
            Self::Train
        }
    }
}

struct Opening {
    plies: usize,
    is_shuffled: bool,
    root: (Position, Line),
    before: Chess,
    end: Chess,
}

impl Opening {
    fn sample(split: Split, start: Option<&str>, plies: usize, rng: &mut StdRng) -> Self {
        loop {
            if let Some(opening) = Self::random(start, plies, rng)
                && Split::of(&opening.end) == split
            {
                return opening;
            }
        }
    }

    fn random(start: Option<&str>, plies: usize, rng: &mut StdRng) -> Option<Self> {
        let (mut pos, mut line) = match start {
            Some(fen) => Position::from_fen(fen).expect("shuffled starts are legal"),
            None => Position::start(),
        };
        let mut advance = |chess: &mut Chess| {
            let mv = random_move(&pos, rng)?;
            // King takes rook is unambiguous from any back rank.
            let text = if mv.is_castling() {
                format!("{}{}", mv.src(), mv.dst())
            } else {
                mv.to_string()
            };
            let replay = text
                .parse::<UciMove>()
                .expect("Requin moves use UCI notation")
                .to_move(chess)
                .expect("the opening move is legal on replay");
            chess.play_unchecked(replay);
            pos = pos.play(mv, &mut line);
            Some(())
        };
        let mut before = start.map_or_else(Chess::default, |fen| {
            fen.parse::<Fen>()
                .expect("shuffled starts are valid FEN")
                .into_position(CastlingMode::Chess960)
                .expect("shuffled starts are legal")
        });
        for _ in 1..plies {
            advance(&mut before)?;
        }
        let mut end = before.clone();
        advance(&mut end)?;

        if pos.in_check() || pos.is_draw(0) || !movegen::has_legal_move(&pos) {
            return None;
        }
        Some(Self {
            plies,
            is_shuffled: start.is_some(),
            root: (pos, line),
            before,
            end,
        })
    }
}

fn random_move(pos: &Position, rng: &mut StdRng) -> Option<Move> {
    movegen::legal(pos).choose(rng).copied()
}

pub fn openings(path: &Path, pairs: usize, rng: &mut StdRng) -> crate::Result<Vec<String>> {
    let mut file = BufWriter::new(fs::File::create(path)?);
    let mut seen = HashSet::new();
    while seen.len() < pairs {
        let opening = Opening::sample(Split::HeldOut, None, OPENING_PLIES, rng);
        let epd = Epd::from_position(&opening.end, EnPassantMode::Legal).to_string();
        if seen.insert(epd.clone()) {
            writeln!(file, "{epd}")?;
        }
    }
    file.flush()?;

    Ok((0..2)
        .flat_map(|_| {
            let opening = Opening::sample(Split::Train, None, OPENING_PLIES, rng);
            [opening.before, opening.end]
        })
        .map(|pos| Fen::from_position(&pos, EnPassantMode::Legal).to_string())
        .collect())
}

pub struct Game {
    pub positions: Vec<ChessBoard>,
    pub outcome: Option<f32>,
}

struct Sample {
    boards: [u64; 8],
    side_to_move: Colour,
    score_cp: i16,
}

impl Sample {
    fn new(pos: &Position, score: i32) -> Self {
        let mut boards = [0; 8];
        for colour in Colour::ALL {
            boards[colour.index()] = pos.colour(colour).0;
        }
        for kind in PieceType::ALL {
            boards[2 + kind.index()] = pos.kind(kind).0;
        }
        Self {
            boards,
            side_to_move: pos.side_to_move(),
            score_cp: (score * 100 / PieceType::Pawn.value()) as i16,
        }
    }

    fn label(self, white_outcome: f32) -> ChessBoard {
        let white_score_cp = match self.side_to_move {
            Colour::White => self.score_cp,
            Colour::Black => -self.score_cp,
        };
        ChessBoard::from_raw(
            self.boards,
            self.side_to_move.index(),
            white_score_cp,
            white_outcome,
        )
        .expect("a legal position has a piece type on every occupied square")
    }
}

pub fn game(network: &Network, move_ms: i64, variety: &Variety, rng: &mut StdRng) -> Game {
    loop {
        if let Some(game) = try_game(network, move_ms, variety, rng) {
            return game;
        }
    }
}

/// Returns nothing when the opening is too lopsided to play.
fn try_game(network: &Network, move_ms: i64, variety: &Variety, rng: &mut StdRng) -> Option<Game> {
    let opening = variety.opening(rng);
    let Opening {
        plies, is_shuffled, ..
    } = opening;
    let (mut pos, mut line) = opening.root;
    let decided_cp = variety
        .decided_cp
        .filter(|_| !rng.random_bool(variety.finish));
    let mut lead = Lead::default();
    let mut is_first = true;
    let signals = Signals::default();
    let engine = Engine {
        network,
        table: &TranspositionTable::default(),
        corrections: &Corrections::default(),
        tablebase: &Tablebase::default(),
        signals: &signals,
    };
    let mut history = [History::default()];
    let mut samples = Vec::new();
    let mut random_moves = 0u8;
    let outcome = 'play: {
        for ply in plies..=MAX_GAME_PLIES {
            if !movegen::has_legal_move(&pos) {
                break 'play Some(if !pos.in_check() {
                    0.5
                } else if pos.side_to_move() == Colour::White {
                    0.0
                } else {
                    1.0
                });
            }
            if pos.rule50() >= 100 || pos.is_draw(0) {
                break 'play Some(0.5);
            }
            if ply == MAX_GAME_PLIES {
                break;
            }
            if ply < EXPLORATION_PLIES && rng.random_ratio(1, 12) {
                random_moves += 1;
                pos = pos.play(
                    random_move(&pos, rng).expect("the position has a legal move"),
                    &mut line,
                );
                continue;
            }

            signals.cancel.store(false, Relaxed);
            let mut score = None;
            let root = (pos, line);
            let limits = Limits {
                depth: MAX_PLY as i32,
                budget: Some(Budget::from_millis(move_ms, move_ms)),
            };
            let best = engine
                .best_move(&root, limits, &mut history, &mut |info| {
                    score = Some(info.score);
                })
                .expect("the root has a legal move");
            (pos, line) = root;
            let score = score.expect("depth one always finishes");
            let cp = score * 100 / PieceType::Pawn.value();
            if std::mem::take(&mut is_first) && variety.balance_cp.is_some_and(|max| cp.abs() > max)
            {
                return None;
            }
            if !pos.in_check() && pos.is_quiet(best) && score.abs() <= MATE_IN_MAX_PLY {
                samples.push((Sample::new(&pos, score), random_moves));
            }
            let white_cp = if pos.side_to_move() == Colour::White {
                cp
            } else {
                -cp
            };
            if let Some(limit) = decided_cp
                && lead.extend(white_cp, limit) >= variety.decided_plies
            {
                break 'play Some(if white_cp > 0 { 1.0 } else { 0.0 });
            }
            pos = pos.play(best, &mut line);
        }
        None
    };

    let positions = match outcome {
        Some(result) => samples
            .into_iter()
            .map(|(sample, before)| {
                let mut board = sample.label(result);
                board.extra[RANDOM_MOVES_LEFT] = random_moves - before;
                board.extra[SHUFFLED_START] = is_shuffled.into();
                board
            })
            .collect(),
        None => Vec::new(),
    };
    Some(Game { positions, outcome })
}

/// Counts consecutive searches that give the same side a decisive score.
#[derive(Default)]
struct Lead {
    side: i32,
    plies: usize,
}

impl Lead {
    fn extend(&mut self, white_cp: i32, limit: i32) -> usize {
        let side = if white_cp.abs() >= limit {
            white_cp.signum()
        } else {
            0
        };
        if side != self.side {
            *self = Self { side, plies: 0 };
        }
        if side != 0 {
            self.plies += 1;
        }
        self.plies
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::SeedableRng;
    use shakmaty::Color;

    #[test]
    fn held_out_book_is_legal_unique_and_disjoint_from_training() {
        const SEED: u64 = 42;
        const PAIRS: usize = 64;
        let path = std::env::temp_dir().join(format!("requin-openings-{}.epd", std::process::id()));
        let parity = openings(&path, PAIRS, &mut StdRng::seed_from_u64(SEED)).unwrap();
        let book = fs::read_to_string(&path).unwrap();
        let repeated = openings(&path, PAIRS, &mut StdRng::seed_from_u64(SEED)).unwrap();
        let repeated_book = fs::read_to_string(&path).unwrap();
        fs::remove_file(&path).unwrap();

        assert_eq!(book, repeated_book);
        assert_eq!(parity, repeated);
        let mut rng = StdRng::seed_from_u64(SEED);
        let train: HashSet<_> = (0..PAIRS)
            .map(|_| {
                let pos = Opening::sample(Split::Train, None, OPENING_PLIES, &mut rng).end;
                Epd::from_position(&pos, EnPassantMode::Legal).to_string()
            })
            .collect();
        let mut seen = HashSet::new();
        for line in book.lines() {
            assert_eq!(line.split_whitespace().count(), 4);
            assert!(seen.insert(line));
            assert!(!train.contains(line));
            let chess: Chess = line
                .parse::<Epd>()
                .unwrap()
                .into_position(CastlingMode::Standard)
                .unwrap();
            assert!(matches!(Split::of(&chess), Split::HeldOut));
            assert_eq!(chess.turn(), Color::White);
            assert!(!chess.is_check() && !chess.is_game_over());
            let (pos, _) = Position::from_fen(line).unwrap();
            let requin_moves: HashSet<_> = movegen::legal(&pos)
                .iter()
                .map(ToString::to_string)
                .collect();
            let replay_moves: HashSet<_> = chess
                .legal_moves()
                .into_iter()
                .map(|mv| UciMove::from_standard(mv).to_string())
                .collect();
            assert_eq!(requin_moves, replay_moves);
        }
        assert_eq!(seen.len(), PAIRS);

        assert_eq!(parity.len(), 4);
        for pair in parity.chunks_exact(2) {
            let mut positions = pair.iter().map(|fen| {
                assert_eq!(fen.split_whitespace().count(), 6);
                Position::from_fen(fen).unwrap();
                fen.parse::<Fen>()
                    .unwrap()
                    .into_position::<Chess>(CastlingMode::Standard)
                    .unwrap()
            });
            let before = positions.next().unwrap();
            let end = positions.next().unwrap();
            assert_eq!((before.turn(), before.fullmoves().get()), (Color::Black, 4));
            assert_eq!((end.turn(), end.fullmoves().get()), (Color::White, 5));
            assert!(matches!(Split::of(&end), Split::Train));
            assert!(before.legal_moves().into_iter().any(|mv| {
                let next = before.clone().play(mv).unwrap();
                Fen::from_position(&next, EnPassantMode::Legal).to_string() == pair[1]
            }));
        }
    }

    #[test]
    fn shuffled_starts_are_legal_and_varied() {
        let mut rng = StdRng::seed_from_u64(3);
        let starts: HashSet<_> = (0..200).map(|_| shuffled_start(&mut rng)).collect();
        assert!(starts.len() > 190);
        for fen in &starts {
            assert!(Position::from_fen(fen).unwrap().0.has_castling_rights());
            let opening = Opening::random(Some(fen), 7, &mut rng);
            assert!(opening.is_none_or(|o| o.end.turn() == Color::Black));
            let rank = fen.split('/').next().unwrap();
            let king = rank.find('k').unwrap();
            assert!(rank.find('r').unwrap() < king && king < rank.rfind('r').unwrap());
            assert_eq!((rank.find('b').unwrap() + rank.rfind('b').unwrap()) % 2, 1);
        }
    }

    #[test]
    fn shuffled_openings_agree_with_shakmaty_through_castling() {
        let mut rng = StdRng::seed_from_u64(11);
        let mut castled = 0;
        for _ in 0..3000 {
            let start = shuffled_start(&mut rng);
            let Some(opening) = Opening::random(Some(&start), 11, &mut rng) else {
                continue;
            };
            let pos = &opening.root.0;
            let board = opening.end.board();
            assert_eq!(pos.occupied().0, board.occupied().0);
            assert_eq!(pos.kind(PieceType::King).0, board.kings().0);
            assert_eq!(pos.kind(PieceType::Rook).0, board.rooks().0);
            assert_eq!(movegen::legal(pos).len(), opening.end.legal_moves().len());
            castled += usize::from(!opening.end.castles().has_color(Color::White));
        }
        assert!(castled > 100);
    }

    #[test]
    fn samples_count_the_random_moves_still_to_come() {
        let net = Network::decode(&crate::zero()).unwrap();
        let variety = Variety {
            shuffled: 1.0,
            ..Variety::default()
        };
        let game = (0..50)
            .map(|seed| game(&net, 1, &variety, &mut StdRng::seed_from_u64(seed)))
            .find(|game| {
                game.positions
                    .first()
                    .is_some_and(|b| b.extra[RANDOM_MOVES_LEFT] > 1)
            })
            .unwrap();
        let left: Vec<u8> = game
            .positions
            .iter()
            .map(|board| board.extra[RANDOM_MOVES_LEFT])
            .collect();
        assert!(left.is_sorted_by(|a, b| a >= b));
        assert_eq!(left.last(), Some(&0));
        assert!(game.positions.iter().all(|b| b.extra[SHUFFLED_START] == 1));
    }

    #[test]
    fn a_lead_must_hold_for_the_same_side() {
        let mut lead = Lead::default();
        assert_eq!(lead.extend(1500, 1200), 1);
        assert_eq!(lead.extend(1300, 1200), 2);
        assert_eq!(lead.extend(-1300, 1200), 1);
        assert_eq!(lead.extend(100, 1200), 0);
        assert_eq!(lead.extend(1200, 1200), 1);
    }

    #[test]
    fn white_to_move_keeps_board_score_and_outcome() {
        let (pos, _) = Position::from_fen("5k2/7p/8/8/8/8/P7/2K5 w - - 0 1").unwrap();
        let positions = [(1.0, 2), (0.5, 1), (0.0, 0)];
        for (white_outcome, expected_result) in positions {
            let board = Sample::new(&pos, 260).label(white_outcome);
            assert_eq!(board.score, 125);
            assert_eq!(board.result, expected_result);
            assert_eq!((board.our_ksq(), board.opp_ksq()), (2, 5));
            assert_eq!(
                board.into_iter().collect::<Vec<_>>(),
                [(5, 2), (0, 8), (8, 55), (13, 61)]
            );
        }
    }

    #[test]
    fn black_to_move_flips_board_and_outcome_but_keeps_the_search_score() {
        let (pos, _) = Position::from_fen("5k2/7p/8/8/8/8/P7/2K5 b - - 0 1").unwrap();
        let positions = [(1.0, 0), (0.5, 1), (0.0, 2)];
        for (white_outcome, expected_result) in positions {
            let board = Sample::new(&pos, -260).label(white_outcome);
            assert_eq!(board.score, -125);
            assert_eq!(board.result, expected_result);
            assert_eq!((board.our_ksq(), board.opp_ksq()), (5, 2));
            assert_eq!(
                board.into_iter().collect::<Vec<_>>(),
                [(5, 5), (0, 15), (8, 48), (13, 58)]
            );
        }
    }
}
