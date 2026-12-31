use std::sync::atomic::{AtomicI16, Ordering::Relaxed};

use crate::position::Position;
use crate::tt::Bound;
use crate::types::{Colour, PieceType, TB_WIN_IN_MAX_PLY};

const BUCKETS: usize = 1 << 14;
const ERROR_SCALE: i32 = 32;
const MAX_ERROR: i32 = ERROR_SCALE * PieceType::Pawn.value();
const FULL_TRUST: i32 = 5 * PieceType::Pawn.value();

type ErrorsByTurn = [AtomicI16; 2];

struct Table(Box<[ErrorsByTurn; BUCKETS]>);

impl Default for Table {
    fn default() -> Self {
        Table(Box::new(
            [const { [const { AtomicI16::new(0) }; 2] }; BUCKETS],
        ))
    }
}

impl Table {
    fn entry(&self, key: u16, turn: Colour) -> &AtomicI16 {
        &self.0[usize::from(key) % BUCKETS][turn.index()]
    }
}

#[derive(Default)]
pub struct Corrections {
    by_pawns: Table,
    by_non_pawns: [Table; 2],
}

struct Entries<'a> {
    pawns: &'a AtomicI16,
    non_pawns: [&'a AtomicI16; 2],
}

impl Entries<'_> {
    fn expected_error(&self) -> i32 {
        let read = |entry: &AtomicI16| i32::from(entry.load(Relaxed));
        let [white, black] = self.non_pawns.map(read);
        (2 * read(self.pawns) + white + black) / 4
    }

    fn adjust(&self, change: i32) {
        let [white, black] = self.non_pawns;
        for entry in [self.pawns, white, black] {
            let error = i32::from(entry.load(Relaxed)) + change;
            entry.store(error.clamp(-MAX_ERROR, MAX_ERROR) as i16, Relaxed);
        }
    }
}

fn trust(eval: i32) -> i32 {
    (2 * FULL_TRUST - eval.abs()).clamp(0, FULL_TRUST)
}

impl Corrections {
    fn entries(&self, pos: &Position) -> Entries<'_> {
        let turn = pos.side_to_move();
        Entries {
            pawns: self.by_pawns.entry(pos.pawn_key(), turn),
            non_pawns: Colour::ALL.map(|colour| {
                self.by_non_pawns[colour.index()].entry(pos.non_pawn_key(colour), turn)
            }),
        }
    }

    pub fn correct(&self, pos: &Position, eval: i32) -> i32 {
        eval + self.entries(pos).expected_error() * trust(eval) / (ERROR_SCALE * FULL_TRUST)
    }

    pub fn learn(&self, pos: &Position, depth: i32, eval: i32, score: i32, bound: Bound) {
        let entries = self.entries(pos);
        let surprise = (score - eval) * ERROR_SCALE - entries.expected_error();
        let is_informative = match bound {
            Bound::Exact => true,
            Bound::Lower => surprise > 0,
            Bound::Upper => surprise < 0,
        };
        if is_informative && trust(eval) > 0 && score.abs() < TB_WIN_IN_MAX_PLY {
            let surprise = surprise.clamp(-2 * MAX_ERROR, 2 * MAX_ERROR);
            entries.adjust(surprise * (depth + 1).min(16) / 64);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::after;

    const PAWN: i32 = PieceType::Pawn.value();

    fn position_after(moves: &str) -> Position {
        after(crate::position::START_FEN, moves).0
    }

    #[test]
    fn positions_share_errors_by_pawns_and_by_the_pieces_of_each_side() {
        let corrections = Corrections::default();
        let start = position_after("");
        corrections.learn(&start, 7, 0, 128, Bound::Exact);
        for (moves, correction) in [
            ("", 16),
            ("e2e4", 0),
            ("e2e4 e7e5", 8),
            ("g1f3 g8f6 f3g1", 0),
            ("g1f3 g8f6 f3g1 f6g8", 16),
            ("g1f3 g8f6", 8),
            ("g1f3 g8f6 f3g1 f6h5", 12),
            ("g1f3 g8f6 f3e5 f6g8", 12),
        ] {
            let pos = position_after(moves);
            assert_eq!(corrections.correct(&pos, 0), correction, "{moves}");
        }
    }

    #[test]
    fn a_bound_teaches_only_what_it_proves() {
        let start = position_after("");
        for (bound, score, learns) in [
            (Bound::Lower, 128, true),
            (Bound::Lower, -128, false),
            (Bound::Upper, 128, false),
            (Bound::Upper, -128, true),
            (Bound::Exact, 128, true),
            (Bound::Exact, -128, true),
            (Bound::Exact, TB_WIN_IN_MAX_PLY, false),
            (Bound::Exact, -TB_WIN_IN_MAX_PLY, false),
        ] {
            let corrections = Corrections::default();
            corrections.learn(&start, 7, 0, score, bound);
            let expected = if learns { score / 8 } else { 0 };
            assert_eq!(
                corrections.correct(&start, 0),
                expected,
                "{bound:?} {score}"
            );
        }
    }

    #[test]
    fn deeper_searches_teach_more_up_to_depth_fifteen() {
        let start = position_after("");
        for (depth, correction) in [(1, 4), (7, 16), (15, 32), (30, 32)] {
            let corrections = Corrections::default();
            corrections.learn(&start, depth, 0, 128, Bound::Exact);
            assert_eq!(corrections.correct(&start, 0), correction, "{depth}");
        }
    }

    #[test]
    fn a_correction_is_at_most_a_pawn_and_fades_for_large_scores() {
        let corrections = Corrections::default();
        let start = position_after("");
        for _ in 0..20 {
            corrections.learn(&start, 7, 0, 1000, Bound::Exact);
        }
        for sign in [-1, 1] {
            for (eval, correction) in [
                (0, PAWN),
                (5 * PAWN, PAWN),
                (15 * PAWN / 2, PAWN / 2),
                (10 * PAWN, 0),
                (20 * PAWN, 0),
            ] {
                let eval = sign * eval;
                assert_eq!(corrections.correct(&start, eval), eval + correction);
            }
            let eval = sign * 10 * PAWN;
            corrections.learn(&start, 7, eval, eval - 100, Bound::Exact);
            assert_eq!(corrections.correct(&start, 0), PAWN);
        }
    }
}
