use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::*;

struct Session {
    uci: Uci,
    replies: Arc<Mutex<Vec<String>>>,
}

impl Session {
    fn new() -> Session {
        let replies = Arc::new(Mutex::new(Vec::new()));
        let sent = replies.clone();
        let startup = Startup {
            network: Network::default(),
            network_path: None,
            tablebase_path: None,
        };
        Session {
            uci: Uci::new(startup, move |line| sent.lock().unwrap().push(line)),
            replies,
        }
    }

    fn replies(&mut self) -> Vec<String> {
        std::mem::take(&mut self.replies.lock().unwrap())
    }

    fn send(&mut self, commands: &[&str]) -> Vec<String> {
        for command in commands {
            assert!(self.uci.handle(command), "{command}");
        }
        self.replies()
    }

    fn run(&mut self, commands: &[&str]) -> Vec<String> {
        for command in commands {
            assert!(self.uci.handle(command), "{command}");
        }
        self.uci.finish();
        self.replies()
    }

    fn send_and_wait_for_move(&mut self, commands: &[&str]) -> Vec<String> {
        let start = Instant::now();
        let mut replies = self.send(commands);
        while moves(&replies) == 0 {
            assert!(start.elapsed() < Duration::from_secs(10), "{replies:?}");
            std::thread::sleep(Duration::from_millis(1));
            replies.extend(self.replies());
        }
        replies
    }

    fn search(&mut self, commands: &[&str]) -> Vec<String> {
        let without_speed = |line: &String| {
            let words: Vec<&str> = line.split(' ').collect();
            match words.iter().position(|&word| word == "nps") {
                Some(i) => [&words[..i], &words[i + 2..]].concat().join(" "),
                None => line.clone(),
            }
        };
        self.run(commands).iter().map(without_speed).collect()
    }
}

fn nodes(replies: &[String]) -> u64 {
    let words: Vec<&str> = replies[replies.len() - 2].split(' ').collect();
    let i = words.iter().position(|&word| word == "nodes").unwrap();
    words[i + 1].parse().unwrap()
}

fn moves(replies: &[String]) -> usize {
    let is_move = |line: &&String| line.starts_with("bestmove");
    replies.iter().filter(is_move).count()
}

const OPENING_SEARCH: [&str; 2] = ["position startpos moves e2e4", "go depth 4"];
const MATE_IN_ONE: &str = "position fen 7k/8/5KQ1/8/8/8/8/8 w - - 0 1";
const FORCED: &str = "position fen k7/8/8/8/8/5n2/6b1/7K w - - 0 1";

#[test]
fn scores_are_centipawns_or_moves_to_mate() {
    assert_eq!(format_score(208), "cp 100");
    assert_eq!(format_score(-208), "cp -100");
    assert_eq!(format_score(MATE - 1), "mate 1");
    assert_eq!(format_score(2 - MATE), "mate -1");
}

#[test]
fn go_reads_clocks_and_skips_what_it_does_not_know() {
    let go = |line: &str| parse_go(&line.split(' ').collect::<Vec<_>>());
    let (clock, depth) = go("wtime 60000 btime 55000 winc 2000 binc 1000 movestogo 20");
    assert_eq!(clock.time, [Some(60000), Some(55000)]);
    assert_eq!(clock.increment, [2000, 1000]);
    assert_eq!((clock.moves_to_go, clock.move_time), (Some(20), None));
    assert_eq!(depth, None);

    let (clock, depth) = go("ponder depth 4 wtime abc winc x movetime 250");
    assert_eq!(clock.time, [None, None]);
    assert_eq!(clock.increment, [0, 0]);
    assert_eq!((clock.move_time, depth), (Some(250), Some(4)));

    for (line, depth) in [
        ("depth 128", Some(128)),
        ("depth 0", None),
        ("depth 129", None),
        ("depth five", None),
        ("depth", None),
    ] {
        assert_eq!(go(line).1, depth, "{line}");
    }
}

#[test]
fn an_invalid_position_keeps_the_previous_game() {
    let mut session = Session::new();
    let replies = session.run(&[
        "position fen 7k/6Q1/6K1/8/8/8/8/8 b - - 0 1",
        "position startpos moves e2e4 e7e4",
        "go depth 1",
    ]);
    assert_eq!(replies, ["info string Illegal move e7e4", "bestmove 0000"]);
    session.run(&["ucinewgame"]);
    assert_eq!(session.uci.game.0.key(), Position::start().0.key());
}

#[test]
fn castling_is_written_as_a_king_move() {
    let parse = |line: &str| parse_position(&line.split(' ').collect::<Vec<_>>());
    let castled = parse("fen r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 0 1 moves e1g1 e8c8")
        .unwrap()
        .0;
    assert_eq!(castled.king(Colour::White).to_string(), "g1");
    assert_eq!(castled.king(Colour::Black).to_string(), "c8");
    for line in ["startpos moves e2e5", "startpos moves e1g1", "nonsense"] {
        assert!(parse(line).is_err(), "{line}");
    }
}

