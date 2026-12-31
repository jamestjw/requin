use std::io::{BufRead, Write};
use std::str::FromStr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Sender, channel};
use std::thread::JoinHandle;

use crate::correction::Corrections;
use crate::history::History;
use crate::movegen;
use crate::nnue::Network;
use crate::position::{Line, Position};
use crate::search::{Engine, Info, Limits, Signals};
use crate::syzygy::Tablebase;
use crate::time::Clock;
use crate::tt::{self, TranspositionTable};
use crate::types::{Colour, MATE, MATE_IN_MAX_PLY, MAX_PLY, Move, PieceType};

const DEFAULT_OVERHEAD: i64 = 30;
const MAX_OVERHEAD: i64 = 5000;
const NO_PATH: &str = "<empty>";

type Send = Arc<dyn Fn(String) + std::marker::Send + Sync>;

struct Running {
    signals: Arc<Signals>,
    is_endless: bool,
    bestmove_gate: Option<Sender<()>>,
    thread: JoinHandle<Vec<History>>,
}

pub struct Startup {
    pub network: Network,
    pub network_path: Option<String>,
    pub tablebase_path: Option<String>,
}

pub struct Uci {
    send: Send,
    game: (Position, Line),
    overhead: i64,
    hash_megabytes: usize,
    histories: Vec<History>,
    corrections: Arc<Corrections>,
    table: Arc<TranspositionTable>,
    network: Arc<Network>,
    tablebase: Arc<Tablebase>,
    #[cfg(feature = "bundled")]
    default_network: String,
    #[cfg(feature = "bundled")]
    default_tablebase: String,
    running: Option<Running>,
}

fn fresh_histories(threads: usize) -> Vec<History> {
    std::iter::repeat_with(History::default)
        .take(threads)
        .collect()
}

fn max_threads() -> usize {
    std::thread::available_parallelism().map_or(1, usize::from)
}

pub fn run(startup: Startup) {
    let mut uci = Uci::new(startup, |line| {
        if writeln!(std::io::stdout(), "{line}").is_err() {
            std::process::exit(1);
        }
    });
    for line in std::io::stdin().lock().split(b'\n').map_while(Result::ok) {
        if !uci.handle(&String::from_utf8_lossy(&line)) {
            return;
        }
    }
    uci.finish();
}

impl Uci {
    pub fn new(
        startup: Startup,
        send: impl Fn(String) + std::marker::Send + Sync + 'static,
    ) -> Uci {
        #[cfg(feature = "bundled")]
        let path_or_none = |path: &Option<String>| path.clone().unwrap_or(NO_PATH.to_string());
        Uci {
            send: Arc::new(send),
            game: Position::start(),
            overhead: DEFAULT_OVERHEAD,
            hash_megabytes: tt::DEFAULT_MEGABYTES,
            histories: fresh_histories(1),
            corrections: Arc::default(),
            table: Arc::default(),
            network: Arc::new(startup.network),
            tablebase: Arc::new(if cfg!(feature = "bundled") {
                startup
                    .tablebase_path
                    .as_deref()
                    .map_or_else(Tablebase::default, Tablebase::load)
            } else {
                Tablebase::default()
            }),
            #[cfg(feature = "bundled")]
            default_network: path_or_none(&startup.network_path),
            #[cfg(feature = "bundled")]
            default_tablebase: path_or_none(&startup.tablebase_path),
            running: None,
        }
    }

    fn send(&self, line: impl Into<String>) {
        (self.send)(line.into());
    }

    pub fn handle(&mut self, line: &str) -> bool {
        let words: Vec<&str> = line.split_whitespace().collect();
        let Some((&command, args)) = words.split_first() else {
            return true;
        };
        match command {
            "isready" => self.send("readyok"),
            "uci" => self.identify(),
            "stop" => {
                if let Some(running) = &self.running {
                    running.signals.cancel.store(true, Relaxed);
                }
                self.finish();
            }
            "ponderhit" => self.ponderhit(),
            "ucinewgame" => {
                self.finish();
                self.table.clear();
                self.forget_searches(self.histories.len());
                self.game = Position::start();
            }
            "position" => {
                self.finish();
                match parse_position(args) {
                    Ok(game) => self.game = game,
                    Err(message) => self.send(format!("info string {message}")),
                }
            }
            "setoption" => {
                self.finish();
                self.set_option(line, args);
            }
            "go" => {
                self.finish();
                self.go(args);
            }
            "quit" => {
                self.finish();
                return false;
            }
            _ => {}
        }
        true
    }

