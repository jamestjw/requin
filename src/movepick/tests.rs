use super::*;
use crate::history::PieceTo;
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
    let picker = MovePicker::new(hash_move, killers, EarlierMoves::default());
    pick_with(pos, picker, &History::default())
}

fn pick_with(pos: &Position, mut picker: MovePicker, history: &History) -> Vec<Move> {
    std::iter::from_fn(|| picker.next(pos, history, |_, _| false))
        .map(|picked| picked.m)
        .collect()
}

fn pick_after(pos: &Position, earlier: EarlierMoves, history: &History) -> Vec<String> {
    let picker = MovePicker::new(None, Killers::default(), earlier);
    names(pick_with(pos, picker, history))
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

#[test]
fn quiet_moves_that_did_well_come_first_and_those_that_failed_come_last() {
    let (pos, _) = Position::start();
    let [good, bad] = ["a2a3", "e2e4"].map(|name| find_move(&pos, name).unwrap());
    let earlier = EarlierMoves::default();
    let mut history = History::default();
    history.learn_from_cutoff(&pos, earlier, good, &[bad], 4);
    let picked = pick_after(&pos, earlier, &history);
    assert_eq!(picked.first().unwrap(), "a2a3");
    assert_eq!(picked.last().unwrap(), "e2e4");
}

#[test]
fn a_good_reply_or_follow_up_is_preferred_only_after_the_same_earlier_move() {
    let (start, _) = Position::start();
    let (black, _) = load("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR b KQkq - 0 1");
    let move_to = |pos, name| Some(PieceTo::new(pos, find_move(pos, name).unwrap()));
    let after_opponent = |name| EarlierMoves {
        opponent: move_to(&black, name),
        own: None,
    };
    let after_own = |name| EarlierMoves {
        opponent: None,
        own: move_to(&start, name),
    };
    for [once, other] in [
        ["e7e5", "c7c5"].map(after_opponent),
        ["e2e4", "b1c3"].map(after_own),
    ] {
        let [knight, pawn] = ["g1f3", "c2c3"].map(|name| find_move(&start, name).unwrap());
        let mut history = History::default();
        history.learn_from_cutoff(&start, once, knight, &[], 4);
        history.learn_from_cutoff(&start, other, pawn, &[], 4);
        assert_eq!(pick_after(&start, once, &history)[0], "g1f3");
        assert_eq!(pick_after(&start, other, &history)[0], "c2c3");
    }
}

#[test]
fn captures_of_equal_victims_are_ordered_by_how_well_they_did() {
    let (pos, _) = load("4k3/8/8/2p1p3/1P3P2/8/8/4K3 w - - 0 1");
    let earlier = EarlierMoves::default();
    let captures = ["b4c5", "f4e5"].map(|name| find_move(&pos, name).unwrap());
    for [good, bad] in [captures, [captures[1], captures[0]]] {
        let mut history = History::default();
        history.learn_from_cutoff(&pos, earlier, good, &[bad], 8);
        let picked = pick_after(&pos, earlier, &history);
        assert_eq!(picked[..2], names([good, bad]));
    }
}

#[test]
fn a_cutoff_by_a_capture_does_not_count_against_quiet_moves() {
    let (pos, _) = load("4k3/8/8/2p1p3/1P3P2/8/8/4K3 w - - 0 1");
    let [good, bad, quiet] = ["b4c5", "f4e5", "e1e2"].map(|name| find_move(&pos, name).unwrap());
    let earlier = EarlierMoves::default();
    let mut history = History::default();
    history.learn_from_cutoff(&pos, earlier, good, &[bad, quiet], 8);
    assert_eq!(history.quiet(&pos, quiet, earlier), 0);
    assert!(history.capture(&pos, bad) < 0);
    history.learn_from_cutoff(&pos, earlier, quiet, &[good], 8);
    assert!(history.quiet(&pos, quiet, earlier) > 0);
    assert!(history.capture(&pos, good) < 0);
}

#[test]
fn losing_captures_are_ranked_again_after_the_quiet_moves() {
    let (pos, _) = load("6k1/4p1p1/3p1p2/8/8/3Q1Q2/8/6K1 w - - 0 1");
    let captures = ["d3d6", "f3f6"].map(|name| find_move(&pos, name).unwrap());
    let earlier = EarlierMoves::default();
    for [good, bad] in [captures, [captures[1], captures[0]]] {
        let mut history = History::default();
        let mut picker = MovePicker::new(None, Killers::default(), earlier);
        let first = picker.next(&pos, &history, |_, _| false).unwrap();
        assert_eq!(first.stage, Stage::Quiets);
        history.learn_from_cutoff(&pos, earlier, good, &[bad], 8);
        let picked = names(pick_with(&pos, picker, &history));
        assert_eq!(picked[picked.len() - 2..], names([good, bad]));
    }
}

#[test]
fn a_futile_quiet_move_is_dropped_but_killers_and_captures_are_not() {
    let (pos, _) = load("rnbqkbnr/ppp1pppp/8/3p4/4P3/8/PPPP1PPP/RNBQKBNR w KQkq - 0 2");
    let find = |name| find_move(&pos, name).unwrap();
    let earlier = EarlierMoves::default();
    let mut history = History::default();
    history.learn_from_cutoff(&pos, earlier, find("b1a3"), &[], 4);
    let killers = [find("d2d4")].into_iter().collect();
    let mut picker = MovePicker::new(None, killers, earlier);
    let is_futile = |_, history| history <= 0;
    let picked: Vec<Move> = std::iter::from_fn(|| picker.next(&pos, &history, is_futile))
        .map(|picked| picked.m)
        .collect();
    assert_eq!(names(picked), ["e4d5", "d2d4", "b1a3"]);
}

#[test]
fn a_killer_gets_the_latest_history_and_a_quiet_move_the_one_it_was_sorted_by() {
    let (pos, _) = Position::start();
    let [first_killer, killer, first_quiet, quiet] =
        ["d2d4", "e2e4", "g1f3", "b1c3"].map(|name| find_move(&pos, name).unwrap());
    let earlier = EarlierMoves::default();
    let mut history = History::default();
    history.learn_from_cutoff(&pos, earlier, first_quiet, &[], 8);
    history.learn_from_cutoff(&pos, earlier, quiet, &[], 4);
    let sorted_by = history.quiet(&pos, quiet, earlier);

    let mut picker = MovePicker::new(None, Killers::from([killer, first_killer]), earlier);
    let mut pick = |history: &History| {
        let picked = picker.next(&pos, history, |_, _| false).unwrap();
        (picked.m, picked.history)
    };
    assert_eq!(pick(&history).0, first_killer);
    history.learn_from_cutoff(&pos, earlier, killer, &[], 4);
    let latest = history.quiet(&pos, killer, earlier);
    assert_eq!(pick(&history), (killer, latest));
    assert_eq!(pick(&history).0, first_quiet);
    history.learn_from_cutoff(&pos, earlier, first_quiet, &[quiet], 8);
    assert_eq!(pick(&history), (quiet, sorted_by));
}