#[test]
fn the_hash_table_lasts_until_a_new_game() {
    let mut session = Session::new();
    let first = nodes(&session.run(&OPENING_SEARCH));
    assert!(nodes(&session.run(&OPENING_SEARCH)) < first);
    session.run(&["ucinewgame"]);
    assert_eq!(nodes(&session.run(&OPENING_SEARCH)), first);
}

#[test]
fn hash_replaces_the_table_only_for_a_new_valid_size() {
    let mut session = Session::new();
    session.run(&["setoption name hash value 1"]);
    let table = session.uci.table.clone();
    session.run(&[
        "setoption name Hash value bad",
        "setoption name Hash value 1",
        "ucinewgame",
    ]);
    assert!(Arc::ptr_eq(&table, &session.uci.table));
    session.run(&["setoption name Hash value 2"]);
    assert!(!Arc::ptr_eq(&table, &session.uci.table));
}

#[test]
fn returning_to_one_thread_reproduces_the_first_search() {
    let mut session = Session::new();
    let expected = session.search(&["go depth 5"]);
    assert_eq!(expected.len(), 6);
    session.run(&["setoption name Threads value 2", "go depth 5"]);
    session.run(&["setoption name Threads value 0", "ucinewgame"]);
    assert_eq!(session.uci.histories.len(), 1);
    assert_eq!(session.search(&["go depth 5"]), expected);
}

#[test]
fn stop_ends_the_search_with_exactly_one_move() {
    let mut session = Session::new();
    session.send(&["setoption name Threads value 2", "go movetime 60000"]);
    assert!(
        session
            .send(&["", "isready"])
            .contains(&"readyok".to_string())
    );
    let replies = session.send(&["stop", "stop"]);
    assert_eq!(moves(&replies), 1);
    let replies = session.run(&[FORCED, "go depth 2"]);
    assert_eq!(replies.last().unwrap(), "bestmove h1g2");
    assert!(!session.uci.handle("quit"));
}

#[test]
fn an_endless_search_goes_deep_and_moves_only_when_told_to() {
    let mut session = Session::new();
    for go in [
        "go infinite",
        "go",
        "go nodes 1000",
        "go depth 0",
        "go wtime abc",
    ] {
        session.send(&["ucinewgame", go]);
        let start = Instant::now();
        let mut replies = Vec::new();
        while !replies
            .iter()
            .any(|line: &String| line.starts_with("info depth 7 "))
        {
            assert!(start.elapsed() < Duration::from_secs(60), "{replies:?}");
            std::thread::sleep(Duration::from_millis(1));
            replies.extend(session.replies());
        }
        assert_eq!(moves(&replies), 0);
        assert_eq!(moves(&session.send(&["stop"])), 1, "{go}");
    }
}

#[test]
fn an_endless_search_with_nothing_left_to_search_waits_for_stop() {
    let mut session = Session::new();
    for (fen, best) in [
        ("7k/6Q1/6K1/8/8/8/8/8 b - - 0 1", "bestmove 0000"),
        ("7k/8/5KQ1/8/8/8/8/8 w - - 0 1", "bestmove g6g7"),
    ] {
        session.send(&[&format!("position fen {fen}"), "go infinite"]);
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(moves(&session.replies()), 0, "{fen}");
        assert_eq!(session.send(&["stop"]), [best]);
    }
}

#[test]
fn any_command_that_needs_the_search_to_finish_ends_an_endless_one() {
    for command in [
        "position startpos",
        "ucinewgame",
        "setoption name Hash value 8",
        "go depth 1",
    ] {
        let mut session = Session::new();
        let replies = session.run(&["go infinite", command]);
        let expected = 1 + usize::from(command == "go depth 1");
        assert_eq!(moves(&replies), expected, "{command}");
    }
    let mut session = Session::new();
    session.send(&["go infinite"]);
    assert!(!session.uci.handle("quit"));
    assert_eq!(moves(&session.replies()), 1);
}

#[test]
fn a_pondering_search_ignores_its_limits_until_ponderhit() {
    let mut session = Session::new();
    for (position, go) in [
        ("position startpos", "go ponder movetime 40"),
        ("position startpos", "go wtime 200 btime 200 ponder"),
        ("position startpos", "go ponder depth 2"),
        (MATE_IN_ONE, "go ponder wtime 60000 btime 60000"),
    ] {
        session.send(&[position, go]);
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(moves(&session.replies()), 0, "{go}");
        let replies = session.send_and_wait_for_move(&["ponderhit"]);
        assert_eq!(moves(&replies), 1, "{go}");
        let replies = session.send(&["ponderhit", "stop", "ponderhit"]);
        assert_eq!(moves(&replies), 0, "{go}");
    }
}

#[test]
fn ponderhit_keeps_the_rest_of_the_time_budget() {
    let mut session = Session::new();
    let start = Instant::now();
    session.send(&["go ponder movetime 400", "ponderhit"]);
    let replies = session.send(&["position startpos"]);
    assert_eq!(moves(&replies), 1);
    assert!(start.elapsed() >= Duration::from_millis(150));
}

