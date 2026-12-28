use std::fmt;
use std::ops::Not;

pub const MAX_PLY: usize = 128;

pub const DRAW: i32 = 0;
pub const INFINITE: i32 = 32001;
pub const MATE: i32 = 32000;
pub const MATE_IN_MAX_PLY: i32 = MATE - MAX_PLY as i32;
pub const TB_WIN: i32 = MATE_IN_MAX_PLY - 1;
pub const TB_WIN_IN_MAX_PLY: i32 = TB_WIN - MAX_PLY as i32;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Colour {
    White,
    Black,
}

impl Colour {
    pub const ALL: [Colour; 2] = [Colour::White, Colour::Black];

    pub const fn index(self) -> usize {
        self as usize
    }
}

impl Not for Colour {
    type Output = Colour;

    fn not(self) -> Colour {
        match self {
            Colour::White => Colour::Black,
            Colour::Black => Colour::White,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum PieceType {
    Pawn,
    Knight,
    Bishop,
    Rook,
    Queen,
    King,
}

impl PieceType {
    pub const ALL: [PieceType; 6] = [
        PieceType::Pawn,
        PieceType::Knight,
        PieceType::Bishop,
        PieceType::Rook,
        PieceType::Queen,
        PieceType::King,
    ];

    pub const fn index(self) -> usize {
        self as usize
    }

    pub const fn value(self) -> i32 {
        [208, 781, 825, 1276, 2538, 0][self as usize]
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Piece {
    WhitePawn,
    WhiteKnight,
    WhiteBishop,
    WhiteRook,
    WhiteQueen,
    WhiteKing,
    BlackPawn,
    BlackKnight,
    BlackBishop,
    BlackRook,
    BlackQueen,
    BlackKing,
}

impl Piece {
    pub const ALL: [Piece; 12] = [
        Piece::WhitePawn,
        Piece::WhiteKnight,
        Piece::WhiteBishop,
        Piece::WhiteRook,
        Piece::WhiteQueen,
        Piece::WhiteKing,
        Piece::BlackPawn,
        Piece::BlackKnight,
        Piece::BlackBishop,
        Piece::BlackRook,
        Piece::BlackQueen,
        Piece::BlackKing,
    ];

    const LETTERS: &'static [u8; 12] = b"PNBRQKpnbrqk";

    pub const fn new(colour: Colour, kind: PieceType) -> Piece {
        Piece::ALL[colour as usize * 6 + kind as usize]
    }

    pub fn from_letter(letter: u8) -> Option<Piece> {
        let index = Piece::LETTERS.iter().position(|&l| l == letter)?;
        Some(Piece::ALL[index])
    }

    pub const fn letter(self) -> char {
        Piece::LETTERS[self as usize] as char
    }

    pub const fn index(self) -> usize {
        self as usize
    }

    pub const fn kind(self) -> PieceType {
        const KINDS: [PieceType; 12] = {
            let mut kinds = [PieceType::Pawn; 12];
            let mut i = 0;
            while i < 12 {
                kinds[i] = PieceType::ALL[i % 6];
                i += 1;
            }
            kinds
        };
        KINDS[self as usize]
    }

    pub const fn colour(self) -> Colour {
        if (self as u8) < 6 {
            Colour::White
        } else {
            Colour::Black
        }
    }

    pub const fn value(self) -> i32 {
        self.kind().value()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Square(u8);

impl Square {
    pub const fn new(file: u8, rank: u8) -> Square {
        assert!(file < 8 && rank < 8);
        Square(rank * 8 + file)
    }

    pub const fn from_index(index: usize) -> Square {
        Square((index & 63) as u8)
    }

    pub fn all() -> impl DoubleEndedIterator<Item = Square> {
        (0..64).map(Square)
    }

    pub const fn index(self) -> usize {
        (self.0 & 63) as usize
    }

    pub const fn file(self) -> u8 {
        self.0 & 7
    }

    pub const fn rank(self) -> u8 {
        self.0 >> 3
    }

    pub fn distance(self, other: Square) -> i32 {
        let files = self.file().abs_diff(other.file());
        let ranks = self.rank().abs_diff(other.rank());
        files.max(ranks).into()
    }

    pub const fn flip_rank(self) -> Square {
        Square(self.0 ^ 56)
    }

    pub const fn relative(self, colour: Colour) -> Square {
        match colour {
            Colour::White => self,
            Colour::Black => self.flip_rank(),
        }
    }

    pub const fn offset(self, by: i8) -> Square {
        Square(self.0.wrapping_add_signed(by) & 63)
    }

    pub const fn behind(self, colour: Colour) -> Square {
        match colour {
            Colour::White => self.offset(-8),
            Colour::Black => self.offset(8),
        }
    }

    pub fn parse(name: &str) -> Option<Square> {
        match name.as_bytes() {
            [file @ b'a'..=b'h', rank @ b'1'..=b'8'] => Some(Square::new(file - b'a', rank - b'1')),
            _ => None,
        }
    }
}

impl fmt::Display for Square {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let file = (b'a' + self.file()) as char;
        write!(f, "{file}{}", self.rank() + 1)
    }
}

impl fmt::Debug for Square {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MoveKind {
    Normal,
    Promotion(PieceType),
    EnPassant,
    Castling,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Move(u16);

impl Move {
    pub const fn new(src: Square, dst: Square, kind: MoveKind) -> Move {
        let flags = match kind {
            MoveKind::Normal => 0,
            MoveKind::Promotion(to) => (1 << 14) | ((to as u16 - 1) << 12),
            MoveKind::EnPassant => 2 << 14,
            MoveKind::Castling => 3 << 14,
        };
        Move(flags | ((src.0 as u16) << 6) | dst.0 as u16)
    }

    pub const fn normal(src: Square, dst: Square) -> Move {
        Move::new(src, dst, MoveKind::Normal)
    }

    pub const fn from_bits(bits: u16) -> Option<Move> {
        if bits == 0 { None } else { Some(Move(bits)) }
    }

    pub const fn bits(self) -> u16 {
        self.0
    }

    pub const fn src(self) -> Square {
        Square::from_index((self.0 >> 6) as usize)
    }

    pub const fn dst(self) -> Square {
        Square::from_index(self.0 as usize)
    }

    pub const fn from_to(self) -> usize {
        (self.0 & 0xfff) as usize
    }

    pub const fn kind(self) -> MoveKind {
        match self.0 >> 14 {
            0 => MoveKind::Normal,
            1 => MoveKind::Promotion(match (self.0 >> 12) & 3 {
                0 => PieceType::Knight,
                1 => PieceType::Bishop,
                2 => PieceType::Rook,
                _ => PieceType::Queen,
            }),
            2 => MoveKind::EnPassant,
            _ => MoveKind::Castling,
        }
    }

    pub const fn is_promotion(self) -> bool {
        self.0 >> 14 == 1
    }

    pub const fn is_castling(self) -> bool {
        self.0 >> 14 == 3
    }

    pub const fn is_en_passant(self) -> bool {
        self.0 >> 14 == 2
    }
}

impl fmt::Display for Move {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let (src, dst) = (self.src(), self.dst());
        match self.kind() {
            MoveKind::Castling => {
                let file = if dst > src { 6 } else { 2 };
                write!(f, "{src}{}", Square::new(file, src.rank()))
            }
            MoveKind::Promotion(to) => {
                write!(f, "{src}{dst}{}", Piece::new(Colour::Black, to).letter())
            }
            MoveKind::Normal | MoveKind::EnPassant => write!(f, "{src}{dst}"),
        }
    }
}

impl fmt::Debug for Move {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sq(name: &str) -> Square {
        Square::parse(name).unwrap()
    }

    #[test]
    fn moves_keep_their_squares_and_kind() {
        let kinds = [
            MoveKind::Normal,
            MoveKind::EnPassant,
            MoveKind::Castling,
            MoveKind::Promotion(PieceType::Knight),
            MoveKind::Promotion(PieceType::Queen),
        ];
        for kind in kinds {
            let m = Move::new(sq("b7"), sq("c8"), kind);
            assert_eq!((m.src(), m.dst(), m.kind()), (sq("b7"), sq("c8"), kind));
        }
    }

    #[test]
    fn moves_print_in_uci_notation() {
        let show = |src, dst, kind| Move::new(sq(src), sq(dst), kind).to_string();
        assert_eq!(show("e2", "e4", MoveKind::Normal), "e2e4");
        assert_eq!(show("e1", "h1", MoveKind::Castling), "e1g1");
        assert_eq!(show("e8", "a8", MoveKind::Castling), "e8c8");
        let promotion = MoveKind::Promotion(PieceType::Knight);
        assert_eq!(show("a7", "b8", promotion), "a7b8n");
    }

    #[test]
    fn relative_squares_mirror_the_ranks() {
        assert_eq!(sq("e4").relative(Colour::Black), sq("e5"));
        assert_eq!(sq("a2").relative(Colour::Black), sq("a7"));
        assert_eq!(sq("a2").relative(Colour::White), sq("a2"));
    }
}
