use crate::bitboard::Bitboard;
use crate::types::{Colour, PieceType, Square};

const BISHOP_STEPS: [(i32, i32); 4] = [(1, 1), (1, -1), (-1, -1), (-1, 1)];
const ROOK_STEPS: [(i32, i32); 4] = [(0, 1), (0, -1), (1, 0), (-1, 0)];
const KNIGHT_STEPS: [(i32, i32); 8] = [
    (1, 2),
    (2, 1),
    (2, -1),
    (1, -2),
    (-1, -2),
    (-2, -1),
    (-2, 1),
    (-1, 2),
];
const KING_STEPS: [(i32, i32); 8] = [
    (0, 1),
    (1, 1),
    (1, 0),
    (1, -1),
    (0, -1),
    (-1, -1),
    (-1, 0),
    (-1, 1),
];

const BISHOP_MAGICS: [u64; 64] = [
    0x0b84100208210810,
    0x0082080304059808,
    0x0804680085080002,
    0x0048228020050204,
    0xc00424200291a000,
    0x0001013840002800,
    0x0840640404402001,
    0x1000840088210880,
    0x0004045004084080,
    0x0002200102408102,
    0x0000211204045004,
    0x0420a82040400000,
    0x2000120210c10802,
    0x2000808820880804,
    0x4000088848221000,
    0x4000088848221000,
    0x0008401042080863,
    0x0008401042080863,
    0x0428440408060190,
    0x0024001801206010,
    0x0101029820080c00,
    0x0122004522100a00,
    0x002c000a10820800,
    0x2000808820880804,
    0x8898420420840130,
    0x8898420420840130,
    0x0224010088880100,
    0x0082080004004008,
    0x0000802042020040,
    0x80080040080c0200,
    0x0224010088880100,
    0x0064430220540200,
    0x0001101200400400,
    0x0004042540a04504,
    0x1004002800040840,
    0x0910020080080080,
    0x04c8020400401100,
    0x000098020000c301,
    0x00080105000400e0,
    0x1000840088210880,
    0x0021100210002000,
    0x2000808820880804,
    0x9090402410000100,
    0x4002014200808800,
    0x210010201042a200,
    0x3010202080200100,
    0x00044800c1000402,
    0x4008020040400208,
    0x0840640404402001,
    0x0480420090490080,
    0x0810012211500102,
    0x2000808820880804,
    0x00710050020a0440,
    0x0004045004084080,
    0x0b84100208210810,
    0x0082080304059808,
    0x1000840088210880,
    0x4000088848221000,
    0x12a0000104014440,
    0x1052800119040900,
    0x0080000044218600,
    0x0204202004300081,
    0x0004045004084080,
    0x0b84100208210810,
];

const ROOK_MAGICS: [u64; 64] = [
    0x0080001080204002,
    0x0040004010002000,
    0x0880200008100080,
    0x4100100100040920,
    0x0200200408020011,
    0x0280020080140001,
    0x4c00080401102082,
    0x6080002280014500,
    0x0000802080004000,
    0x4040400050002000,
    0x3000802000801000,
    0x4204800800100080,
    0x0000800800040080,
    0x0002800200800400,
    0x4201000100020004,
    0x0061000200f08900,
    0x005a818002244000,
    0x0000808040002000,
    0x0101010010200040,
    0x2080808008001001,
    0x20828500080101b0,
    0x0002808002000400,
    0x02252c0010081302,
    0x04110a0000442c85,
    0x4202400280008028,
    0x0190004040002010,
    0x0202200480100282,
    0x0000280180300082,
    0x0160080080040082,
    0x00c4040080020080,
    0x0412420400014810,
    0x01000d8200240251,
    0x0180844008800021,
    0x0910002010400040,
    0x8600200282801000,
    0x1010080480801000,
    0x4000100501000800,
    0x0404008004804200,
    0xc011080144000290,
    0x202424004600049d,
    0x0080002000404008,
    0x0010500020004000,
    0x1000200041010012,
    0x1040100008008080,
    0x0400080004008080,
    0x0000040002008080,
    0x1188010210040008,
    0x0001808400420001,
    0x1080204100800100,
    0x6010034008200840,
    0x10002001c1029100,
    0x4000201001000900,
    0x8003000410080100,
    0x0000040002008080,
    0x0228011002080400,
    0x0200800041002080,
    0x0003008000204035,
    0x0109004010248206,
    0x2000200102081041,
    0xc840210070000825,
    0x2052000805102082,
    0x6011002804000607,
    0x1418280610108d04,
    0x000220811040240a,
];

