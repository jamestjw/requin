use super::*;
use crate::testing::{after, load};
use crate::types::{Colour, MoveKind};
use crate::uci::find_move;

const KIWIPETE: &str = "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1";

fn search_with(
    tablebase: &Tablebase,
    threads: usize,
    root: &(Position, Line),
    limits: Limits,
) -> (Option<Move>, Vec<Info>) {
    let mut infos = Vec::new();
    let mut histories: Vec<History> = (0..threads).map(|_| History::default()).collect();
    let best = Engine {
        network: &Network::default(),
        table: &TranspositionTable::default(),
        corrections: &Corrections::default(),
        tablebase,
        signals: &Signals::default(),
    }
    .best_move(root, limits, &mut histories, &mut |info| {
        infos.push(info.clone())
    });
    (best, infos)
}

fn search(root: &(Position, Line), limits: Limits) -> (Option<Move>, Vec<Info>) {
    search_with(&Tablebase::default(), 1, root, limits)
}

fn search_fen(fen: &str, depth: i32) -> (String, Vec<Info>) {
    let (best, infos) = search(&load(fen), Limits::depth(depth));
    (best.unwrap().to_string(), infos)
}

fn names(moves: &[Move]) -> Vec<String> {
    moves.iter().map(Move::to_string).collect()
}

fn with_worker<T>(root: &(Position, Line), f: impl FnOnce(&mut Worker) -> T) -> T {
    let engine = Engine {
        network: &Network::default(),
        table: &TranspositionTable::new(1).unwrap(),
        corrections: &Corrections::default(),
        tablebase: &Tablebase::default(),
        signals: &Signals::default(),
    };
    let search = Search {
        engine: &engine,
        limits: Limits::depth(1),
        start: Instant::now(),
        helpers: Vec::new(),
        tablebase_below_root: None,
    };
    f(&mut Worker::new(
        &search,
        root.clone(),
        &mut History::default(),
        None,
    ))
}

fn static_eval(fen: &str) -> i32 {
    let root = load(fen);
    Accumulators::new(&Network::default(), &root.0).evaluate(0, &root.0)
}

fn quiesce(fen: &str, window: Window, ply: usize, quiet_checks: i32, evasions: i32) -> i32 {
    let plies = CheckPlies {
        quiet_checks,
        evasions,
    };
    let root = load(fen);
    with_worker(&root, |worker| {
        worker.iteration = 1;
        worker
            .quiescence(&root.0, window, ply, plies, None)
            .unwrap_or_else(|_| panic!("depth one never stops"))
    })
}

#[test]
fn quiescence_scores_finished_games_before_it_looks_at_limits() {
    let stalemate = "7k/5Q2/6K1/8/8/8/8/8 b - - 0 1";
    let mate = "7k/6Q1/6K1/8/8/8/8/8 b - - 0 1";
    let dead = "8/8/2b5/5k2/8/8/5K2/8 b - - 0 104";
    for ply in [1, 7, MAX_PLY] {
        assert_eq!(quiesce(dead, Window::EVERYTHING, ply, 2, 1), DRAW);
        for (alpha, beta) in [(-INFINITE, INFINITE), (-4000, -3000), (100, 200)] {
            assert_eq!(quiesce(stalemate, Window { alpha, beta }, ply, 2, 1), DRAW);
        }
        for check_depth in [0, 1] {
            let score = quiesce(mate, Window::EVERYTHING, ply, 0, check_depth);
            assert_eq!(score, -MATE + ply as i32);
        }
    }
}

#[test]
fn quiescence_finds_a_quiet_mate_only_when_checks_are_enabled() {
    let fen = "7k/5Q2/6K1/8/8/8/8/8 w - - 0 1";
    assert_eq!(quiesce(fen, Window::EVERYTHING, 1, 1, 1), MATE - 2);
    assert_eq!(quiesce(fen, Window::EVERYTHING, 1, 0, 1), static_eval(fen));
}

#[test]
fn a_second_ply_of_quiet_checks_sees_the_mate_after_a_capture() {
    let fen = "8/8/8/8/8/r5k1/1P3q2/7K w - - 0 1";
    assert!(quiesce(fen, Window::EVERYTHING, 1, 1, 1) > static_eval(fen));
    assert_eq!(quiesce(fen, Window::EVERYTHING, 1, 2, 1), static_eval(fen));
}

