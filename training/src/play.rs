use std::collections::HashSet;
use std::fs;
use std::io::{BufWriter, Write};
use std::path::Path;
use std::sync::atomic::Ordering::Relaxed;

use bullet_lib::game::formats::bulletformat::ChessBoard;
use rand::{Rng, prelude::IndexedRandom, rngs::StdRng};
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
use shakmaty::{
    Chess, EnPassantMode, Position as _,
    fen::{Epd, Fen},
    uci::UciMove,
    zobrist::Zobrist64,
};

const OPENING_PLIES: usize = 8;
const EXPLORATION_PLIES: usize = 60;
const MAX_GAME_PLIES: usize = 320;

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
    root: (Position, Line),
    before: Chess,
    end: Chess,
}

impl Opening {
    fn sample(split: Split, rng: &mut StdRng) -> Self {
        loop {
            if let Some(opening) = Self::random(rng)
                && Split::of(&opening.end) == split
            {
                return opening;
            }
        }
    }

    fn random(rng: &mut StdRng) -> Option<Self> {
        let (mut pos, mut line) = Position::start();
        let mut advance = |chess: &mut Chess| {
            let mv = random_move(&pos, rng)?;
            let replay = mv
                .to_string()
                .parse::<UciMove>()
                .expect("Requin moves use UCI notation")
                .to_move(chess)
                .expect("the opening move is legal on replay");
            chess.play_unchecked(replay);
            pos = pos.play(mv, &mut line);
            Some(())
        };
        let mut before = Chess::default();
        for _ in 1..OPENING_PLIES {
            advance(&mut before)?;
        }
        let mut end = before.clone();
        advance(&mut end)?;

        if pos.in_check() || pos.is_draw(0) || !movegen::has_legal_move(&pos) {
            return None;
        }
        Some(Self {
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
        let opening = Opening::sample(Split::HeldOut, rng);
        let epd = Epd::from_position(&opening.end, EnPassantMode::Legal).to_string();
        if seen.insert(epd.clone()) {
            writeln!(file, "{epd}")?;
        }
    }
    file.flush()?;

    Ok((0..2)
        .flat_map(|_| {
            let opening = Opening::sample(Split::Train, rng);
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

pub fn game(network: &Network, move_ms: i64, rng: &mut StdRng) -> Game {
    let (mut pos, mut line) = Opening::sample(Split::Train, rng).root;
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
    let outcome = 'play: {
        for ply in OPENING_PLIES..=MAX_GAME_PLIES {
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
            if !pos.in_check() && pos.is_quiet(best) && score.abs() <= MATE_IN_MAX_PLY {
                samples.push(Sample::new(&pos, score));
            }
            pos = pos.play(best, &mut line);
        }
        None
    };

    let positions = match outcome {
        Some(result) => samples
            .into_iter()
            .map(|sample| sample.label(result))
            .collect(),
        None => Vec::new(),
    };
    Game { positions, outcome }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::SeedableRng;
    use shakmaty::{CastlingMode, Color};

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
                let pos = Opening::sample(Split::Train, &mut rng).end;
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
