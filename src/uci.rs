use std::io::{BufRead, Write};
use std::str::FromStr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Sender, channel};
use std::thread::JoinHandle;

use crate::movegen;
use crate::nnue::Network;
use crate::position::{Line, Position};
use crate::search::{Engine, Info, Limits};
use crate::syzygy::Tablebase;
use crate::time::Clock;
use crate::tt::{self, TranspositionTable};
use crate::types::{Colour, MATE, MATE_IN_MAX_PLY, MAX_PLY, Move, PieceType};

const UNKNOWN_LIMIT_DEPTH: i32 = 5;
const DEFAULT_OVERHEAD: i64 = 30;
const MAX_OVERHEAD: i64 = 5000;
const NO_PATH: &str = "<empty>";

type Send = Arc<dyn Fn(String) + std::marker::Send + Sync>;

struct Running {
    cancel: Arc<AtomicBool>,
    endless: Option<Sender<()>>,
    thread: JoinHandle<()>,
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
    threads: usize,
    table: Arc<TranspositionTable>,
    network: Arc<Network>,
    tablebase: Arc<Tablebase>,
    default_network: String,
    default_tablebase: String,
    running: Option<Running>,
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
        let path_or_none = |path: &Option<String>| path.clone().unwrap_or(NO_PATH.to_string());
        Uci {
            send: Arc::new(send),
            game: Position::start(),
            overhead: DEFAULT_OVERHEAD,
            hash_megabytes: tt::DEFAULT_MEGABYTES,
            threads: 1,
            table: Arc::default(),
            network: Arc::new(startup.network),
            tablebase: Arc::new(
                startup
                    .tablebase_path
                    .as_deref()
                    .map_or_else(Tablebase::default, Tablebase::load),
            ),
            default_network: path_or_none(&startup.network_path),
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
                    running.cancel.store(true, Relaxed);
                }
                self.finish();
            }
            "ucinewgame" => {
                self.finish();
                self.table.clear();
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
        if running.endless.is_some() {
            running.cancel.store(true, Relaxed);
        }
        drop(running.endless);
        if running.thread.join().is_err() {
            panic!("the search thread panicked");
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
        self.send(format!(
            "option name EvalFile type string default {}",
            self.default_network
        ));
        self.send(format!(
            "option name SyzygyPath type string default {}",
            self.default_tablebase
        ));
        self.send("uciok");
    }

    fn set_option(&mut self, line: &str, args: &[&str]) {
        let split = args.iter().position(|&word| word == "value");
        let (name, value) = args.split_at(split.unwrap_or(args.len()));
        let name = name[1.min(name.len())..].join(" ").to_ascii_lowercase();
        let number = value.get(1).and_then(|n| n.parse::<i64>().ok());
        // A path can contain spaces, so take it from the line and not the words.
        let path = line.split_once("value").map_or("", |(_, path)| path.trim());
        let path = Some(path).filter(|path| !path.is_empty() && *path != NO_PATH);
        match (name.as_str(), number) {
            ("evalfile", _) => self.set_network(path),
            ("syzygypath", _) => {
                self.tablebase = Arc::new(path.map_or_else(Tablebase::default, Tablebase::load));
                self.send(format!("info string {}", self.tablebase.status()));
            }
            ("move overhead", Some(n)) => self.overhead = n.clamp(0, MAX_OVERHEAD),
            ("threads", Some(n)) => self.threads = n.clamp(1, max_threads() as i64) as usize,
            ("hash", Some(n)) => self.set_hash(n.clamp(1, tt::MAX_MEGABYTES as i64) as usize),
            _ => {}
        }
    }

    fn set_network(&mut self, path: Option<&str>) {
        match path.map_or_else(|| Ok(Network::default()), Network::load) {
            Ok(network) => {
                self.table.clear();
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
        let has_limit = depth.is_some() || budget.is_some();
        let is_endless = !has_limit && (args.is_empty() || args.contains(&"infinite"));
        let default_depth = if budget.is_some() || is_endless {
            MAX_PLY as i32
        } else {
            UNKNOWN_LIMIT_DEPTH
        };
        let limits = Limits {
            depth: depth.unwrap_or(default_depth),
            budget,
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let (send, game) = (self.send.clone(), self.game.clone());
        let (network, table) = (self.network.clone(), self.table.clone());
        let (tablebase, threads) = (self.tablebase.clone(), self.threads);
        let is_cancelled = cancel.clone();
        let (sender, stopped) = channel();
        let endless = is_endless.then_some(sender);
        let thread = std::thread::spawn(move || {
            let engine = Engine {
                network: &network,
                table: &table,
                tablebase: &tablebase,
                cancel: &is_cancelled,
                threads,
            };
            let best = engine.best_move(&game, limits, &mut |info| send(format_info(info)));
            let best = best.map_or("0000".to_string(), |m| m.to_string());
            // UCI forbids a move from an endless search before `stop`, even after the
            // last depth. The channel closes at once for any other search.
            let _ = stopped.recv();
            send(format!("bestmove {best}"));
        });
        self.running = Some(Running {
            cancel,
            endless,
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

#[cfg(test)]
mod tests;
