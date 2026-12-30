use crate::position::Position;
use crate::types::{Move, Piece};

const LIMIT: i32 = 16000;
const MAX_BONUS: i32 = 4200;
const REWARD_PERCENT: i32 = 131;
const PENALTY_PERCENT: i32 = 157;
const REPLY_PERCENT: i32 = 127;
const FOLLOW_UP_PERCENT: i32 = 65;

const PIECES: usize = Piece::ALL.len();
const VICTIMS: usize = PIECES + 1;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PieceTo(u16);

impl PieceTo {
    const COUNT: usize = PIECES * 64;

    pub fn new(pos: &Position, m: Move) -> PieceTo {
        PieceTo((pos.moved_piece(m).index() * 64 + m.dst().index()) as u16)
    }

    fn index(self) -> usize {
        self.0.into()
    }
}

#[derive(Clone, Copy, Default)]
pub struct EarlierMoves {
    pub opponent: Option<PieceTo>,
    pub own: Option<PieceTo>,
}

type Table<const ROW: usize> = Box<[[i16; ROW]]>;

fn table<const ROW: usize>(rows: usize) -> Table<ROW> {
    vec![[0; ROW]; rows].into_boxed_slice()
}

pub struct History {
    by_move: Table<{ 64 * 64 }>,
    by_reply: Table<{ PieceTo::COUNT }>,
    by_follow_up: Table<{ PieceTo::COUNT }>,
    by_capture: Table<VICTIMS>,
}

impl Default for History {
    fn default() -> Self {
        History {
            by_move: table(PIECES),
            by_reply: table(PieceTo::COUNT),
            by_follow_up: table(PieceTo::COUNT),
            by_capture: table(PieceTo::COUNT),
        }
    }
}

fn victim_index(pos: &Position, m: Move) -> usize {
    pos.piece_on(m.dst()).map_or(PIECES, Piece::index)
}

fn blend(score: &mut i16, change: i32) {
    let old = i32::from(*score);
    *score = (old + change - old * change.abs() / LIMIT) as i16;
}

impl History {
    pub fn quiet(&self, pos: &Position, m: Move, earlier: EarlierMoves) -> i32 {
        let to = PieceTo::new(pos, m).index();
        let after = |table: &Table<{ PieceTo::COUNT }>, earlier: Option<PieceTo>| {
            earlier.map_or(0, |earlier| i32::from(table[earlier.index()][to]))
        };
        i32::from(self.by_move[pos.moved_piece(m).index()][m.from_to()])
            + after(&self.by_reply, earlier.opponent) * REPLY_PERCENT / 100
            + after(&self.by_follow_up, earlier.own) * FOLLOW_UP_PERCENT / 100
    }

    pub fn capture(&self, pos: &Position, m: Move) -> i32 {
        self.by_capture[PieceTo::new(pos, m).index()][victim_index(pos, m)].into()
    }

    pub fn learn_from_cutoff(
        &mut self,
        pos: &Position,
        earlier: EarlierMoves,
        best: Move,
        tried: &[Move],
        depth: i32,
    ) {
        let bonus = MAX_BONUS.min(16 * depth * depth + 128 * (depth - 1));
        self.adjust(pos, earlier, best, bonus * REWARD_PERCENT / 100);
        let best_is_quiet = pos.is_quiet(best);
        for &m in tried {
            if best_is_quiet || !pos.is_quiet(m) {
                self.adjust(pos, earlier, m, -(bonus * PENALTY_PERCENT / 100));
            }
        }
    }

    fn adjust(&mut self, pos: &Position, earlier: EarlierMoves, m: Move, change: i32) {
        let to = PieceTo::new(pos, m).index();
        if !pos.is_quiet(m) {
            blend(&mut self.by_capture[to][victim_index(pos, m)], change);
            return;
        }
        let piece = pos.moved_piece(m).index();
        blend(&mut self.by_move[piece][m.from_to()], change);
        if let Some(opponent) = earlier.opponent {
            blend(&mut self.by_reply[opponent.index()][to], change);
        }
        if let Some(own) = earlier.own {
            blend(&mut self.by_follow_up[own.index()][to], change);
        }
    }
}
