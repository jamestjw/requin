use std::sync::atomic::Ordering::Relaxed;

use bullet_lib::game::formats::bulletformat::ChessBoard;
use rand::{prelude::IndexedRandom, rngs::StdRng};
use requin::{
    correction::Corrections,
    history::History,
    movegen,
    nnue::Network,
    position::Position,
    search::{Engine, Limits, Signals},
    syzygy::Tablebase,
    tt::TranspositionTable,
    types::{Colour, MATE_IN_MAX_PLY, PieceType},
};

const OPENING_PLIES: usize = 8;
const MAX_GAME_PLIES: usize = 320;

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

pub fn game(network: &Network, depth: i32, rng: &mut StdRng) -> Game {
    let (mut pos, mut line) = Position::start();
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
        for ply in 0..=MAX_GAME_PLIES {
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
            if ply < OPENING_PLIES {
                let moves = movegen::legal(&pos);
                pos = pos.play(
                    *moves.choose(rng).expect("the opening has a legal move"),
                    &mut line,
                );
                continue;
            }

            signals.cancel.store(false, Relaxed);
            let mut score = None;
            let root = (pos, line);
            let best = engine
                .best_move(&root, Limits::depth(depth), &mut history, &mut |info| {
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
