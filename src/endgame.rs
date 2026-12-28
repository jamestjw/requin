use crate::bitboard::Bitboard;
use crate::position::Position;
use crate::types::{Colour, PieceType, Square};

pub fn bishop_knight_mate_score(pos: &Position) -> Option<i32> {
    if pos.occupied().count() != 4 {
        return None;
    }
    let has_both = |&colour: &Colour| {
        [PieceType::Bishop, PieceType::Knight]
            .into_iter()
            .all(|kind| pos.pieces(colour, kind).any())
    };
    let attacker = Colour::ALL.into_iter().find(has_both)?;
    let bishop = pos.pieces(attacker, PieceType::Bishop).first();
    let knight = pos.pieces(attacker, PieceType::Knight).first();
    let defender = pos.king(!attacker);
    let score = PieceType::Bishop.value()
        + PieceType::Knight.value()
        + confinement_bonus(defender, bishop)
        + 32 * (7 - defender.distance(pos.king(attacker)))
        + 12 * (7 - defender.distance(knight));
    Some(if attacker == pos.side_to_move() {
        score
    } else {
        -score
    })
}

fn confinement_bonus(defender: Square, bishop: Square) -> i32 {
    let (file, rank) = (i32::from(defender.file()), i32::from(defender.rank()));
    let closeness_to_matching_corner = if Bitboard::DARK_SQUARES.contains(bishop) {
        (file + rank - 7).abs()
    } else {
        (file - rank).abs()
    };
    let edge_distance = file.min(7 - file).min(rank).min(7 - rank);
    80 * closeness_to_matching_corner + 48 * (3 - edge_distance)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::load;

    fn score(fen: &str) -> Option<i32> {
        bishop_knight_mate_score(&load(fen).0)
    }

    #[test]
    fn the_lone_king_is_driven_to_a_corner_of_the_bishops_colour() {
        let right = score("7k/8/5K2/8/3B4/4N3/8/8 w - - 1 1").unwrap();
        let wrong = score("k7/8/2K5/8/3B4/4N3/8/8 w - - 1 1").unwrap();
        assert!(right > wrong && wrong > 0);
        for (fen, expected) in [
            ("k7/8/2K5/8/4B3/3N4/8/8 w - - 1 1", right),
            ("7k/8/5K2/8/3B4/4N3/8/8 b - - 1 1", -right),
            ("8/8/4n3/3b4/8/5k2/8/7K b - - 1 1", right),
            ("8/8/4n3/3b4/8/5k2/8/7K w - - 1 1", -right),
        ] {
            assert_eq!(score(fen), Some(expected), "{fen}");
        }
    }

    #[test]
    fn other_material_has_no_special_score() {
        for fen in [
            "7k/8/5K2/8/3B4/4N3/1P6/8 w - - 1 1",
            "7k/8/5K2/8/3B4/4n3/8/8 w - - 1 1",
            "7k/8/5K2/8/3B4/4B3/8/8 w - - 1 1",
        ] {
            assert_eq!(score(fen), None, "{fen}");
        }
    }
}
