use crate::types::{Piece, Square};

pub struct Keys {
    pub side: u64,
    pub pieces: [[u64; 64]; 12],
    pub en_passant: [u64; 8],
    pub castling: [u64; 16],
}

// This is the state of OCaml's `Random` generator after `Random.init 42`. OxRequin
// draws its keys from the same state. Equal keys make both engines use the same
// slots of the transposition table.
struct Generator {
    increment: u64,
    linear: u64,
    xor: [u64; 2],
}

impl Generator {
    const fn new() -> Generator {
        Generator {
            increment: 0x4947_de6c_38ac_789b,
            linear: 0x5597_c1e1_7420_ff22,
            xor: [0x7292_779d_80f4_b248, 0xa25a_2742_eab7_c8aa],
        }
    }

    const fn next(&mut self) -> u64 {
        const MIX: u64 = 0xdaba_0b6e_b093_22e3;
        let mut z = self.linear.wrapping_add(self.xor[0]);
        z = (z ^ (z >> 32)).wrapping_mul(MIX);
        z = (z ^ (z >> 32)).wrapping_mul(MIX);
        z ^= z >> 32;
        self.linear = self
            .linear
            .wrapping_mul(0xd134_2543_de82_ef95)
            .wrapping_add(self.increment);
        let [low, high] = self.xor;
        let high = high ^ low;
        self.xor = [
            low.rotate_left(24) ^ high ^ (high << 16),
            high.rotate_left(37),
        ];
        z
    }

    const fn draw<const N: usize>(&mut self) -> [u64; N] {
        let mut keys = [0; N];
        let mut i = 0;
        while i < N {
            keys[i] = self.next();
            i += 1;
        }
        keys
    }
}

const fn keys() -> Keys {
    let mut generator = Generator::new();
    let side = generator.next();
    let _unused_pawn_key = generator.next();
    let mut pieces = [[0; 64]; 12];
    let mut piece = 0;
    while piece < 12 {
        pieces[piece] = generator.draw();
        piece += 1;
    }
    Keys {
        side,
        pieces,
        en_passant: generator.draw(),
        castling: generator.draw(),
    }
}

pub static KEYS: Keys = keys();

pub fn piece(piece: Piece, sq: Square) -> u64 {
    KEYS.pieces[piece.index()][sq.index()]
}

pub fn en_passant(sq: Option<Square>) -> u64 {
    sq.map_or(0, |sq| KEYS.en_passant[(sq.file() & 7) as usize])
}

pub fn castling(rights: u8) -> u64 {
    KEYS.castling[(rights & 15) as usize]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_match_oxrequin() {
        assert_eq!(KEYS.side, 0x71dc_1af5_ba2b_b8b8);
        assert_eq!(KEYS.pieces[0][0], 0x5f90_605f_ac20_b59b);
        assert_eq!(KEYS.castling[15], 0x0aab_0aff_7049_587e);
    }
}
