use crate::types::{Move, Piece};

const LIMIT: i32 = 16000;
const MOVES_PER_PIECE: usize = 64 * 64;

// Remembers which quiet moves caused cutoffs. Scores stay within the limit.
pub struct History(Box<[i16]>);

impl Default for History {
    fn default() -> Self {
        History(vec![0; Piece::ALL.len() * MOVES_PER_PIECE].into_boxed_slice())
    }
}

fn index(m: Move, piece: Piece) -> usize {
    piece.index() * MOVES_PER_PIECE + m.from_to()
}

impl History {
    pub fn get(&self, m: Move, piece: Piece) -> i32 {
        self.0[index(m, piece)].into()
    }

    pub fn reward(&mut self, m: Move, piece: Piece, depth: i32) {
        self.adjust(m, piece, LIMIT.min(depth * depth));
    }

    pub fn penalize(&mut self, m: Move, piece: Piece, depth: i32) {
        self.adjust(m, piece, -LIMIT.min(depth * depth));
    }

    fn adjust(&mut self, m: Move, piece: Piece, bonus: i32) {
        let score = &mut self.0[index(m, piece)];
        let old = i32::from(*score);
        *score = (old + bonus - old * bonus.abs() / LIMIT) as i16;
    }

    pub fn decay(&mut self) {
        for score in &mut self.0 {
            *score /= 2;
        }
    }
}
