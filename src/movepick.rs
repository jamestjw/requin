use arrayvec::ArrayVec;

use crate::history::History;
use crate::movegen::{self, Wanted};
use crate::position::Position;
use crate::types::{Move, MoveKind, Piece, PieceType};

const GOOD_CAPTURE: i32 = 2_000_000;

pub type Killers = ArrayVec<Move, 2>;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stage {
    Hash,
    Evasions,
    GoodCaptures,
    Killers,
    Quiets,
    BadCaptures,
}

impl Stage {
    pub const ALL: [Stage; 6] = [
        Stage::Hash,
        Stage::Evasions,
        Stage::GoodCaptures,
        Stage::Killers,
        Stage::Quiets,
        Stage::BadCaptures,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Stage::Hash => "hash",
            Stage::Evasions => "evasions",
            Stage::GoodCaptures => "good_caps",
            Stage::Killers => "killers",
            Stage::Quiets => "quiets",
            Stage::BadCaptures => "bad_caps",
        }
    }
}

// A move packed under its score and a tiebreak, so comparing integers orders moves.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct RankedMove(u64);

impl RankedMove {
    fn new(m: Move, score: i32, tiebreak: usize) -> RankedMove {
        let score = (score as u32) ^ (1 << 31);
        RankedMove(u64::from(score) << 32 | (tiebreak as u64) << 16 | u64::from(m.bits()))
    }

    fn unpack(self) -> Option<Move> {
        Move::from_bits(self.0 as u16)
    }
}

// Moves to try, from worst to best.
#[derive(Default)]
pub struct Ranked(ArrayVec<RankedMove, 256>);

impl Ranked {
    // Skips moves without a score. Among equal scores, the last move comes first.
    fn fill(&mut self, moves: impl IntoIterator<Item = Move>, score: impl Fn(Move) -> Option<i32>) {
        self.0.clear();
        for (i, m) in moves.into_iter().enumerate() {
            if let Some(score) = score(m) {
                self.0.push(RankedMove::new(m, score, i));
            }
        }
        self.0.sort_unstable();
    }

    fn by_capture(pos: &Position, wanted: Wanted) -> Ranked {
        let mut ranked = Ranked::default();
        ranked.fill(movegen::generate(pos, wanted), |m| {
            Some(capture_score(pos, m))
        });
        ranked
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl Iterator for Ranked {
    type Item = Move;

    fn next(&mut self) -> Option<Move> {
        self.0.pop().and_then(RankedMove::unpack)
    }
}

fn capture_score(pos: &Position, m: Move) -> i32 {
    let victim = pos.piece_on(m.dst()).map_or(0, Piece::value);
    let promotion = if m.is_promotion() {
        PieceType::Queen.value()
    } else {
        0
    };
    victim * 16 - pos.moved_piece(m).value() + promotion
}

fn is_good_capture(pos: &Position, m: Move) -> bool {
    m.is_promotion() || pos.see_at_least(m, 1)
}

pub fn evasions(pos: &Position) -> Ranked {
    Ranked::by_capture(pos, Wanted::Evasions)
}

pub fn captures(pos: &Position) -> Ranked {
    Ranked::by_capture(pos, Wanted::Captures)
}

pub fn direct_checks(pos: &Position) -> Ranked {
    Ranked::by_capture(pos, Wanted::DirectChecks)
}

pub fn wins_a_pawn(pos: &Position, capture: Move) -> bool {
    match capture.kind() {
        MoveKind::Promotion(to) => to == PieceType::Queen,
        _ => pos.see_at_least(capture, PieceType::Pawn.value()),
    }
}

pub struct MovePicker {
    stage: Stage,
    hash_move: Option<Move>,
    killers: Killers,
    current: Ranked,
    bad_captures: ArrayVec<RankedMove, 256>,
}

impl MovePicker {
    pub fn new(hash_move: Option<Move>, killers: Killers) -> MovePicker {
        let mut picker = MovePicker {
            stage: Stage::Hash,
            hash_move,
            killers,
            current: Ranked::default(),
            bad_captures: ArrayVec::new(),
        };
        picker.current.fill(hash_move, |_| Some(0));
        picker
    }

    pub fn next(&mut self, pos: &Position, history: &History) -> Option<(Stage, Move)> {
        loop {
            while let Some(ranked) = self.current.0.pop() {
                let m = ranked.unpack()?;
                if self.stage != Stage::GoodCaptures || is_good_capture(pos, m) {
                    return Some((self.stage, m));
                }
                self.bad_captures.push(ranked);
            }
            self.stage = match self.stage {
                Stage::Hash if pos.in_check() => Stage::Evasions,
                Stage::Hash => Stage::GoodCaptures,
                Stage::GoodCaptures => Stage::Killers,
                Stage::Killers => Stage::Quiets,
                Stage::Quiets => Stage::BadCaptures,
                Stage::Evasions | Stage::BadCaptures => return None,
            };
            self.fill(pos, history);
        }
    }

    fn fill(&mut self, pos: &Position, history: &History) {
        let is_hash = |m| self.hash_move == Some(m);
        let quiet_score = |m| history.get(m, pos.moved_piece(m));
        match self.stage {
            Stage::Hash => {}
            Stage::Evasions => {
                let moves = movegen::generate(pos, Wanted::Evasions);
                self.current.fill(moves, |m| {
                    (!is_hash(m)).then(|| {
                        if !pos.is_capture(m) {
                            quiet_score(m)
                        } else if is_good_capture(pos, m) {
                            GOOD_CAPTURE + capture_score(pos, m)
                        } else {
                            -GOOD_CAPTURE + capture_score(pos, m)
                        }
                    })
                });
            }
            Stage::GoodCaptures => {
                let moves = movegen::generate(pos, Wanted::Captures);
                self.current.fill(moves.into_iter().rev(), |m| {
                    (!is_hash(m)).then(|| capture_score(pos, m))
                });
            }
            Stage::Killers => self.current.fill(self.killers.iter().copied(), |m| {
                let is_quiet = !pos.is_capture(m) && !m.is_promotion();
                (is_quiet && !is_hash(m) && pos.is_playable(m)).then_some(0)
            }),
            Stage::Quiets => {
                let moves = movegen::generate(pos, Wanted::Quiets);
                self.current.fill(moves, |m| {
                    (!is_hash(m) && !self.killers.contains(&m)).then(|| quiet_score(m))
                });
            }
            Stage::BadCaptures => {
                let worst_first = self.bad_captures.iter().rev().copied();
                self.current.0.extend(worst_first);
            }
        }
    }
}

#[cfg(test)]
mod tests;
