use arrayvec::ArrayVec;

use crate::history::{EarlierMoves, History};
use crate::movegen::{self, MAX_MOVES, Wanted};
use crate::position::Position;
use crate::types::{Move, MoveKind, Piece, PieceType};

const GOOD_CAPTURE: i32 = 2_000_000;
const CAPTURE_HISTORY_PERCENT: i32 = 89;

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

    fn score(self) -> i32 {
        ((self.0 >> 32) as u32 ^ (1 << 31)) as i32
    }

    fn tiebreak(self) -> usize {
        (self.0 >> 16) as u16 as usize
    }
}

#[derive(Default)]
pub struct Ranked(ArrayVec<RankedMove, MAX_MOVES>);

impl Ranked {
    fn fill<'a>(
        &mut self,
        moves: impl IntoIterator<Item = &'a Move>,
        score: impl Fn(Move) -> Option<i32>,
    ) {
        self.0.clear();
        for (tiebreak, &m) in moves.into_iter().enumerate() {
            if let Some(score) = score(m) {
                self.0.push(RankedMove::new(m, score, tiebreak));
            }
        }
        self.0.sort_unstable();
    }

    pub fn fill_by_capture(&mut self, pos: &Position, wanted: Wanted) {
        let moves = movegen::generate(pos, wanted);
        self.fill(&moves, |m| Some(capture_score(pos, m)));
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
    m.is_promotion() || pos.see_at_least(m, 0)
}

pub fn wins_a_pawn(pos: &Position, capture: Move) -> bool {
    match capture.kind() {
        MoveKind::Promotion(to) => to == PieceType::Queen,
        _ => pos.see_at_least(capture, PieceType::Pawn.value()),
    }
}

pub struct Picked {
    pub stage: Stage,
    pub m: Move,
    pub history: i32,
}

pub struct MovePicker {
    stage: Stage,
    hash_move: Option<Move>,
    killers: Killers,
    earlier: EarlierMoves,
    current: Ranked,
    bad_captures: ArrayVec<RankedMove, MAX_MOVES>,
}

impl MovePicker {
    pub fn new(hash_move: Option<Move>, killers: Killers, earlier: EarlierMoves) -> MovePicker {
        let mut picker = MovePicker {
            stage: Stage::Hash,
            hash_move,
            killers,
            earlier,
            current: Ranked::default(),
            bad_captures: ArrayVec::new(),
        };
        picker.current.fill(&hash_move, |_| Some(0));
        picker
    }

    pub fn next(
        &mut self,
        pos: &Position,
        history: &History,
        is_futile: impl Fn(Move, i32) -> bool,
    ) -> Option<Picked> {
        loop {
            while let Some(ranked) = self.current.0.pop() {
                let m = ranked.unpack()?;
                if self.stage != Stage::GoodCaptures || is_good_capture(pos, m) {
                    let history = match self.stage {
                        Stage::Killers => history.quiet(pos, m, self.earlier),
                        Stage::Quiets => ranked.score(),
                        _ => 0,
                    };
                    return Some(Picked {
                        stage: self.stage,
                        m,
                        history,
                    });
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
            self.fill(pos, history, &is_futile);
        }
    }

    fn fill(&mut self, pos: &Position, history: &History, is_futile: impl Fn(Move, i32) -> bool) {
        let is_hash = |m| self.hash_move == Some(m);
        let quiet_score = |m| history.quiet(pos, m, self.earlier);
        let capture_score =
            |m| capture_score(pos, m) + history.capture(pos, m) * CAPTURE_HISTORY_PERCENT / 100;
        match self.stage {
            Stage::Hash => {}
            Stage::Evasions => {
                let moves = movegen::generate(pos, Wanted::Evasions);
                self.current.fill(&moves, |m| {
                    (!is_hash(m)).then(|| {
                        if !pos.is_capture(m) {
                            quiet_score(m)
                        } else if is_good_capture(pos, m) {
                            GOOD_CAPTURE + capture_score(m)
                        } else {
                            -GOOD_CAPTURE + capture_score(m)
                        }
                    })
                });
            }
            Stage::GoodCaptures => {
                let moves = movegen::generate(pos, Wanted::CapturesAndQueening);
                let first_generated_wins_ties = moves.iter().rev();
                self.current.fill(first_generated_wins_ties, |m| {
                    (!is_hash(m)).then(|| capture_score(m))
                });
            }
            Stage::Killers => self.current.fill(&self.killers, |m| {
                (pos.is_quiet(m) && !is_hash(m) && pos.is_playable(m)).then_some(0)
            }),
            Stage::Quiets => {
                let moves = movegen::generate(pos, Wanted::Quiets);
                self.current.fill(&moves, |m| {
                    let is_new = !is_hash(m) && !self.killers.contains(&m);
                    is_new
                        .then(|| quiet_score(m))
                        .filter(|&history| !is_futile(m, history))
                });
            }
            Stage::BadCaptures => {
                let rescored = self.bad_captures.iter().filter_map(|ranked| {
                    let m = ranked.unpack()?;
                    Some(RankedMove::new(m, capture_score(m), ranked.tiebreak()))
                });
                self.current.0.extend(rescored);
                self.current.0.sort_unstable();
            }
        }
    }
}

#[cfg(test)]
mod tests;