const BISHOP_TABLE_SIZE: usize = 0x1480;
const ROOK_TABLE_SIZE: usize = 0x19000;

const fn reach(sq: usize, steps: &[(i32, i32)], occupied: u64, max_steps: u32) -> u64 {
    let mut attacks = 0;
    let mut i = 0;
    while i < steps.len() {
        let (file_step, rank_step) = steps[i];
        let mut file = (sq % 8) as i32 + file_step;
        let mut rank = (sq / 8) as i32 + rank_step;
        let mut taken = 0;
        while taken < max_steps && file >= 0 && file < 8 && rank >= 0 && rank < 8 {
            let bit = 1 << (rank * 8 + file);
            attacks |= bit;
            if occupied & bit != 0 {
                break;
            }
            file += file_step;
            rank += rank_step;
            taken += 1;
        }
        i += 1;
    }
    attacks
}

const fn edges(sq: usize) -> u64 {
    let (file, rank) = (0x0101_0101_0101_0101 << (sq % 8), 0xff << (sq / 8 * 8));
    (Bitboard::BACK_RANKS.0 & !rank) | ((Bitboard::FILE_A.0 | Bitboard::FILE_H.0) & !file)
}

#[derive(Clone, Copy)]
struct Magic {
    mask: u64,
    factor: u64,
    offset: u32,
    shift: u32,
}

impl Magic {
    const fn index(&self, occupied: u64) -> usize {
        ((occupied & self.mask).wrapping_mul(self.factor) >> self.shift) as usize
            + self.offset as usize
    }
}

const fn magics(factors: &[u64; 64], steps: &[(i32, i32)]) -> [Magic; 64] {
    let empty = Magic {
        mask: 0,
        factor: 0,
        offset: 0,
        shift: 0,
    };
    let mut magics = [empty; 64];
    let mut offset = 0;
    let mut sq = 0;
    while sq < 64 {
        let mask = reach(sq, steps, 0, 7) & !edges(sq);
        magics[sq] = Magic {
            mask,
            factor: factors[sq],
            offset,
            shift: 64 - mask.count_ones(),
        };
        offset += 1 << mask.count_ones();
        sq += 1;
    }
    magics
}

const fn slider_table<const SIZE: usize>(
    magics: &[Magic; 64],
    steps: &[(i32, i32)],
) -> [Bitboard; SIZE] {
    let mut table = [Bitboard::EMPTY; SIZE];
    let mut sq = 0;
    while sq < 64 {
        let mask = magics[sq].mask;
        let mut occupied: u64 = 0;
        loop {
            table[magics[sq].index(occupied)] = Bitboard(reach(sq, steps, occupied, 7));
            occupied = occupied.wrapping_sub(mask) & mask;
            if occupied == 0 {
                break;
            }
        }
        sq += 1;
    }
    table
}

const fn leaper_table(steps: &[(i32, i32)]) -> [Bitboard; 64] {
    let mut table = [Bitboard::EMPTY; 64];
    let mut sq = 0;
    while sq < 64 {
        table[sq] = Bitboard(reach(sq, steps, 0, 1));
        sq += 1;
    }
    table
}

const fn line_tables() -> ([[Bitboard; 64]; 64], [[Bitboard; 64]; 64]) {
    let mut lines = [[Bitboard::EMPTY; 64]; 64];
    let mut between = [[Bitboard::EMPTY; 64]; 64];
    let directions = [&BISHOP_STEPS, &ROOK_STEPS];
    let mut from = 0;
    while from < 64 {
        let mut to = 0;
        while to < 64 {
            let ends = (1 << from) | (1 << to);
            let mut i = 0;
            while i < 2 {
                let steps = directions[i];
                if reach(from, steps, 0, 7) & (1 << to) != 0 {
                    lines[from][to] =
                        Bitboard((reach(from, steps, 0, 7) & reach(to, steps, 0, 7)) | ends);
                    between[from][to] =
                        Bitboard(reach(from, steps, 1 << to, 7) & reach(to, steps, 1 << from, 7));
                }
                i += 1;
            }
            between[from][to].0 |= 1 << to;
            to += 1;
        }
        from += 1;
    }
    (lines, between)
}

static BISHOPS: [Magic; 64] = magics(&BISHOP_MAGICS, &BISHOP_STEPS);
static ROOKS: [Magic; 64] = magics(&ROOK_MAGICS, &ROOK_STEPS);
static KNIGHT_ATTACKS: [Bitboard; 64] = leaper_table(&KNIGHT_STEPS);
static KING_ATTACKS: [Bitboard; 64] = leaper_table(&KING_STEPS);
static PAWN_ATTACKS: [[Bitboard; 64]; 2] = [
    leaper_table(&[(1, 1), (-1, 1)]),
    leaper_table(&[(1, -1), (-1, -1)]),
];
static LINES: [[Bitboard; 64]; 64] = line_tables().0;
static BETWEEN: [[Bitboard; 64]; 64] = line_tables().1;