#[test]
fn quiescence_stops_evasions_at_the_ply_and_countercheck_limits() {
    let fen = "4k3/8/8/8/8/8/4r3/4K3 w - - 0 1";
    let eval = static_eval(fen);
    assert_eq!(quiesce(fen, Window::EVERYTHING, MAX_PLY, 0, 1), eval);
    assert_eq!(quiesce(fen, Window::EVERYTHING, MAX_PLY - 1, 0, 0), eval);
    assert!(quiesce(fen, Window::EVERYTHING, MAX_PLY - 1, 0, 1) > eval);
}

#[test]
fn finds_the_best_move() {
    for (fen, depth, expected) in [
        ("r3k3/5ppp/8/8/8/8/5PPP/R3K3 w - - 0 1", 1, "a1a8"),
        ("r3k3/5ppp/8/8/8/8/5PPP/R3K3 b - - 0 1", 1, "a8a1"),
        ("8/5pp1/8/1k6/b2R3b/8/6PP/4K3 w - - 0 1", 2, "d4h4"),
        ("8/5pp1/8/1k6/8/8/B1r2PPB/7K b - - 0 1", 3, "c2a2"),
        ("k3r3/4P3/8/8/8/8/3R4/5K2 w - - 0 1", 3, "d2d8"),
        (
            "r1bqkb1r/pppp1ppp/2n2n2/4p2Q/2B1P3/8/PPPP1PPP/RNB1K1NR w KQkq - 4 4",
            1,
            "h5f7",
        ),
        (
            "5rk1/NQp1q1pp/2B1p3/4P1p1/B1p2P2/N1P2R1K/B7/Q4nr1 b - - 0 1",
            1,
            "g5g4",
        ),
        (
            "r1bq3r/ppp1nQ2/2kp1N2/2b3n1/4P3/8/P2N1PPP/1RR3K1 w - - 0 1",
            3,
            "f7d5",
        ),
        (
            "8/2p2p2/1nR4p/4k2K/1N2p2N/3p1n2/3Q2b1/b4RB1 w - - 0 1",
            3,
            "d2e1",
        ),
        (
            "3r2k1/2P2p1p/4p1p1/8/3b1Q2/8/3p1RPP/3q1BK1 b - - 0 1",
            3,
            "d1f1",
        ),
        ("7k/4K1pp/7N/8/8/8/8/B7 w - - 0 1", 12, "a1f6"),
        ("8/2b2r1P/2P4k/1pK3n1/1N1R1N2/nqp5/8/8 b - - 0 1", 7, "f7f5"),
    ] {
        assert_eq!(search_fen(fen, depth).0, expected, "{fen}");
    }
}

#[test]
#[ignore = "the network misjudges endings with fewer than six pieces"]
fn takes_a_free_rook_in_a_simple_ending_without_tables() {
    for (fen, expected) in [
        ("r3k3/8/8/8/8/8/8/R3K3 w - - 0 1", "a1a8"),
        ("r3k3/8/8/8/8/8/8/R3K3 b - - 0 1", "a8a1"),
    ] {
        assert_eq!(search_fen(fen, 1).0, expected, "{fen}");
    }
}

#[test]
fn scores_draws_and_mates_exactly() {
    for (fen, depth, best, score) in [
        ("8/8/2b5/5k2/8/8/5q2/4K3 w - - 0 104", 3, "e1f2", DRAW),
        ("8/8/8/8/3k2p1/2p3P1/2P1K3/8 w - - 0 1", 8, "e2f2", DRAW),
        ("7k/5K2/5N2/4N3/8/8/8/8 w - - 0 1", 2, "e5g6", MATE - 1),
    ] {
        let (found, infos) = search_fen(fen, depth);
        assert_eq!(found, best, "{fen}");
        assert_eq!(infos.last().unwrap().score, score, "{fen}");
    }
}

