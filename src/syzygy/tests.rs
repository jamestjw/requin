use super::*;
use crate::movegen;
use crate::testing::{after, load};

const TABLES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/syzygy");
const DISTANCE_TABLES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/syzygy-dtz");

fn best_root_moves(fen: &str, moves: &str) -> Option<Vec<String>> {
    let root = after(fen, moves);
    let best = Tablebase::load(&format!("{TABLES}:{DISTANCE_TABLES}"))
        .best_root_moves(&root, &movegen::legal(&root.0))?;
    let mut names: Vec<String> = best.iter().map(Move::to_string).collect();
    names.sort();
    Some(names)
}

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

#[test]
fn unusable_files_do_not_hide_the_good_tables() {
    let directory = std::env::temp_dir().join(format!("requin-syzygy-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let path = directory.to_str().unwrap();
    for name in ["KQvK.rtbz", "KRvK.rtbz"] {
        std::fs::write(directory.join(name), [0; 80]).unwrap();
    }
    let without_wdl = Tablebase::load(path).status();
    for name in ["KBvK.rtbw", "KNvK.rtbw", "KQvK.rtbw", "KBvK.rtbz"] {
        std::fs::write(directory.join(name), []).unwrap();
    }
    std::fs::copy(format!("{TABLES}/KPvK.rtbw"), directory.join("KPvK.rtbw")).unwrap();
    let tablebase = Tablebase::load(path);
    std::fs::remove_dir_all(&directory).unwrap();

    assert_eq!(without_wdl, "No Syzygy tables found");
    assert_eq!(
        tablebase.status(),
        "Syzygy loaded (up to 3 pieces), unusable files: 4"
    );
}

#[test]
fn only_moves_that_keep_the_result_are_best() {
    let best = best_root_moves("8/8/8/8/8/1k6/7R/K7 w - - 0 1", "").unwrap();
    assert_eq!(best.len(), 14);
    assert!(!best.contains(&"h2c2".to_string()));
}

#[test]
fn wins_are_hurried_after_a_repetition_or_near_the_fifty_move_limit() {
    let best = |clock, moves| {
        best_root_moves(&format!("5k2/7R/5K2/8/8/8/8/8 w - - {clock} 1"), moves).unwrap()
    };
    assert_eq!(best(0, "").len(), 19);
    assert_eq!(best(98, ""), ["h7h8"]);
    assert_eq!(best(0, "h7g7 f8e8 g7h7 e8f8"), ["h7h8"]);
}

#[test]
fn a_win_is_safe_if_it_ends_before_the_hundredth_ply() {
    let best = |clock| best_root_moves(&format!("8/8/8/7R/8/1r3k2/K7/8 w - - {clock} 1"), "");
    assert_eq!(best(97).unwrap(), ["a2b3", "h5h3"]);
    assert_eq!(best(98).unwrap(), ["a2b3"]);
}

#[test]
fn a_lost_side_plays_for_the_fifty_move_limit_when_it_is_in_sight() {
    let best =
        |clock| best_root_moves(&format!("8/8/8/8/8/3k4/1R6/K7 b - - {clock} 1"), "").unwrap();
    assert_eq!(best(0), ["d3c3", "d3c4", "d3d4", "d3e3", "d3e4"]);
    assert_eq!(best(80), ["d3c3", "d3d4", "d3e4"]);
}

#[test]
fn mate_is_as_fast_as_a_winning_capture() {
    let best = best_root_moves("7k/rR6/6K1/8/8/8/8/8 w - - 98 1", "").unwrap();
    assert_eq!(best, ["b7a7", "b7b8"]);
}

#[test]
fn roots_without_every_table_are_not_ranked() {
    for fen in [
        "4k3/8/8/8/8/8/8/4K2R w K - 0 1",
        "4k3/8/4K3/4P3/8/8/8/8 w - - 0 1",
        "4k3/8/4K3/4P3/4P3/8/8/7R w - - 0 1",
    ] {
        assert_eq!(best_root_moves(fen, ""), None, "{fen}");
    }
}
