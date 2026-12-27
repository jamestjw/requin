use super::*;
use crate::testing::load;

const TABLES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/syzygy");

#[test]
fn probes_only_positions_that_the_tables_cover() {
    let tablebase = Tablebase::load(&format!("/no such directory:{TABLES}"));
    assert_eq!(tablebase.status(), "Syzygy loaded (up to 3 pieces)");
    for (fen, expected) in [
        ("4k3/8/4K3/4P3/8/8/8/8 w - - 0 1", Some(Wdl::Win)),
        ("4k3/8/4K3/4P3/8/8/8/8 b - - 0 1", Some(Wdl::Loss)),
        ("8/8/8/4k3/4p3/8/4K3/8 w - - 0 1", Some(Wdl::Draw)),
        ("4k3/8/4K3/4P3/8/8/8/8 w - - 1 1", None),
        ("4k3/8/8/8/8/8/8/4K2R w K - 0 1", None),
        ("4k3/8/8/8/8/8/8/4K2R w - - 0 1", None),
        ("4k3/4p3/4K3/4P3/8/8/8/8 w - - 0 1", None),
    ] {
        assert_eq!(tablebase.probe(&load(fen).0), expected, "{fen}");
    }
}

#[test]
fn missing_tables_are_reported() {
    assert_eq!(Tablebase::default().status(), "Syzygy disabled");
    let empty = Tablebase::load("/no such directory:");
    assert_eq!(empty.status(), "No Syzygy tables found");
    let pos = load("4k3/8/4K3/4P3/8/8/8/8 w - - 0 1").0;
    assert_eq!(empty.probe(&pos), None);
}
