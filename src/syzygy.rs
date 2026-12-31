use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use shakmaty::{
    Board, ByColor, ByRole, CastlingMode, Chess, Color, Position as _, PositionError, Setup,
};
use shakmaty_syzygy as files;
use shakmaty_syzygy::Dtz;

use crate::position::{Line, Position};
use crate::types::{Colour, Move, PieceType};

const PATH_SEPARATOR: char = if cfg!(windows) { ';' } else { ':' };
const SAFE_WIN: i32 = 1000;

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
    unusable_files: usize,
}

impl Tablebase {
    pub fn load(path: &str) -> Tablebase {
        let paths: Vec<PathBuf> = path
            .split(PATH_SEPARATOR)
            .filter(|directory| !directory.is_empty())
            .filter_map(|directory| Path::new(directory).read_dir().ok())
            .flat_map(|entries| entries.flatten())
            .map(|entry| entry.path())
            .collect();
        // SAFETY: this is sound only if no program changes the files while they are mapped.
        let mut tables = unsafe { files::Tablebase::with_mmap_filesystem() };
        let mut unusable_files = 0;
        let mut add_files = |wanted: &str| {
            unusable_files += paths
                .iter()
                .filter(|path| {
                    path.extension()
                        .is_some_and(|extension| extension == wanted)
                })
                .filter_map(|path| tables.add_file(path).err())
                .filter(|error| error.kind() != ErrorKind::InvalidInput)
                .count();
            tables.max_pieces()
        };
        let max_pieces = add_files("rtbw");
        add_files("rtbz");
        Tablebase {
            tables: Some(tables),
            max_pieces,
            unusable_files,
        }
    }

    pub fn status(&self) -> String {
        let status = match (&self.tables, self.max_pieces) {
            (None, _) => "Syzygy disabled".to_string(),
            (Some(_), 0) => "No Syzygy tables found".to_string(),
            (Some(_), n) => format!("Syzygy loaded (up to {n} pieces)"),
        };
        match self.unusable_files {
            0 => status,
            n => format!("{status}, unusable files: {n}"),
        }
    }

    fn covering(&self, pos: &Position) -> Option<&files::Tablebase<Chess>> {
        if pos.occupied().count() > self.max_pieces || pos.has_castling_rights() {
            return None;
        }
        self.tables.as_ref()
    }

    pub fn probe(&self, pos: &Position) -> Option<Wdl> {
        if pos.rule50() != 0 {
            return None;
        }
        self.covering(pos)?
            .probe_wdl_after_zeroing(&chess(pos)?)
            .ok()
            .map(|wdl| match wdl {
                files::Wdl::Win => Wdl::Win,
                files::Wdl::Loss => Wdl::Loss,
                _ => Wdl::Draw,
            })
    }

    pub fn best_root_moves(
        &self,
        (root, line): &(Position, Line),
        moves: &[Move],
    ) -> Option<Vec<Move>> {
        let tables = self.covering(root)?;
        let has_repeated = root.has_repeated(line);
        let mut line = line.clone();
        let ranks: Vec<i32> = moves
            .iter()
            .map(|&m| {
                let Dtz(plies) = distance_after_move(tables, &root.play(m, &mut line))?;
                Some(rank(plies, root.rule50() as i32, has_repeated))
            })
            .collect::<Option<_>>()?;
        let best = *ranks.iter().max()?;
        let ranked = moves.iter().zip(ranks);
        Some(
            ranked
                .filter(|&(_, rank)| rank == best)
                .map(|(&m, _)| m)
                .collect(),
        )
    }
}

fn distance_after_move(tables: &files::Tablebase<Chess>, child: &Position) -> Option<Dtz> {
    let pos = chess(child)?;
    if child.rule50() == 0 {
        let wdl = -tables.probe_wdl_after_zeroing(&pos).ok()?;
        return Some(Dtz::before_zeroing(wdl));
    }
    Some(match -tables.probe_dtz(&pos).ok()?.ignore_rounding() {
        Dtz(1) if pos.is_checkmate() => Dtz(1),
        distance => distance.add_plies(1),
    })
}

fn rank(distance: i32, rule50: i32, has_repeated: bool) -> i32 {
    match distance {
        1.. if distance + rule50 <= 99 && !has_repeated => SAFE_WIN,
        1.. => SAFE_WIN - distance - rule50,
        0 => 0,
        _ if rule50 - 2 * distance < 100 => -SAFE_WIN,
        _ => -SAFE_WIN - distance + rule50,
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
