mod fit;
mod lab;
mod matches;
mod play;
mod ratings;
mod series;

use std::fs;
use std::path::Path;
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use bullet_lib::game::formats::bulletformat::{BulletFormat, ChessBoard};
use rand::{Rng, SeedableRng, rngs::StdRng, seq::SliceRandom};
use requin::{nnue::Network, uci};
use series::{Attempt, Config, Series};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const WIDTH: usize = if cfg!(feature = "small") {
    32
} else if cfg!(feature = "medium") {
    64
} else if cfg!(feature = "large") {
    256
} else {
    128
};
const QA: i16 = 512;
const QB: i32 = 4096;
const SCALE: i32 = 200;

const BUCKETS: usize = 8;
const HEADER: usize = 28;

fn encode(version: &[u8; 8], body: &[u8]) -> Vec<u8> {
    let mut bytes = version.to_vec();
    for field in [768, WIDTH as i32, i32::from(QA), QB, SCALE] {
        bytes.extend(field.to_le_bytes());
    }
    bytes.extend(body);
    bytes
}

fn zero() -> Vec<u8> {
    encode(b"OXNNUE02", &vec![0; 2 * WIDTH * (768 + 1 + 2) + 4])
}

const USAGE: &str = "Usage:
  requin-training start RUN FASTCHESS ATTEMPTS GAMES MOVE_MS EPOCHS PAIRS SEED
  requin-training continue32 RUN FASTCHESS ATTEMPTS GAMES MOVE_MS EPOCHS PAIRS SEED GEN8
  requin-training begin RUN FASTCHESS NETWORK CONFIG.json [SHARD.bin...]
  requin-training resume RUN FASTCHESS TOTAL_ATTEMPTS
  requin-training until RUN FASTCHESS UNIX_SECONDS
  requin-training verify RUN FASTCHESS PAIRS SEED
  requin-training compare ATTEMPT_A ATTEMPT_B OUT FASTCHESS PAIRS SEED
  requin-training rate NETWORK OUT FASTCHESS REFERENCE_DIR PAIRS CONCURRENCY SEED NAME [NAME...]
  requin-training lab generate NETWORK OUT_DIR SHARDS GAMES MOVE_MS WORKERS SEED [VARIETY.json]
  requin-training lab fit PARENT|new OUT EPOCHS RATE OUTCOME_WEIGHT[c] EXTREME_KEEP SEED DATA.bin [DATA.bin...]
  requin-training lab scale NETWORK FACTOR OUT.nnue
  requin-training lab widen NETWORK SEED OUT.nnue
  requin-training lab coverage DATA.bin [DATA.bin...]
  requin-training lab loss DATA.bin NETWORK [NETWORK...]
  requin-training lab match NETWORK_A NETWORK_B OUT FASTCHESS PAIRS SEED CONCURRENCY
  requin-training lab gate CANDIDATE CHAMPION OUT FASTCHESS PAIRS SEED CONCURRENCY
  requin-training engine NETWORK";

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let mut deadline = u64::MAX;
    let (mut series, limit) = match args.as_slice() {
        [cmd, root, fast, source, settings, shards @ ..] if cmd == "begin" => {
            let config: Config = serde_json::from_slice(&fs::read(settings)?)?;
            if config.recipe.is_none() || config.clock != matches::CLOCK {
                return Err(USAGE.into());
            }
            Series::begin_from(root, fast, config, Path::new(source), shards)?;
            return Ok(());
        }
        [cmd, rest @ ..] if cmd == "lab" => return lab::run(rest),
        [
            cmd,
            net,
            out,
            fast,
            binaries,
            pairs,
            concurrency,
            seed,
            names @ ..,
        ] if cmd == "rate" && !names.is_empty() => {
            return ratings::run(
                Path::new(net),
                Path::new(out),
                Path::new(fast),
                Path::new(binaries),
                [pairs.parse()?, concurrency.parse()?],
                seed.parse()?,
                names,
            );
        }
        [cmd, root, fast, end] if cmd == "until" => {
            deadline = end.parse()?;
            (Series::open(root, fast, None)?, usize::MAX)
        }
        [cmd, a, b, out, fast, pairs, seed] if cmd == "compare" => {
            return series::compare(
                [a, b],
                Path::new(out),
                Path::new(fast),
                pairs.parse()?,
                seed.parse()?,
            );
        }
        [cmd, root, fast, pairs, seed] if cmd == "verify" => {
            return series::verify(root, fast, pairs.parse()?, seed.parse()?);
        }
        [cmd, path] if cmd == "engine" => {
            uci::run(uci::Startup {
                network: Network::load(path)?,
                network_path: Some(path.clone()),
                tablebase_path: None,
            });
            return Ok(());
        }
        [
            cmd,
            root,
            fast,
            limit,
            games,
            ms,
            epochs,
            pairs,
            seed,
            extra @ ..,
        ] if (cmd == "start" && extra.is_empty())
            || (cmd == "continue32" && WIDTH == 32 && extra.len() == 1) =>
        {
            let limit = limit.parse::<std::num::NonZeroUsize>()?.get();
            let config = Config {
                games: games.parse()?,
                move_ms: ms.parse()?,
                clock: matches::CLOCK.to_owned(),
                from_gen8: !extra.is_empty(),
                recipe: None,
                epochs: epochs.parse()?,
                pairs: pairs.parse()?,
                seed: seed.parse()?,
            };
            (
                Series::open(root, fast, Some((config, extra.first().map(Path::new))))?,
                limit,
            )
        }
        [cmd, root, fast, limit] if cmd == "resume" => {
            (Series::open(root, fast, None)?, limit.parse()?)
        }
        _ => return Err(USAGE.into()),
    };
    while series.history.len() < limit
        && SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() < deadline
    {
        let dir = series.begin()?;
        let attempt = run(&series, &dir)?;
        series.commit(&dir, attempt)?;
    }
    println!("Champion: {}", series.champion().display());
    Ok(())
}

