use arrayvec::ArrayVec;

use crate::history::History;
use crate::movegen::{self, MoveList, Wanted};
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

// Moves to try from best to worst. Each one packs its score, a tiebreak and the move
// into an integer, so comparing integers orders the moves.
#[derive(Default)]
pub struct Ranked(ArrayVec<u64, 256>);

impl Ranked {
    fn push(&mut self, m: Move, score: i32, tiebreak: usize) {
        let score = (score as u32) ^ (1 << 31);
        self.0
            .push(u64::from(score) << 32 | (tiebreak as u64) << 16 | u64::from(m.bits()));
    }

    // Among equal scores, the move generated last comes first.
    fn later_first(moves: MoveList, score: impl Fn(Move) -> i32) -> Ranked {
        let mut ranked = Ranked::default();
        for (i, m) in moves.into_iter().enumerate() {
            ranked.push(m, score(m), i);
        }
        ranked.sort();
        ranked
    }

    fn sort(&mut self) {
        self.0.sort_unstable();
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl Iterator for Ranked {
    type Item = Move;

    fn next(&mut self) -> Option<Move> {
        self.0
            .pop()
            .and_then(|ranked| Move::from_bits(ranked as u16))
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

pub fn evasions_by_capture(pos: &Position) -> Ranked {
    Ranked::later_first(movegen::generate(pos, Wanted::Evasions), |m| {
        capture_score(pos, m)
    })
}

pub fn winning_captures(pos: &Position) -> Ranked {
    let mut moves = movegen::generate(pos, Wanted::Captures);
    moves.retain(|m| match m.kind() {
        MoveKind::Promotion(to) => to == PieceType::Queen,
        _ => pos.see_at_least(*m, PieceType::Pawn.value()),
    });
    Ranked::later_first(moves, |m| capture_score(pos, m))
}

pub fn safe_checks(pos: &Position) -> Ranked {
    let mut moves = movegen::generate(pos, Wanted::DirectChecks);
    moves.retain(|m| pos.see_at_least(*m, 0));
    Ranked::later_first(moves, |m| capture_score(pos, m))
}

pub struct MovePicker {
    stage: Stage,
    hash_move: Option<Move>,
    killers: Killers,
    current: Ranked,
    bad_captures: Ranked,
}

impl MovePicker {
    pub fn new(hash_move: Option<Move>, killers: Killers) -> MovePicker {
        let mut current = Ranked::default();
        if let Some(m) = hash_move {
            current.push(m, 0, 0);
        }
        MovePicker {
            stage: Stage::Hash,
            hash_move,
            killers,
            current,
            bad_captures: Ranked::default(),
        }
    }

    pub fn next(&mut self, pos: &Position, history: &History) -> Option<(Stage, Move)> {
        loop {
            if let Some(m) = self.current.next() {
                return Some((self.stage, m));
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
        let is_hash = |m: Move| self.hash_move == Some(m);
        let quiet_score = |m| history.get(m, pos.moved_piece(m));
        match self.stage {
            Stage::Hash => {}
            Stage::Evasions => {
                let mut moves = movegen::generate(pos, Wanted::Evasions);
                moves.retain(|m| !is_hash(*m));
                self.current = Ranked::later_first(moves, |m| {
                    if !pos.is_capture(m) {
                        quiet_score(m)
                    } else if is_good_capture(pos, m) {
                        GOOD_CAPTURE + capture_score(pos, m)
                    } else {
                        -GOOD_CAPTURE + capture_score(pos, m)
                    }
                });
            }
            Stage::GoodCaptures => {
                let moves = movegen::generate(pos, Wanted::Captures);
                for (i, m) in moves.into_iter().rev().enumerate() {
                    if is_hash(m) {
                        continue;
                    }
                    let bucket = if is_good_capture(pos, m) {
                        &mut self.current
                    } else {
                        &mut self.bad_captures
                    };
                    bucket.push(m, capture_score(pos, m), i);
                }
                self.current.sort();
                self.bad_captures.sort();
            }
            Stage::Killers => {
                for (i, &m) in self.killers.iter().enumerate() {
                    let is_usable = !is_hash(m)
                        && !pos.is_capture(m)
                        && !m.is_promotion()
                        && pos.is_playable(m);
                    if is_usable {
                        self.current.push(m, 0, i);
                    }
                }
            }
            Stage::Quiets => {
                let mut moves = movegen::generate(pos, Wanted::Quiets);
                moves.retain(|m| !is_hash(*m) && !self.killers.contains(m));
                self.current = Ranked::later_first(moves, quiet_score);
            }
            Stage::BadCaptures => self.current = std::mem::take(&mut self.bad_captures),
        }
    }
}

#[cfg(test)]
mod tests;