#[test]
fn finished_games_have_no_best_move() {
    for fen in [
        "7k/6Q1/6K1/8/8/8/8/8 b - - 0 1",
        "7k/5Q2/6K1/8/8/8/8/8 b - - 0 1",
    ] {
        let (best, infos) = search(&load(fen), Limits::depth(1));
        assert!(best.is_none() && infos.is_empty());
    }
}

#[test]
fn reports_accumulate_across_depths() {
    let infos = search_fen("8/2p2p2/1nR4p/4k2K/1N2p2N/3p1n2/3Q2b1/b4RB1 w - - 0 1", 5).1;
    for (depth, info) in (1..).zip(&infos) {
        assert_eq!(info.depth, depth);
        let fail_highs = &info.diagnostics.fail_highs;
        let sum = |counts: &[u64]| counts.iter().sum::<u64>();
        assert_eq!(sum(&fail_highs.by_stage), sum(&fail_highs.by_index));
        assert_eq!(sum(&fail_highs.by_stage), sum(&fail_highs.by_depth));
    }
    for pair in infos.windows(2) {
        let retried = |info: &Info| info.diagnostics.aspiration_nodes;
        assert!(pair[1].deepest_ply >= pair[0].deepest_ply);
        assert!(pair[1].elapsed >= pair[0].elapsed);
        assert!(
            pair[1].counts.nodes() - pair[0].counts.nodes() > retried(&pair[1]) - retried(&pair[0])
        );
    }
    let last = infos.last().unwrap();
    assert_eq!(last.depth, 3, "the search stops at a proven mate");
    assert!(last.diagnostics.aspiration_retries > 0);
}

#[test]
fn every_reported_line_is_legal_and_starts_with_the_best_move() {
    for fen in [crate::position::START_FEN, KIWIPETE] {
        let (best, infos) = search_fen(fen, 6);
        for info in &infos {
            after(fen, &names(&info.pv).join(" "));
        }
        assert_eq!(infos.last().unwrap().pv[0].to_string(), best);
    }
}

#[test]
fn the_reported_line_stops_when_the_game_is_drawn() {
    let entry = |m| Entry {
        depth: 1,
        bound: Bound::Exact,
        best_move: Some(m),
        score: DRAW,
        eval: None,
    };
    let fen = "8/8/5K2/3r4/8/8/8/k7 b - - 99 1";
    let root = load(fen);
    for name in ["d5d6", "d5d4"] {
        let first = find_move(&root.0, name).unwrap();
        let next = after(fen, name).0;
        let reply = find_move(&next, "f6g7").unwrap();
        with_worker(&root, |worker| {
            worker.iteration = 2;
            worker.table.store(next.key(), entry(reply));
            assert_eq!(worker.principal_variation(first), [first]);
        });
    }
}

#[test]
fn the_reported_line_skips_a_cached_move_that_is_not_legal() {
    let root = Position::start();
    let first = find_move(&root.0, "e2e4").unwrap();
    let next = after(crate::position::START_FEN, "e2e4").0;
    with_worker(&root, |worker| {
        worker.iteration = 2;
        let entry = Entry {
            depth: 1,
            bound: Bound::Exact,
            best_move: Some(first),
            score: DRAW,
            eval: None,
        };
        worker.table.store(next.key(), entry);
        assert_eq!(worker.principal_variation(first), [first]);
    });
}

#[test]
fn mate_on_the_hundredth_quiet_ply_still_counts() {
    let (best, infos) = search_fen("7k/5Q2/6K1/8/8/8/8/8 w - - 99 1", 2);
    let last = infos.last().unwrap();
    assert_eq!(last.score, MATE - 1);
    assert_eq!(names(&last.pv), [best]);
}

#[test]
fn a_perpetual_ends_the_reported_line_at_the_third_repetition() {
    let root = after(
        crate::position::START_FEN,
        "e2e4 e7e5 b1c3 f8c5 c3a4 c5f2 e1f2 d8h4 f2e3 h4f4 e3d3 d7d5 d3c3 f4e4 \
         c3b3 b8a6 a2a3 e4a4 b3a4 a6c5 a4b4 a7a5 b4c5 g8e7 f1b5 e8d8 b5c6 b7b6 \
         c5b5 e7c6 b5c6 c8b7 c6b5 b7a6 b5c6 a6b7",
    );
    let (best, infos) = search(&root, Limits::depth(8));
    let last = infos.last().unwrap();
    assert_eq!((last.depth, last.score), (8, DRAW));
    assert_eq!(best.unwrap().to_string(), "c6b5");
    assert_eq!(names(&last.pv), ["c6b5", "b7a6", "b5c6", "a6b7"]);
}