#[test]
fn ponderhit_without_limits_keeps_searching_until_stop() {
    let mut session = Session::new();
    session.send(&[MATE_IN_ONE, "go ponder", "ponderhit"]);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(moves(&session.replies()), 0);
    assert_eq!(moves(&session.send(&["stop"])), 1);
}

#[test]
fn a_wrong_guess_ends_the_pondering_search_with_one_move() {
    for command in ["stop", "position startpos", "ucinewgame", "go depth 1"] {
        let mut session = Session::new();
        let replies = session.run(&[
            "setoption name Threads value 2",
            "go ponder wtime 6000000 btime 6000000",
            command,
        ]);
        let expected = 1 + usize::from(command == "go depth 1");
        assert_eq!(moves(&replies), expected, "{command}");
    }
    let mut session = Session::new();
    session.send(&["go ponder wtime 6000000 btime 6000000"]);
    assert!(!session.uci.handle("quit"));
    assert_eq!(moves(&session.replies()), 1);
}

#[test]
fn bestmove_names_the_reply_that_the_engine_expects() {
    let mut session = Session::new();
    let replies = session.run(&["go depth 6"]);
    let [info, best] = &replies[replies.len() - 2..] else {
        unreachable!()
    };
    let (_, pv) = info.split_once(" pv ").unwrap();
    let line: Vec<&str> = pv.split(' ').take(2).collect();
    assert_eq!(*best, format!("bestmove {} ponder {}", line[0], line[1]));

    let replies = session.run(&[MATE_IN_ONE, "go depth 6"]);
    assert_eq!(replies.last().unwrap(), "bestmove g6g7");
}

#[test]
fn a_path_can_contain_spaces() {
    for (value, path) in [
        ("value /my nets/a  b.nnue ", Some("/my nets/a  b.nnue")),
        ("value <empty>", None),
        ("value", None),
        ("", None),
    ] {
        assert_eq!(
            parse_path(&format!("setoption name EvalFile {value}")),
            path
        );
    }
}

#[test]
fn an_unusable_syzygy_path_leaves_the_search_working() {
    let mut session = Session::new();
    let replies = session.run(&[
        "setoption name SyzygyPath value /dev/null/no such tables:",
        FORCED,
        "go depth 1",
        "setoption name SyzygyPath value <empty>",
    ]);
    assert_eq!(
        replies.first().unwrap(),
        "info string No Syzygy tables found"
    );
    assert!(replies.contains(&"bestmove h1g2".to_string()));
    assert!(!replies.iter().any(|line| line.contains("tbhits")));
    assert_eq!(replies.last().unwrap(), "info string Syzygy disabled");
}

#[test]
fn tablebase_hits_are_reported() {
    let mut session = Session::new();
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/syzygy");
    let replies = session.run(&[
        &format!("setoption name SyzygyPath value {path}"),
        "position fen 8/4k3/8/3pP3/3K4/8/8/8 w - - 0 1",
        "go depth 4",
    ]);
    assert!(replies[replies.len() - 2].contains(" tbhits "));
}

#[test]
fn eval_file_changes_clear_the_table_and_failed_loads_do_not() {
    let mut session = Session::new();
    let bundled = session.uci.network.fingerprint().to_string();
    let first = nodes(&session.run(&OPENING_SEARCH));
    let error = session.run(&["setoption name EvalFile value /no such file"]);
    assert!(error[0].starts_with("info string EvalFile error: "));
    assert!(nodes(&session.run(&OPENING_SEARCH)) < first);

    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/networks/oxrequin.nnue");
    for path in [path, "<empty>"] {
        let replies = session.run(&[&format!("setoption name EvalFile value {path}")]);
        assert_eq!(replies, [format!("info string EvalFile {bundled}")]);
        assert_eq!(nodes(&session.run(&OPENING_SEARCH)), first);
    }
}

#[test]
fn move_history_lasts_until_a_new_game_network_or_thread_count() {
    let mut session = Session::new();
    let mut search = |commands: &[&str]| {
        session.uci.finish();
        session.uci.table.clear();
        nodes(&session.run(&[commands, &["go depth 6"]].concat()))
    };
    let first = search(&[]);
    assert_ne!(search(&[]), first);
    assert_ne!(search(&["setoption name Threads value 1"]), first);
    for reset in [
        ["ucinewgame"].as_slice(),
        &["setoption name EvalFile value <empty>"],
        &[
            "setoption name Threads value 2",
            "setoption name Threads value 1",
        ],
    ] {
        assert_eq!(search(reset), first, "{reset:?}");
    }
}

#[test]
fn every_thread_keeps_its_own_move_history() {
    let mut session = Session::new();
    for (command, threads) in [
        ("setoption name Threads value 2", 2),
        ("go depth 3", 2),
        ("ucinewgame", 2),
        ("setoption name EvalFile value <empty>", 2),
        ("setoption name Threads value 1", 1),
    ] {
        session.run(&[command]);
        assert_eq!(session.uci.histories.len(), threads, "{command}");
    }
}
