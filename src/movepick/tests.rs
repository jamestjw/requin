use super::*;
use crate::testing::load;
use crate::uci::find_move;

fn names(moves: impl IntoIterator<Item = Move>) -> Vec<String> {
    moves.into_iter().map(|m| m.to_string()).collect()
}

fn sorted(moves: impl IntoIterator<Item = Move>) -> Vec<String> {
    let mut names = names(moves);
    names.sort();
    names
}

fn pick_all(pos: &Position, hash_move: Option<Move>, killers: Killers) -> Vec<Move> {
    let history = History::default();
    let mut picker = MovePicker::new(hash_move, killers);
    std::iter::from_fn(|| picker.next(pos, &history))
        .map(|(_, m)| m)
        .collect()
}

#[test]
fn quiescence_checks_are_direct_and_safe() {
    let checks = |fen| {
        let pos = load(fen).0;
        let mut checks = Ranked::default();
        checks.fill_by_capture(&pos, Wanted::DirectChecks);
        names(checks.filter(|&m| pos.see_at_least(m, 0)))
    };
    let queen = checks("7k/5Q2/8/8/8/8/8/K7 w - - 0 1");
    assert!(queen.contains(&"f7f8".to_string()));
    assert!(!queen.contains(&"f7g7".to_string()));
    assert!(checks("4k3/8/8/8/8/8/4N3/K3R3 w - - 0 1").is_empty());
}

#[test]
fn a_hash_move_that_is_also_a_killer_comes_first_and_only_once() {
    let (pos, _) = Position::start();
    let find = |name| find_move(&pos, name).unwrap();
    let killers = Killers::from([find("e2e4"), find("d2d4")]);
    let picked = pick_all(&pos, Some(find("e2e4")), killers);
    assert_eq!(names(picked[..2].to_vec()), ["e2e4", "d2d4"]);
    assert_eq!(sorted(picked), sorted(movegen::legal(&pos)));
}

#[test]
fn every_legal_move_is_picked_once() {
    for fen in [
        "8/P6k/8/8/8/8/6p1/K7 w - - 0 1",
        "1n5k/P7/8/8/8/8/6p1/K7 w - - 0 1",
        "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
        "rnbqkbnr/ppp1p1pp/8/3pPp2/8/8/PPPP1PPP/RNBQKBNR w KQkq f6 0 3",
        "4k3/8/8/8/7b/8/3P4/4K2R w K - 0 1",
    ] {
        let (pos, _) = load(fen);
        let legal = movegen::legal(&pos);
        let killers = legal.iter().rev().take(2).copied().collect();
        let picked = pick_all(&pos, legal.first().copied(), killers);
        assert_eq!(sorted(picked), sorted(legal), "{fen}");
    }
}

#[test]
fn captures_are_tried_by_victim_then_attacker() {
    let winning = |fen| {
        let pos = load(fen).0;
        let mut captures = Ranked::default();
        captures.fill_by_capture(&pos, Wanted::CapturesAndQueening);
        names(captures.filter(|&m| wins_a_pawn(&pos, m)))
    };
    assert_eq!(
        winning("6k1/8/5q2/2p5/4N3/8/8/6K1 w - - 0 1"),
        ["e4f6", "e4c5"]
    );
    assert_eq!(winning("6k1/8/8/3q4/Q3P3/8/8/6K1 w - - 0 1"), ["e4d5"]);
    assert_eq!(winning("k7/4P3/3p4/8/2Q5/8/8/7K w - - 0 1"), ["e7e8q"]);
}

#[test]
fn equal_captures_come_before_killers_and_quiet_moves() {
    let (pos, _) = load("3rk3/8/8/8/8/8/8/3R2K1 w - - 0 1");
    let killers = find_move(&pos, "d1e1").into_iter().collect();
    let picked = names(pick_all(&pos, None, killers));
    assert_eq!(picked[..2], ["d1d8", "d1e1"]);
}

#[test]
fn losing_captures_wait_until_after_the_quiet_moves() {
    let (pos, _) = load("3r2k1/8/8/3p4/8/8/8/3Q2K1 w - - 0 1");
    let picked = names(pick_all(&pos, None, Killers::default()));
    assert_eq!(picked.last().map(String::as_str), Some("d1d5"));
}