#[test]
fn a_winning_side_avoids_repetitions() {
    for (moves, depth, drawing) in [
        (
            "e2e4 b8c6 d2d4 h7h5 g1f3 g8f6 d4d5 c6b4 e4e5 f6d5 a2a3 b4c2 d1c2 e7e6 f1d3 d8e7 \
             e1g1 e7c5 b1c3 h5h4 c1d2 h4h3 b2b4 c5c6 b4b5 c6c5 g2g3 a7a6 b5a6 a8a6 d3a6 b7a6 \
             f1b1 f8e7 c2b2 e8g8 c3e4 c5c4 e4g5 f7f6 g5h3 c4e4 b2b3 f6e5 h3g5 e7g5 f3g5 e4e2 \
             d2e3 f8f5 b1e1 e2g4 a1c1 f5g5 b3b8 g5h5 b8c8 g8h7 c8d7 g4h3 e3c5 h3h2 g1f1 h2h3 \
             f1e2 h3f5 d7a4 h5h2 a4a6 e5e4 e1f1 f5f3 e2e1 e6e5 a6e2 f3f5 c1c4 e4e3 c5e3 h7g8 \
             c4c5 c7c6 c5c6 g8h8 c6c5 d5e3 e2e3 f5b1 e1e2 b1a2 e2f3 a2f7 f3e4 f7g6 e4e5 h2h5 \
             e5f4 g6f7 f4g4 f7g6 g4f4 g6f7 f4g4 f7g6",
            8,
            "g4f4",
        ),
        (
            "e2e4 c7c5 b1c3 e7e6 g1f3 b8c6 d2d4 c5d4 f3d4 a7a6 d4c6 b7c6 f1e2 d7d5 c1e3 g8f6 \
             e4e5 f6d7 f2f4 a6a5 e1g1 c8a6 e2a6 a8a6 d1g4 h7h5 g4g3 h5h4 g3g4 a6a8 a2a3 d8b8 \
             b2b3 g7g6 f1e1 f8c5 e3c5 d7c5 a1c1 b8b6 g1h1 h4h3 g2h3 c5d7 g4g3 b6c5 a3a4 c5b4 \
             h1g2 e8f8 c1d1 f8g7 c3a2 b4c5 a2c3 h8h5 g3e3 a8h8 e3c5 d7c5 e1e3 c5a6 c3e2 c6c5 \
             e3f3 a6b4 c2c3 b4c6 c3c4 d5d4 e2c1 h8b8 c1e2 b8b7 e2g3 h5h8 g3e4 h8d8 e4c5 b7c7 \
             c5a6 c7a7 a6c5 a7c7",
            5,
            "c5a6",
        ),
    ] {
        let start = crate::position::START_FEN;
        assert!(!after(start, moves).0.is_draw(0));
        let best = search(&after(start, moves), Limits::depth(depth)).0;
        assert_ne!(best.unwrap().to_string(), drawing);
    }
}

fn plays_bishop_and_knight_mate(fen: &str, defender: Colour) {
    let tables = [(); 2].map(|_| TranspositionTable::new(4).unwrap());
    let (mut pos, mut line) = load(fen);
    for ply in 0..100 {
        assert!(!pos.is_draw(0), "draw after {ply} plies from {fen}");
        let engine = Engine {
            network: &Network::default(),
            table: &tables[pos.side_to_move().index()],
            corrections: &Corrections::default(),
            tablebase: &Tablebase::default(),
            signals: &Signals::default(),
        };
        let root = (pos.clone(), line.clone());
        let histories = &mut [History::default()];
        let Some(m) = engine.best_move(&root, Limits::depth(8), histories, &mut |_| {}) else {
            assert!(pos.in_check(), "stalemate after {ply} plies from {fen}");
            assert_eq!(pos.side_to_move(), defender);
            return;
        };
        pos = pos.play(m, &mut line);
    }
    panic!("no mate within fifty moves from {fen}");
}

