use shakmaty::{Board, ByColor, ByRole, CastlingMode, Chess, Color, PositionError, Setup};
use shakmaty_syzygy as files;

use crate::position::Position;
use crate::types::{Colour, PieceType};

const PATH_SEPARATOR: char = if cfg!(windows) { ';' } else { ':' };

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Wdl {
    Loss,
    Draw,
    Win,
}

#[derive(Default)]
pub struct Tablebase {
    tables: Option<files::Tablebase<Chess>>,
    max_pieces: usize,
}

impl Tablebase {
    pub fn load(path: &str) -> Tablebase {
        // SAFETY: the table files must not change while they are mapped.
        let mut tables = unsafe { files::Tablebase::with_mmap_filesystem() };
        for directory in path.split(PATH_SEPARATOR).filter(|d| !d.is_empty()) {
            let _ = tables.add_directory(directory);
        }
        Tablebase {
            max_pieces: tables.max_pieces(),
            tables: Some(tables),
        }
    }

    pub fn status(&self) -> String {
        match (&self.tables, self.max_pieces) {
            (None, _) => "Syzygy disabled".to_string(),
            (Some(_), 0) => "No Syzygy tables found".to_string(),
            (Some(_), n) => format!("Syzygy loaded (up to {n} pieces)"),
        }
    }

    pub fn probe(&self, pos: &Position) -> Option<Wdl> {
        if pos.occupied().count() > self.max_pieces
            || pos.rule50() != 0
            || pos.has_castling_rights()
        {
            return None;
        }
        self.tables
            .as_ref()?
            .probe_wdl_after_zeroing(&chess(pos)?)
            .ok()
            .map(|wdl| match wdl {
                files::Wdl::Win => Wdl::Win,
                files::Wdl::Loss => Wdl::Loss,
                _ => Wdl::Draw,
            })
    }
}

fn chess(pos: &Position) -> Option<Chess> {
    let kind = |kind| shakmaty::Bitboard(pos.kind(kind).0);
    let colour = |colour| shakmaty::Bitboard(pos.colour(colour).0);
    let by_role = ByRole {
        pawn: kind(PieceType::Pawn),
        knight: kind(PieceType::Knight),
        bishop: kind(PieceType::Bishop),
        rook: kind(PieceType::Rook),
        queen: kind(PieceType::Queen),
        king: kind(PieceType::King),
    };
    let by_color = ByColor {
        white: colour(Colour::White),
        black: colour(Colour::Black),
    };
    let setup = Setup {
        board: Board::try_from_bitboards(by_role, by_color).ok()?,
        turn: Color::from_white(pos.side_to_move() == Colour::White),
        ep_square: pos
            .ep_square()
            .map(|sq| shakmaty::Square::new(sq.index() as u32)),
        ..Setup::empty()
    };
    setup
        .position(CastlingMode::Chess960)
        .or_else(PositionError::ignore_impossible_check)
        .ok()
}

#[cfg(test)]
mod tests;
