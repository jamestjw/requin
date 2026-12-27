use std::time::Duration;

use crate::types::Colour;

const DEFAULT_MOVES_TO_GO: i64 = 20;

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Clock {
    pub time: [Option<i64>; 2],
    pub increment: [i64; 2],
    pub moves_to_go: Option<i64>,
    pub move_time: Option<i64>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Budget {
    pub soft: Duration,
    pub hard: Duration,
}

impl Budget {
    pub fn from_millis(soft: i64, hard: i64) -> Budget {
        let millis = |ms: i64| Duration::from_millis(ms.max(0) as u64);
        Budget {
            soft: millis(soft),
            hard: millis(hard),
        }
    }
}

impl Clock {
    pub fn budget(&self, us: Colour, overhead: i64) -> Option<Budget> {
        if let Some(move_time) = self.move_time {
            let limit = (move_time - overhead).max(1);
            return Some(Budget::from_millis(limit, limit));
        }
        let available = (self.time[us.index()]? - overhead).max(1);
        let moves_to_go = self
            .moves_to_go
            .map_or(DEFAULT_MOVES_TO_GO, |moves| moves.clamp(1, 50));
        let share = available / moves_to_go + self.increment[us.index()] * 3 / 4;
        let soft = share.min(available / 2).max(1);
        let hard = (soft * 4).min(available / 2).max(soft);
        Some(Budget::from_millis(soft, hard))
    }
}

// Scales the soft limit down when the best move is settled and up when the score
// falls.
pub fn soft_scale(stability: u32, score_drop: i32, best_effort: f64) -> f64 {
    let stable = 1.2 - 0.04 * f64::from(stability.min(10));
    let falling = (1.0 + f64::from(score_drop) / 416.0).clamp(0.85, 1.5);
    let effort = (2.0 * (1.0 - best_effort) + 0.4).max(0.5);
    0.86 * stable * falling * effort
}

#[cfg(test)]
mod tests {
    use super::*;

    fn budget(clock: Clock, us: Colour, overhead: i64) -> Option<(u128, u128)> {
        let budget = clock.budget(us, overhead)?;
        Some((budget.soft.as_millis(), budget.hard.as_millis()))
    }

    fn white_clock(time: i64) -> Clock {
        Clock {
            time: [Some(time), None],
            ..Clock::default()
        }
    }

    #[test]
    fn each_side_spends_a_share_of_its_own_clock() {
        assert_eq!(
            budget(white_clock(60000), Colour::White, 0),
            Some((3000, 12000))
        );
        assert_eq!(budget(white_clock(60000), Colour::Black, 0), None);
        let clock = Clock {
            time: [Some(1), Some(60000)],
            increment: [9000, 2000],
            ..Clock::default()
        };
        assert_eq!(budget(clock, Colour::Black, 0), Some((4500, 18000)));
    }

    #[test]
    fn moves_to_go_is_clamped() {
        let limits = |time, moves| {
            let clock = Clock {
                moves_to_go: Some(moves),
                ..white_clock(time)
            };
            budget(clock, Colour::White, 0)
        };
        assert_eq!(limits(60000, 10), Some((6000, 24000)));
        assert_eq!(limits(60000, 0), Some((30000, 30000)));
        assert_eq!(limits(100000, 500), Some((2000, 8000)));
    }

    #[test]
    fn move_time_wins_and_overhead_always_leaves_a_millisecond() {
        let clock = Clock {
            move_time: Some(200),
            ..white_clock(60000)
        };
        assert_eq!(budget(clock, Colour::White, 30), Some((170, 170)));
        assert_eq!(budget(clock, Colour::White, 500), Some((1, 1)));
        assert_eq!(budget(white_clock(20), Colour::White, 30), Some((1, 1)));
        assert_eq!(budget(Clock::default(), Colour::White, 0), None);
    }

    #[test]
    fn soft_limit_shrinks_for_settled_moves_and_grows_for_falling_scores() {
        let base = soft_scale(5, 0, 0.6);
        assert!(soft_scale(10, 0, 0.6) < base && soft_scale(0, 0, 0.6) > base);
        assert_eq!(soft_scale(50, 0, 0.6), soft_scale(10, 0, 0.6));
        assert!(soft_scale(5, 100, 0.6) > base && soft_scale(5, -50, 0.6) < base);
        assert_eq!(soft_scale(5, 30000, 0.6), soft_scale(5, 208, 0.6));
        assert!(soft_scale(5, 0, 0.95) < base && soft_scale(5, 0, 0.2) > base);
    }
}
