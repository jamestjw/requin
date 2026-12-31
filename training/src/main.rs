mod fit;
mod matches;
mod play;
mod series;

use std::fs;
use std::path::Path;
use std::thread;

use bullet_lib::game::formats::bulletformat::{BulletFormat, ChessBoard};
use rand::{Rng, SeedableRng, rngs::StdRng, seq::SliceRandom};
use requin::{nnue::Network, uci};
use series::{Attempt, Config, Series};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const WIDTH: usize = if cfg!(feature = "small") { 32 } else { 128 };
const QA: i16 = 512;
const QB: i32 = 4096;
const SCALE: i32 = 200;

fn encode(body: &[u8]) -> Vec<u8> {
    let mut bytes = b"OXNNUE02".to_vec();
    for field in [768, WIDTH as i32, i32::from(QA), QB, SCALE] {
        bytes.extend(field.to_le_bytes());
    }
    bytes.extend(body);
    bytes
}

fn zero() -> Vec<u8> {
    encode(&vec![0; 2 * WIDTH * (768 + 1 + 2) + 4])
}

const USAGE: &str = "Usage:
  requin-training start RUN FASTCHESS ATTEMPTS GAMES DEPTH EPOCHS PAIRS SEED
  requin-training resume RUN FASTCHESS TOTAL_ATTEMPTS
  requin-training verify RUN FASTCHESS DEPTH PAIRS SEED
  requin-training compare ATTEMPT_A ATTEMPT_B OUT FASTCHESS DEPTH PAIRS SEED
  requin-training engine NETWORK";

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let (mut series, limit) = match args.as_slice() {
        [cmd, a, b, out, fast, depth, pairs, seed] if cmd == "compare" => {
            return series::compare(
                [a, b],
                Path::new(out),
                Path::new(fast),
                depth.parse()?,
                pairs.parse()?,
                seed.parse()?,
            );
        }
        [cmd, root, fast, depth, pairs, seed] if cmd == "verify" => {
            return series::verify(root, fast, depth.parse()?, pairs.parse()?, seed.parse()?);
        }
        [cmd, path] if cmd == "engine" => {
            uci::run(uci::Startup {
                network: Network::load(path)?,
                network_path: Some(path.clone()),
                tablebase_path: None,
            });
            return Ok(());
        }
        [cmd, root, fast, limit, games, depth, epochs, pairs, seed] if cmd == "start" => {
            let limit = limit.parse::<std::num::NonZeroUsize>()?.get();
            let config = Config {
                games: games.parse()?,
                depth: depth.parse()?,
                epochs: epochs.parse()?,
                pairs: pairs.parse()?,
                seed: seed.parse()?,
            };
            (Series::open(root, fast, Some(config))?, limit)
        }
        [cmd, root, fast, limit] if cmd == "resume" => {
            (Series::open(root, fast, None)?, limit.parse()?)
        }
        _ => return Err(USAGE.into()),
    };
    while series.history.len() < limit {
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
    let (data, results) = generate(&net, cfg, &mut rng);
    if data.is_empty() {
        return Err("no quiet positions from completed games".into());
    }
    let fresh = data.len();
    let shard = dir.join("fresh.bin");
    fs::write(&shard, ChessBoard::as_bytes_slice(&data))?;
    drop(data);
    let mut samples = fs::read(&shard)?;
    for old in series.history.iter().rev().take(3) {
        if old.actor != net.fingerprint() {
            break;
        }
        samples.extend(fs::read(series.path(old.id).join("fresh.bin"))?);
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
    let parent = (series.generation() > 0).then_some(bytes.as_slice());
    let (weights, student) = fit::train(dir, positions, cfg.epochs, rng.random(), parent, &probes)?;
    let candidate = dir.join("candidate.nnue");
    fs::write(&candidate, weights)?;
    let gate = matches::run(
        dir,
        &series.fast,
        &candidate,
        &actor,
        cfg.depth,
        cfg.pairs,
        Some(n),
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
            &series.root.join("zero.nnue"),
            cfg.depth,
            cfg.baseline_pairs(),
            None,
        )?)
    } else {
        None
    };
    Ok(Attempt {
        id: n,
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

fn generate(net: &Network, cfg: &Config, rng: &mut StdRng) -> (Vec<ChessBoard>, [usize; 4]) {
    let workers = thread::available_parallelism()
        .map_or(1, usize::from)
        .min(3)
        .min(cfg.games);
    let seeds: Vec<u64> = (0..cfg.games).map(|_| rng.random()).collect();
    let mut data = Vec::new();
    let mut results = [0; 4];
    thread::scope(|scope| {
        let jobs: Vec<_> = seeds
            .chunks(cfg.games.div_ceil(workers))
            .map(|chunk| {
                scope.spawn(move || {
                    chunk
                        .iter()
                        .map(|&seed| play::game(net, cfg.depth, &mut StdRng::seed_from_u64(seed)))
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
