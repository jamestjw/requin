use crate::position::{Line, Position};
use crate::uci;

pub const SPECIAL_POSITIONS: [&str; 10] = [
    "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
    "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
    "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1",
    "n1n5/PPPk4/8/8/8/8/4Kppp/5N1N b - - 0 1",
    "5rkr/8/8/8/8/8/8/5RKR w HFhf - 0 1",
    "bqnb1rkr/pp3ppp/3ppn2/2p5/5P2/P2P4/NPP1P1PP/BQ1BNRKR w HFhf - 2 9",
    "1k6/8/8/8/8/8/8/4KR1R w F - 0 1",
    "4k3/8/8/8/8/8/8/qR1K4 w B - 0 1",
    "8/8/8/8/8/8/8/k3K2R w K - 0 1",
    "2b4k/8/8/3pP3/8/7K/8/8 w - d6 0 1",
];

pub struct Random(pub u64);

impl Random {
    pub fn pick<T: Copy>(&mut self, items: &[T]) -> Option<T> {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        let index = self.0.checked_rem(items.len() as u64)?;
        Some(items[index as usize])
    }
}

pub fn load(fen: &str) -> (Position, Line) {
    Position::from_fen(fen).unwrap_or_else(|error| panic!("{fen}: {error}"))
}

pub fn after(fen: &str, moves: &str) -> (Position, Line) {
    let command = format!("fen {fen} moves {moves}");
    let words: Vec<&str> = command.split_whitespace().collect();
    uci::parse_position(&words).unwrap()
}