fn run(series: &Series, dir: &Path) -> Result<Attempt> {
    let cfg = &series.config;
    let n = series.history.len() + 1;
    let actor = series.champion();
    let bytes = fs::read(&actor)?;
    let net = Network::decode(&bytes)?;
    let mut rng = StdRng::seed_from_u64(cfg.seed.wrapping_add(n as u64));
    let probes = series.book(dir, &mut StdRng::seed_from_u64(rng.random()))?;
    let misses = series
        .history
        .iter()
        .rev()
        .take_while(|a| a.gate.verdict != matches::Verdict::Promote)
        .count();
    let phase = if cfg.from_gen8 { misses % 4 } else { 0 };
    let mut move_ms = cfg.move_ms * [1, 2, 2, 3][phase];
    let mut epochs = cfg.epochs + [0, 0, 2, 0][phase];
    let mut outcome_weight = [0.5, 0.35, 0.65, 0.25][phase];
    let mut workers = thread::available_parallelism()
        .map_or(1, usize::from)
        .min(3);
    let parent = (cfg.continues() || series.generation() > 0).then_some(bytes.as_slice());
    let mut rate = fit::default_rate(parent.is_some());
    if parent.is_none() {
        outcome_weight = 1.0;
    }
    let mut variety = play::Variety::default();
    let mut clean_outcomes = false;
    if let Some(recipe) = &cfg.recipe {
        (variety, clean_outcomes) = (recipe.variety, recipe.clean_outcomes);
        (move_ms, epochs, workers) = (cfg.move_ms, cfg.epochs, recipe.workers);
        (outcome_weight, rate) = (recipe.outcome_weight, recipe.rate);
    }
    println!(
        "Attempt {n}: {move_ms} ms/move, {epochs} epochs, clock {}",
        cfg.clock
    );
    let (data, results) = generate(&net, cfg.games, workers, move_ms, &variety, &mut rng);
    if data.is_empty() {
        return Err("no quiet positions from completed games".into());
    }
    let fresh = data.len();
    let shard = dir.join("fresh.bin");
    fs::write(&shard, ChessBoard::as_bytes_slice(&data))?;
    drop(data);
    let mut samples = fs::read(&shard)?;
    if let Some(recipe) = &cfg.recipe {
        samples.extend(series.replay(recipe.replay)?.concat());
    } else {
        for old in series.history.iter().rev().take(3) {
            if old.actor != net.fingerprint() {
                break;
            }
            samples.extend(fs::read(series.path(old.id).join("fresh.bin"))?);
        }
    }
    if let Some(recipe) = &cfg.recipe {
        samples = lab::thin(&samples, recipe.extreme_keep, &mut rng)?;
    }
    let (records, []) = samples.as_chunks_mut::<32>() else {
        return Err("incomplete Bullet record".into());
    };
    records.shuffle(&mut rng);
    let positions = records.len();
    fs::write(dir.join("train.bin"), samples)?;
    println!(
        "Attempt {n}: {results:?} (white, draw, black, capped), {fresh} new samples, {positions} total"
    );
    let (weights, student) = fit::train(
        dir,
        positions,
        fit::Settings {
            epochs,
            rate,
            outcome_weight,
            clean_outcomes,
        },
        rng.random(),
        parent,
        &probes,
    )?;
    let candidate = dir.join("candidate.nnue");
    fs::write(&candidate, weights)?;
    let gate = matches::run(
        dir,
        &series.fast,
        &candidate,
        &actor,
        cfg.pairs,
        Some(n + cfg.attempt_offset()),
        cfg.concurrency(),
    )?;
    println!("Attempt {n}: {gate:?}");
    let baseline = if gate.verdict == matches::Verdict::Promote {
        let check = dir.join("baseline");
        fs::create_dir(&check)?;
        fs::copy(series.root.join("baseline.epd"), check.join("openings.epd"))?;
        Some(matches::run(
            &check,
            &series.fast,
            &candidate,
            &series.root.join("initial.nnue"),
            cfg.baseline_pairs(),
            None,
            cfg.concurrency(),
        )?)
    } else {
        None
    };
    Ok(Attempt {
        id: n,
        move_ms,
        epochs,
        outcome_weight,
        actor: net.fingerprint().into(),
        candidate: student.fingerprint().into(),
        results,
        fresh,
        positions,
        shard: series::digest(&shard)?,
        gate,
        baseline,
    })
}

fn generate(
    net: &Network,
    games: usize,
    workers: usize,
    move_ms: i64,
    variety: &play::Variety,
    rng: &mut StdRng,
) -> (Vec<ChessBoard>, [usize; 4]) {
    let workers = workers.min(games);
    let seeds: Vec<u64> = (0..games).map(|_| rng.random()).collect();
    let mut data = Vec::new();
    let mut results = [0; 4];
    thread::scope(|scope| {
        let jobs: Vec<_> = seeds
            .chunks(games.div_ceil(workers))
            .map(|chunk| {
                scope.spawn(move || {
                    chunk
                        .iter()
                        .map(|&seed| {
                            play::game(net, move_ms, variety, &mut StdRng::seed_from_u64(seed))
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        for job in jobs {
            for game in job.join().unwrap() {
                let index = match game.outcome {
                    Some(1.0) => 0,
                    Some(0.5) => 1,
                    Some(_) => 2,
                    None => 3,
                };
                results[index] += 1;
                data.extend(game.positions);
            }
        }
    });
    (data, results)
}