    pub fn finish(&mut self) {
        let Some(running) = self.running.take() else {
            return;
        };
        if running.bestmove_gate.is_some() {
            running.signals.cancel.store(true, Relaxed);
        }
        drop(running.bestmove_gate);
        self.histories = running.thread.join().expect("the search thread panicked");
    }

    fn ponderhit(&mut self) {
        let Some(running) = &mut self.running else {
            return;
        };
        running.signals.pondering.store(false, Relaxed);
        if !running.is_endless {
            running.bestmove_gate = None;
        }
    }

    fn identify(&self) {
        let threads = max_threads();
        let (hash, max_hash) = (tt::DEFAULT_MEGABYTES, tt::MAX_MEGABYTES);
        self.send(format!(
            "id name requin NNUE {}",
            self.network.fingerprint()
        ));
        self.send("id author James Tan");
        self.send(format!(
            "option name Move Overhead type spin default {DEFAULT_OVERHEAD} min 0 max {MAX_OVERHEAD}"
        ));
        self.send(format!(
            "option name Threads type spin default 1 min 1 max {threads}"
        ));
        self.send(format!(
            "option name Hash type spin default {hash} min 1 max {max_hash}"
        ));
        self.send("option name Ponder type check default false");
        #[cfg(feature = "bundled")]
        {
            self.send(format!(
                "option name EvalFile type string default {}",
                self.default_network
            ));
            self.send(format!(
                "option name SyzygyPath type string default {}",
                self.default_tablebase
            ));
        }
        self.send("uciok");
    }

    fn set_option(&mut self, line: &str, args: &[&str]) {
        let split = args.iter().position(|&word| word == "value");
        let (name, value) = args.split_at(split.unwrap_or(args.len()));
        let name = name[1.min(name.len())..].join(" ").to_ascii_lowercase();
        let number = value.get(1).and_then(|n| n.parse::<i64>().ok());
        match (name.as_str(), number) {
            #[cfg(feature = "bundled")]
            ("evalfile", _) => self.set_network(parse_path(line)),
            ("syzygypath", _) if cfg!(feature = "bundled") => {
                self.tablebase =
                    Arc::new(parse_path(line).map_or_else(Tablebase::default, Tablebase::load));
                self.send(format!("info string {}", self.tablebase.status()));
            }
            ("move overhead", Some(n)) => self.overhead = n.clamp(0, MAX_OVERHEAD),
            ("threads", Some(n)) => {
                let threads = n.clamp(1, max_threads() as i64) as usize;
                if threads != self.histories.len() {
                    self.forget_searches(threads);
                }
            }
            ("hash", Some(n)) => self.set_hash(n.clamp(1, tt::MAX_MEGABYTES as i64) as usize),
            _ => {}
        }
    }

    fn forget_searches(&mut self, threads: usize) {
        self.histories = fresh_histories(threads);
        self.corrections = Arc::default();
    }

    #[cfg(feature = "bundled")]
    fn set_network(&mut self, path: Option<&str>) {
        match path.map_or_else(|| Ok(Network::default()), Network::load) {
            Ok(network) => {
                self.table.clear();
                self.forget_searches(self.histories.len());
                self.network = Arc::new(network);
                let fingerprint = self.network.fingerprint();
                self.send(format!("info string EvalFile {fingerprint}"));
            }
            Err(message) => self.send(format!("info string EvalFile error: {message}")),
        }
    }

    fn set_hash(&mut self, megabytes: usize) {
        if megabytes == self.hash_megabytes {
            return;
        }
        match TranspositionTable::new(megabytes) {
            Some(table) => {
                self.hash_megabytes = megabytes;
                self.table = Arc::new(table);
            }
            None => {
                self.send("info string Cannot allocate the hash table, keeping the current one")
            }
        }
    }