#[allow(long_running_const_eval)]
static BISHOP_ATTACKS: [Bitboard; BISHOP_TABLE_SIZE] = slider_table(&BISHOPS, &BISHOP_STEPS);
#[allow(long_running_const_eval)]
static ROOK_ATTACKS: [Bitboard; ROOK_TABLE_SIZE] = slider_table(&ROOKS, &ROOK_STEPS);

pub fn bishop(sq: Square, occupied: Bitboard) -> Bitboard {
    BISHOP_ATTACKS[BISHOPS[sq.index()].index(occupied.0)]
}

pub fn rook(sq: Square, occupied: Bitboard) -> Bitboard {
    ROOK_ATTACKS[ROOKS[sq.index()].index(occupied.0)]
}

pub fn queen(sq: Square, occupied: Bitboard) -> Bitboard {
    bishop(sq, occupied) | rook(sq, occupied)
}

pub fn knight(sq: Square) -> Bitboard {
    KNIGHT_ATTACKS[sq.index()]
}

pub fn king(sq: Square) -> Bitboard {
    KING_ATTACKS[sq.index()]
}

pub fn pawn(colour: Colour, sq: Square) -> Bitboard {
    PAWN_ATTACKS[colour.index()][sq.index()]
}

pub fn piece(kind: PieceType, colour: Colour, sq: Square, occupied: Bitboard) -> Bitboard {
    match kind {
        PieceType::Pawn => pawn(colour, sq),
        PieceType::Knight => knight(sq),
        PieceType::Bishop => bishop(sq, occupied),
        PieceType::Rook => rook(sq, occupied),
        PieceType::Queen => queen(sq, occupied),
        PieceType::King => king(sq),
    }
}

// The whole line through both squares, or nothing if no line joins them.
pub fn line(a: Square, b: Square) -> Bitboard {
    LINES[a.index()][b.index()]
}

// Excludes `from` and includes `to`, even when no line joins them.
pub fn between(from: Square, to: Square) -> Bitboard {
    BETWEEN[from.index()][to.index()]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sq(name: &str) -> Square {
        Square::parse(name).unwrap()
    }

    fn squares(names: &str) -> Bitboard {
        names.split_whitespace().map(sq).collect()
    }

    #[test]
    fn sliders_stop_at_the_first_piece() {
        assert_eq!(bishop(sq("a1"), squares("d4 e5")), squares("b2 c3 d4"));
        assert_eq!(
            rook(sq("e4"), squares("e5 e6 c4")),
            squares("e1 e2 e3 e5 c4 d4 f4 g4 h4")
        );
        assert_eq!(
            bishop(sq("a1"), squares("a1")),
            squares("b2 c3 d4 e5 f6 g7 h8")
        );
    }

    #[test]
    fn magic_lookups_match_walked_rays() {
        let mut occupied = 0x9e37_79b9_7f4a_7c15_u64;
        for _ in 0..2000 {
            occupied = occupied.wrapping_mul(0xd134_2543_de82_ef95).wrapping_add(1);
            for from in Square::all() {
                let walk = |steps| Bitboard(reach(from.index(), steps, occupied, 7));
                assert_eq!(bishop(from, Bitboard(occupied)), walk(&BISHOP_STEPS));
                assert_eq!(rook(from, Bitboard(occupied)), walk(&ROOK_STEPS));
            }
        }
    }

    #[test]
    fn leapers_stay_on_the_board() {
        assert_eq!(king(sq("h8")), squares("h7 g8 g7"));
        assert_eq!(knight(sq("a3")), squares("b5 c4 c2 b1"));
        assert_eq!(pawn(Colour::White, sq("a2")), squares("b3"));
        assert_eq!(pawn(Colour::Black, sq("e5")), squares("d4 f4"));
    }

    #[test]
    fn lines_cross_the_board_and_segments_include_the_target() {
        assert_eq!(line(sq("c4"), sq("f7")), squares("a2 b3 c4 d5 e6 f7 g8"));
        assert_eq!(line(sq("e4"), sq("f6")), Bitboard::EMPTY);
        assert_eq!(between(sq("c4"), sq("f7")), squares("d5 e6 f7"));
        assert_eq!(between(sq("e6"), sq("f8")), squares("f8"));
    }
}
