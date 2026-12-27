use crate::movegen;
use crate::position::{Line, Position};
use crate::types::Move;

pub fn perft(pos: &Position, line: &mut Line, depth: u32) -> u64 {
    if depth == 0 {
        return 1;
    }
    let moves = movegen::legal(pos);
    if depth == 1 {
        return moves.len() as u64;
    }
    moves
        .into_iter()
        .map(|m| perft(&pos.play(m, line).0, line, depth - 1))
        .sum()
}

pub fn divide(pos: &Position, line: &mut Line, depth: u32) -> Vec<(Move, u64)> {
    movegen::legal(pos)
        .into_iter()
        .map(|m| (m, perft(&pos.play(m, line).0, line, depth - 1)))
        .collect()
}