    fn go(&mut self, args: &[&str]) {
        let (clock, depth) = parse_go(args);
        let budget = clock.budget(self.game.0.side_to_move(), self.overhead);
        let is_endless = depth.is_none() && budget.is_none();
        let is_pondering = args.contains(&"ponder");
        let must_wait_for_gui = is_endless || is_pondering;
        let limits = Limits {
            depth: depth.unwrap_or(MAX_PLY as i32),
            budget,
        };
        let signals = Arc::new(Signals {
            pondering: AtomicBool::new(is_pondering),
            ..Signals::default()
        });
        let (send, game) = (self.send.clone(), self.game.clone());
        let (network, table) = (self.network.clone(), self.table.clone());
        let (corrections, tablebase) = (self.corrections.clone(), self.tablebase.clone());
        let mut histories = std::mem::take(&mut self.histories);
        let search_signals = signals.clone();
        let (sender, gate_opened) = channel();
        let bestmove_gate = must_wait_for_gui.then_some(sender);
        let thread = std::thread::spawn(move || {
            let engine = Engine {
                network: &network,
                table: &table,
                corrections: &corrections,
                tablebase: &tablebase,
                signals: &search_signals,
            };
            let mut expected_reply = None;
            let best = engine.best_move(&game, limits, &mut histories, &mut |info| {
                expected_reply = info.pv.get(1).copied();
                send(format_info(info));
            });
            let best = best.map_or("0000".to_string(), |m| m.to_string());
            let ponder = expected_reply.map_or(String::new(), |m| format!(" ponder {m}"));
            if must_wait_for_gui {
                // UCI forbids `bestmove` from an endless search before `stop`, and from a pondering
                // one before `ponderhit` or `stop`, even after the last depth.
                let _ = gate_opened.recv();
            }
            send(format!("bestmove {best}{ponder}"));
            histories
        });
        self.running = Some(Running {
            signals,
            is_endless,
            bestmove_gate,
            thread,
        });
    }
}

pub fn parse_position(args: &[&str]) -> Result<(Position, Line), String> {
    let split = args.iter().position(|&word| word == "moves");
    let (setup, moves) = args.split_at(split.unwrap_or(args.len()));
    let (mut pos, mut line) = match setup {
        ["startpos"] => Position::start(),
        ["fen", fen @ ..] => Position::from_fen(&fen.join(" "))?,
        _ => return Err("Invalid position".to_string()),
    };
    for word in moves.iter().skip(1) {
        let m = find_move(&pos, word).ok_or_else(|| format!("Illegal move {word}"))?;
        pos = pos.play(m, &mut line);
    }
    Ok((pos, line))
}

pub fn find_move(pos: &Position, name: &str) -> Option<Move> {
    movegen::legal(pos)
        .into_iter()
        .rev()
        .find(|m| m.to_string() == name)
}

fn parse_path(line: &str) -> Option<&str> {
    let (_, path) = line.split_once("value")?;
    Some(path.trim()).filter(|path| !path.is_empty() && *path != NO_PATH)
}

fn parse_go(args: &[&str]) -> (Clock, Option<i32>) {
    fn number<T: FromStr>(word: &str) -> Option<T> {
        word.parse().ok()
    }
    let mut clock = Clock::default();
    let mut depth = None;
    let mut words = args.iter().peekable();
    while let Some(&key) = words.next() {
        let Some(&&value) = words.peek() else { break };
        match key {
            "wtime" => clock.time[Colour::White.index()] = number(value),
            "btime" => clock.time[Colour::Black.index()] = number(value),
            "winc" => clock.increment[Colour::White.index()] = number(value).unwrap_or(0),
            "binc" => clock.increment[Colour::Black.index()] = number(value).unwrap_or(0),
            "movestogo" => clock.moves_to_go = number(value),
            "movetime" => clock.move_time = number(value),
            "depth" => depth = number(value).filter(|n| (1..=MAX_PLY as i32).contains(n)),
            _ => continue,
        }
        words.next();
    }
    (clock, depth)
}

fn format_score(score: i32) -> String {
    if score.abs() > MATE_IN_MAX_PLY {
        let moves = (MATE - score.abs() + 1) / 2;
        format!("mate {}", moves * score.signum())
    } else {
        format!("cp {}", score * 100 / PieceType::Pawn.value())
    }
}

fn format_info(info: &Info) -> String {
    let counts = &info.counts;
    let nodes = counts.nodes();
    let nps = (nodes as f64 / info.elapsed.as_secs_f64()) as u64;
    let percent = |part: u64, whole: u64| (part * 100).checked_div(whole).unwrap_or(0);
    let tablebase_hits = match counts.tablebase_hits {
        0 => String::new(),
        hits => format!(" tbhits {hits}"),
    };
    let pv: Vec<String> = info.pv.iter().map(Move::to_string).collect();
    format!(
        "info depth {} seldepth {} score {} nodes {nodes} nps {nps} tthit {} cut {}{tablebase_hits} pv {}",
        info.depth,
        info.deepest_ply,
        format_score(info.score),
        percent(counts.table_hits, counts.table_probes),
        percent(counts.cutoffs, nodes),
        pv.join(" "),
    )
}

#[cfg(all(test, feature = "bundled"))]
mod tests;
