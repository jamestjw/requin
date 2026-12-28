use std::env::VarError;
use std::process::ExitCode;
use std::time::Instant;

use requin::nnue::Network;
use requin::position::{Position, START_FEN};
use requin::uci::Startup;
use requin::{bench, perft, uci};

const USAGE: &str = "Usage:
  requin [--eval-file FILE]                 speak UCI
  requin [--eval-file FILE] bench [rule50]  search the benchmark positions
  requin perft DEPTH [FEN]                  count the positions at a depth";

fn env_path(name: &str) -> Result<Option<String>, String> {
    match std::env::var(name) {
        Ok(path) => Ok(Some(path).filter(|path| !path.is_empty())),
        Err(VarError::NotPresent) => Ok(None),
        Err(error) => Err(format!("{name}: {error}")),
    }
}

fn run_perft(depth: &str, fen: &str) -> Result<(), String> {
    let depth: u32 = depth.parse().map_err(|_| USAGE)?;
    let (pos, mut line) = Position::from_fen(fen)?;
    let start = Instant::now();
    let mut total = 0;
    for (m, count) in perft::divide(&pos, &mut line, depth.max(1)) {
        println!("{m}: {count}");
        total += count;
    }
    println!(
        "\ntotal: {total}  time={:.3}s",
        start.elapsed().as_secs_f64()
    );
    Ok(())
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|arg| arg.into_string())
        .collect::<Result<_, _>>()
        .map_err(|arg| format!("The argument {arg:?} is not valid UTF-8"))?;
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let (network_path, args) = match args.as_slice() {
        ["--eval-file", path, rest @ ..] => (Some(path.to_string()), rest),
        args => (env_path("REQUIN_EVAL_FILE")?, args),
    };
    let network = || match &network_path {
        Some(path) => Network::load(path).map_err(|error| format!("EvalFile error: {error}")),
        None => Ok(Network::default()),
    };
    match args {
        [] => uci::run(Startup {
            network: network()?,
            network_path,
            tablebase_path: env_path("REQUIN_SYZYGY_PATH")?,
        }),
        ["bench"] => bench::run(&network()?, false),
        ["bench", "rule50"] => bench::run(&network()?, true),
        ["perft", depth] => run_perft(depth, START_FEN)?,
        ["perft", depth, fen] => run_perft(depth, fen)?,
        _ => return Err(USAGE.to_string()),
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}