#[test]
fn bishop_and_knight_mate_within_fifty_moves() {
    plays_bishop_and_knight_mate("8/8/2KB4/7k/8/8/6N1/8 b - - 0 3", Colour::Black);
    plays_bishop_and_knight_mate("5K2/8/3n4/7k/2b5/8/8/8 b - - 0 1", Colour::White);
}

#[test]
fn a_budget_stops_the_search_but_does_not_change_it() {
    let budget = |soft, hard| {
        Some(Budget {
            soft: Duration::from_millis(soft),
            hard: Duration::from_millis(hard),
        })
    };
    let start = Instant::now();
    let limits = Limits {
        depth: 64,
        budget: budget(50, 100),
    };
    let (best, infos) = search(&load(KIWIPETE), limits);
    assert!(start.elapsed() < Duration::from_secs(1));
    assert!(best.is_some() && infos.last().unwrap().depth < 64);

    let limits = Limits {
        depth: 5,
        budget: budget(600_000, 600_000),
    };
    let nodes = |(best, infos): (Option<Move>, Vec<Info>)| {
        let last = infos.last().unwrap();
        (best, last.depth, last.counts.nodes())
    };
    assert_eq!(
        nodes(search(&load(KIWIPETE), limits)),
        nodes(search(&load(KIWIPETE), Limits::depth(5)))
    );
}

#[test]
fn a_pondering_search_outlives_its_limits_and_stops_inside_the_depth_after_ponderhit() {
    for (soft, hard) in [(1, 600_000), (100, 100)] {
        let signals = &Signals {
            pondering: AtomicBool::new(true),
            ..Signals::default()
        };
        let limits = Limits {
            depth: MAX_PLY as i32,
            budget: Some(Budget::from_millis(soft, hard)),
        };
        let (start_next_depth, next_depth_started) = std::sync::mpsc::channel();
        let mut depths = Vec::new();
        let mut depth_at_ponderhit = None;
        std::thread::scope(|scope| {
            scope.spawn(move || {
                if next_depth_started.recv().is_ok() {
                    std::thread::sleep(Duration::from_millis(10));
                    signals.pondering.store(false, Relaxed);
                }
            });
            let engine = Engine {
                network: &Network::default(),
                table: &TranspositionTable::default(),
                corrections: &Corrections::default(),
                tablebase: &Tablebase::default(),
                signals,
            };
            let histories = &mut [History::default()];
            engine.best_move(&Position::start(), limits, histories, &mut |info| {
                depths.push(info.depth);
                if depth_at_ponderhit.is_none() && info.elapsed >= Duration::from_millis(200) {
                    depth_at_ponderhit = Some(info.depth);
                    start_next_depth.send(()).unwrap();
                }
            });
            drop(start_next_depth);
        });
        assert!(depth_at_ponderhit.is_some(), "{soft} {hard} {depths:?}");
        assert_eq!(depths.last().copied(), depth_at_ponderhit, "{soft} {hard}");
    }
}

#[test]
fn a_cancelled_search_returns_the_move_of_the_last_completed_depth() {
    for (threads, stop_after) in [(1, 0), (2, 0), (3, 3)] {
        let signals = Signals {
            cancel: AtomicBool::new(stop_after == 0),
            ..Signals::default()
        };
        let mut infos = Vec::new();
        let mut histories: Vec<History> = (0..threads).map(|_| History::default()).collect();
        let engine = Engine {
            network: &Network::default(),
            table: &TranspositionTable::default(),
            corrections: &Corrections::default(),
            tablebase: &Tablebase::default(),
            signals: &signals,
        };
        let limits = Limits::depth(30);
        let best = engine.best_move(&Position::start(), limits, &mut histories, &mut |info| {
            infos.push(info.clone());
            if info.depth == stop_after {
                signals.cancel.store(true, Relaxed);
            }
        });
        let depths: Vec<i32> = infos.iter().map(|info| info.depth).collect();
        let expected: Vec<i32> = (1..=stop_after.max(1)).collect();
        assert_eq!(depths, expected);
        assert_eq!(best, infos.last().unwrap().pv.first().copied());
    }
}

