use crate::position::Position;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Wdl {
    Loss,
    Draw,
    Win,
}

#[derive(Default)]
pub struct Tablebase;

impl Tablebase {
    pub fn load(_path: &str) -> Tablebase {
        Tablebase
    }

    pub fn status(&self) -> String {
        "Syzygy disabled".to_string()
    }

    pub fn probe(&self, _pos: &Position) -> Option<Wdl> {
        None
    }
}
