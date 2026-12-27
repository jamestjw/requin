use std::ops::{BitAnd, BitAndAssign, BitOr, BitOrAssign, BitXor, BitXorAssign, Not};

use crate::types::{Colour, Square};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub struct Bitboard(pub u64);

impl Bitboard {
    pub const EMPTY: Bitboard = Bitboard(0);
    pub const FILE_A: Bitboard = Bitboard(0x0101_0101_0101_0101);
    pub const FILE_H: Bitboard = Bitboard(0x8080_8080_8080_8080);
    pub const DARK_SQUARES: Bitboard = Bitboard(0xaa55_aa55_aa55_aa55);
    pub const BACK_RANKS: Bitboard = Bitboard(0xff00_0000_0000_00ff);

    pub const fn of(sq: Square) -> Bitboard {
        Bitboard(1 << sq.index())
    }

    pub const fn rank(rank: u8, colour: Colour) -> Bitboard {
        match colour {
            Colour::White => Bitboard(0xff << (8 * rank)),
            Colour::Black => Bitboard(0xff << (8 * (7 - rank))),
        }
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub const fn any(self) -> bool {
        self.0 != 0
    }

    pub const fn contains(self, sq: Square) -> bool {
        self.0 & (1 << sq.index()) != 0
    }

    pub const fn overlaps(self, other: Bitboard) -> bool {
        self.0 & other.0 != 0
    }

    pub const fn many(self) -> bool {
        self.0 & self.0.wrapping_sub(1) != 0
    }

    pub const fn count(self) -> usize {
        self.0.count_ones() as usize
    }

    pub const fn lowest(self) -> Bitboard {
        Bitboard(self.0 & self.0.wrapping_neg())
    }

    pub const fn first(self) -> Square {
        debug_assert!(self.0 != 0);
        Square::from_index(self.0.trailing_zeros() as usize)
    }

    pub const fn push(self, us: Colour) -> Bitboard {
        match us {
            Colour::White => Bitboard(self.0 << 8),
            Colour::Black => Bitboard(self.0 >> 8),
        }
    }

    pub const fn capture_right(self, us: Colour) -> Bitboard {
        match us {
            Colour::White => Bitboard((self.0 & !Self::FILE_H.0) << 9),
            Colour::Black => Bitboard((self.0 & !Self::FILE_A.0) >> 9),
        }
    }

    pub const fn capture_left(self, us: Colour) -> Bitboard {
        match us {
            Colour::White => Bitboard((self.0 & !Self::FILE_A.0) << 7),
            Colour::Black => Bitboard((self.0 & !Self::FILE_H.0) >> 7),
        }
    }
}

macro_rules! binary_operator {
    ($trait:ident, $method:ident, $assign_trait:ident, $assign_method:ident, $op:tt) => {
        impl $trait for Bitboard {
            type Output = Bitboard;

            fn $method(self, other: Bitboard) -> Bitboard {
                Bitboard(self.0 $op other.0)
            }
        }

        impl $assign_trait for Bitboard {
            fn $assign_method(&mut self, other: Bitboard) {
                *self = *self $op other;
            }
        }
    };
}

binary_operator!(BitAnd, bitand, BitAndAssign, bitand_assign, &);
binary_operator!(BitOr, bitor, BitOrAssign, bitor_assign, |);
binary_operator!(BitXor, bitxor, BitXorAssign, bitxor_assign, ^);

impl Not for Bitboard {
    type Output = Bitboard;

    fn not(self) -> Bitboard {
        Bitboard(!self.0)
    }
}

impl std::fmt::Debug for Bitboard {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.debug_set().entries(*self).finish()
    }
}

impl FromIterator<Square> for Bitboard {
    fn from_iter<I: IntoIterator<Item = Square>>(squares: I) -> Bitboard {
        squares
            .into_iter()
            .fold(Bitboard::EMPTY, |bb, sq| bb | Bitboard::of(sq))
    }
}

pub struct Squares(u64);

impl Iterator for Squares {
    type Item = Square;

    fn next(&mut self) -> Option<Square> {
        if self.0 == 0 {
            return None;
        }
        let sq = Square::from_index(self.0.trailing_zeros() as usize);
        self.0 &= self.0 - 1;
        Some(sq)
    }
}

impl IntoIterator for Bitboard {
    type Item = Square;
    type IntoIter = Squares;

    fn into_iter(self) -> Squares {
        Squares(self.0)
    }
}