#[test]
fn a_castling_cutoff_earns_history_but_no_killer() {
    let root = load("r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 0 1");
    let pos = &root.0;
    let castle = find_move(pos, "e1g1").unwrap();
    assert_eq!(castle.kind(), MoveKind::Castling);
    with_worker(&root, |worker| {
        worker.iteration = 1;
        let entry = Entry {
            depth: 1,
            bound: Bound::Upper,
            best_move: Some(castle),
            score: DRAW,
            eval: None,
        };
        worker.table.store(pos.key(), entry);
        let window = Window::above(-30000);
        let score = worker.search(pos, 1, window, 1, Node::Principal);
        assert!(score.is_ok_and(|score| score == window.beta));
        assert!(worker.killers[1].is_empty());
        assert!(worker.history.quiet(pos, castle, EarlierMoves::default()) > 0);
    });
}

#[test]
fn a_node_knows_the_last_move_of_each_side() {
    let root = Position::start();
    let mut pos = root.0.clone();
    with_worker(&root, |worker| {
        let mut played = Vec::new();
        for (ply, name) in ["e2e4", "e7e5", "g1f3"].into_iter().enumerate() {
            let m = find_move(&pos, name).unwrap();
            played.push(PieceTo::new(&pos, m));
            worker.iteration = 1;
            if ply == 0 {
                let _ = worker.search_root_move(m, 1, Window::EVERYTHING, Node::Principal);
            } else {
                let _ = worker.search_move(&pos, m, 1, Window::EVERYTHING, ply, Node::Principal);
            }
            let earlier = worker.earlier_moves(ply + 1);
            assert_eq!(earlier.opponent, played.last().copied());
            assert_eq!(earlier.own, ply.checked_sub(1).map(|i| played[i]));
            pos = pos.play(m, &mut worker.line);
        }
    });
}

#[test]
fn history_moves_a_reduction_by_up_to_three_plies() {
    let root = Position::start();
    let (pos, earlier) = (&root.0, EarlierMoves::default());
    let [good, bad, new] = ["g1f3", "a2a3", "h2h3"].map(|name| find_move(pos, name).unwrap());
    with_worker(&root, |worker| {
        for _ in 0..20 {
            worker
                .history
                .learn_from_cutoff(pos, earlier, good, &[bad], 20);
        }
        let reduction = |m, depth| {
            let history = worker.history.quiet(pos, m, earlier);
            late_move_reduction(pos, m, history, depth, 20, false)
        };
        let usual = reduction(new, 20);
        assert!(usual > LATE_MOVE_HISTORY_MAX_PLIES);
        let history_plies = |m| worker.history.quiet(pos, m, earlier) / LATE_MOVE_HISTORY_PER_PLY;
        assert_eq!((history_plies(good), history_plies(bad)), (2, -2));
        assert_eq!(reduction(good, 20), usual - 2);
        assert_eq!(reduction(bad, 20), usual + 2);
        assert_eq!(reduction(bad, 3), 2, "at least one ply is left");
    });
}

#[test]
fn a_reply_to_a_null_move_answers_no_earlier_move() {
    let root = load("4k3/8/8/8/8/8/8/Q3K3 w - - 0 1");
    let m = PieceTo::new(&root.0, find_move(&root.0, "a1a7").unwrap());
    with_worker(&root, |worker| {
        worker.iteration = 1;
        worker.moves_played[..2].fill(Some(m));
        let depth = REVERSE_FUTILITY_MAX_DEPTH + 1;
        let score = worker.search(&root.0, depth, Window::above(0), 1, Node::NullWindow);
        assert!(score.is_ok_and(|score| score >= 1));
        let earlier = worker.earlier_moves(2);
        assert_eq!((earlier.opponent, earlier.own), (None, Some(m)));
    });
}

#[test]
fn a_quiet_move_with_a_good_history_is_harder_to_prune() {
    let margin = |depth, history| Some(futility_margin(depth, 1)? + futility_bonus(history));
    assert_eq!(margin(1, 0), Some(29));
    assert_eq!(margin(1, 10_000), Some(239));
    assert_eq!(margin(1, -10_000), Some(-181));
    assert_eq!(margin(6, 0), Some(494));
    assert_eq!(margin(7, 0), None);
}

fn teach(worker: &Worker, pos: &Position, eval: i32, correction: i32) {
    let score = eval + 4 * correction;
    worker.corrections.learn(pos, 15, eval, score, Bound::Exact);
    assert_eq!(worker.corrections.correct(pos, eval), eval + correction);
}

#[test]
fn corrections_decide_what_to_prune_but_stay_out_of_the_table() {
    let root = Position::start();
    let pos = &root.0;
    let eval = static_eval(crate::position::START_FEN);
    let beta = eval + 16 - REVERSE_FUTILITY_MARGIN;
    let search = |correction: i32| {
        with_worker(&root, |worker| {
            worker.iteration = 1;
            teach(worker, pos, eval, correction);
            let window = Window::above(beta - 1);
            let Ok(score) = worker.search(pos, 1, window, 1, Node::NullWindow) else {
                panic!("depth one never stops");
            };
            let is_pruned = worker.counts.nodes() == 1;
            let _ = worker.search(pos, 1, Window::EVERYTHING, 1, Node::Principal);
            let stored = worker.table.probe(pos.key()).and_then(|entry| entry.eval);
            assert_eq!(stored, Some(eval));
            is_pruned && score == beta
        })
    };
    assert!(search(16));
    assert!(!search(15));
}

#[test]
fn quiescence_stands_pat_on_the_corrected_score() {
    let fen = "4k3/pppp4/8/8/8/8/PPPP4/4K3 w - - 0 1";
    let (root, eval) = (load(fen), static_eval(fen));
    for correction in [-100, 0, 100] {
        with_worker(&root, |worker| {
            teach(worker, &root.0, eval, correction);
            let window = Window::EVERYTHING;
            let score = worker.quiescence(&root.0, window, 1, QUIESCENCE_CHECKS, None);
            assert!(score.is_ok_and(|score| score == eval + correction));
        });
    }
}

#[test]
fn only_quiet_results_teach_a_correction() {
    for (fen, best, learns) in [
        ("4k3/8/8/3q4/4P3/8/PPPP4/4K3 w - - 0 1", "e4d5", false),
        ("8/P6k/8/8/8/8/PPPP4/K7 w - - 0 1", "a7a8q", false),
        ("4k3/8/8/8/4P3/8/PPPP4/4K3 w - - 0 1", "e4e5", true),
    ] {
        let root = load(fen);
        let pos = &root.0;
        with_worker(&root, |worker| {
            worker.iteration = 1;
            let entry = Entry {
                depth: 0,
                bound: Bound::Upper,
                best_move: find_move(pos, best),
                score: DRAW,
                eval: Some(-1000),
            };
            worker.table.store(pos.key(), entry);
            let score = worker.search(pos, 1, Window::above(0), 1, Node::Principal);
            assert!(score.is_ok_and(|score| score == 1));
            let stored = worker.table.probe(pos.key()).unwrap();
            assert_eq!(stored.best_move, entry.best_move, "{fen}");
            assert_eq!(worker.corrections.correct(pos, 0) > 0, learns, "{fen}");
        });
    }
}

#[test]
fn distance_tables_choose_the_root_moves_and_replace_later_probes() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/syzygy-dtz");
    let tablebase = Tablebase::load(path);
    for threads in [1, 2] {
        let hurried_win = load("8/8/3k4/8/8/8/1R6/K7 w - - 85 1");
        let (best, _) = search_with(&tablebase, threads, &hurried_win, Limits::depth(5));
        assert_eq!(best.unwrap().to_string(), "b2e2");

        let draw = load("8/8/8/3k4/3r4/8/8/K6R w - - 0 1");
        let (_, infos) = search_with(&tablebase, threads, &draw, Limits::depth(5));
        let hits: Vec<u64> = infos
            .iter()
            .map(|info| info.counts.tablebase_hits)
            .collect();
        assert_eq!(hits, [16; 5]);
    }
}
