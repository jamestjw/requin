//! Recipe experiments that run beside a series and never promote a network.

use std::{
    collections::HashSet,
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    mem::offset_of,
    path::Path,
};

use bullet_lib::game::{
    formats::bulletformat::{BulletFormat, ChessBoard, DataLoader},
    outputs::OutputBuckets,
};
use rand::{Rng, SeedableRng, rngs::StdRng, seq::SliceRandom};
use requin::{
    nnue::{Accumulators, Network},
    position::Position,
    types::PieceType,
};
use serde_json::json;

use crate::{
    BUCKETS, Result, SCALE,
    fit::{self, PieceBuckets, piece_bucket},
    matches, play,
    ratings::Margin,
    series,
};

const RECORD: usize = size_of::<ChessBoard>();

pub fn run(args: &[String]) -> Result<()> {
    match args {
        [
            cmd,
            net,
            out,
            shards,
            games,
            ms,
            workers,
            seed,
            variety @ ..,
        ] if cmd == "generate" && variety.len() < 2 => generate(
            Path::new(net),
            Path::new(out),
            shards.parse()?,
            games.parse()?,
            ms.parse()?,
            workers.parse()?,
            seed.parse()?,
            match variety.first() {
                Some(path) => serde_json::from_slice(&fs::read(path)?)?,
                None => play::Variety::default(),
            },
        ),
        [
            cmd,
            parent,
            out,
            epochs,
            rate,
            outcome,
            keep,
            seed,
            data @ ..,
        ] if cmd == "fit" && !data.is_empty() => fit(
            Path::new(parent),
            Path::new(out),
            fit::Settings {
                epochs: epochs.parse()?,
                rate: rate.parse()?,
                outcome_weight: outcome.trim_end_matches('c').parse()?,
                clean_outcomes: outcome.ends_with('c'),
            },
            keep.parse()?,
            seed.parse()?,
            data,
        ),
        [cmd, net, factor, out] if cmd == "scale" => {
            let scaled = fit::scale_output(&fs::read(net)?, factor.parse()?)?;
            println!("{}", Network::decode(&scaled)?.fingerprint());
            Ok(fs::write(out, scaled)?)
        }
        [cmd, net, seed, out] if cmd == "widen" => {
            let wide = fit::widen(&fs::read(net)?, seed.parse()?)?;
            println!("{}", Network::decode(&wide)?.fingerprint());
            Ok(fs::write(out, wide)?)
        }
        [cmd, data @ ..] if cmd == "coverage" && !data.is_empty() => coverage(data),
        [cmd, data, nets @ ..] if cmd == "loss" && !nets.is_empty() => loss(Path::new(data), nets),
        [cmd, a, b, out, fast, pairs, seed, concurrency] if cmd == "match" || cmd == "gate" => {
            duel(
                [a, b].map(Path::new),
                Path::new(out),
                Path::new(fast),
                pairs.parse()?,
                seed.parse()?,
                (cmd == "gate").then_some(1),
                concurrency.parse()?,
            )
        }
        _ => Err(crate::USAGE.into()),
    }
}

#[allow(clippy::too_many_arguments)]
/// Writes numbered shards and skips the ones an interrupted run already finished.
fn generate(
    net: &Path,
    out: &Path,
    shards: u64,
    games: usize,
    move_ms: i64,
    workers: usize,
    seed: u64,
    variety: play::Variety,
) -> Result<()> {
    if !variety.is_valid()
        || shards == 0
        || games == 0
        || workers == 0
        || !(1..=60000).contains(&move_ms)
    {
        return Err(crate::USAGE.into());
    }
    let net = Network::decode(&fs::read(net)?)?;
    fs::create_dir_all(out)?;
    let settings = json!({
        "actor": net.fingerprint(), "games": games, "move_ms": move_ms,
        "workers": workers, "seed": seed, "variety": variety,
    });
    let manifest = out.join("generation.json");
    if manifest.try_exists()? {
        if serde_json::from_slice::<serde_json::Value>(&fs::read(&manifest)?)? != settings {
            return Err("the shard directory holds data from other settings".into());
        }
    } else {
        fs::write(&manifest, serde_json::to_vec_pretty(&settings)?)?;
    }
    for shard in 0..shards {
        let path = out.join(format!("{shard:03}.bin"));
        if path.try_exists()? {
            continue;
        }
        let mut rng = StdRng::seed_from_u64(seed.wrapping_add(shard));
        let (data, results) = crate::generate(&net, games, workers, move_ms, &variety, &mut rng);
        let partial = path.with_extension("partial");
        fs::write(&partial, ChessBoard::as_bytes_slice(&data))?;
        fs::rename(partial, &path)?;
        println!(
            "{}: {} positions, {results:?} (white, draw, black, capped)",
            path.display(),
            data.len()
        );
    }
    Ok(())
}

fn records(path: &Path) -> Result<Vec<[u8; RECORD]>> {
    let bytes = fs::read(path)?;
    let (rows, []) = bytes.as_chunks::<RECORD>() else {
        return Err(format!("{} holds a partial record", path.display()).into());
    };
    Ok(rows.to_vec())
}

fn score_of(row: &[u8; RECORD]) -> i16 {
    let at = offset_of!(ChessBoard, score);
    i16::from_ne_bytes([row[at], row[at + 1]])
}

/// Drops a share of positions scored at least ten pawns from equal.
pub fn thin(bytes: &[u8], keep: f64, rng: &mut StdRng) -> Result<Vec<u8>> {
    let (rows, []) = bytes.as_chunks::<RECORD>() else {
        return Err("partial training record".into());
    };
    Ok(rows
        .iter()
        .filter(|row| score_of(row).unsigned_abs() < 1000 || rng.random_bool(keep))
        .flatten()
        .copied()
        .collect())
}

#[allow(clippy::too_many_arguments)]
fn fit(
    parent: &Path,
    out: &Path,
    settings: fit::Settings,
    keep: f64,
    seed: u64,
    data: &[String],
) -> Result<()> {
    if settings.epochs == 0
        || settings.rate <= 0.0
        || !(0.0..=1.0).contains(&settings.outcome_weight)
        || !(0.0..=1.0).contains(&keep)
    {
        return Err(crate::USAGE.into());
    }
    let parent = match parent.to_str() {
        Some("new") => None,
        _ => Some(fs::read(parent)?),
    };
    let actor = match &parent {
        Some(bytes) => Some(Network::decode(bytes)?.fingerprint().to_owned()),
        None => None,
    };
    let mut rng = StdRng::seed_from_u64(seed);
    let mut size = 0;
    for path in data {
        size += fs::metadata(path)?.len() as usize;
    }
    let mut bytes = Vec::with_capacity(size);
    for path in data {
        bytes.extend(thin(&fs::read(path)?, keep, &mut rng)?);
    }
    let before = size / RECORD;
    let after = bytes.len() / RECORD;
    bytes.as_chunks_mut::<RECORD>().0.shuffle(&mut rng);
    fs::create_dir(out)?;
    fs::write(out.join("train.bin"), &bytes)?;
    // Training streams the file, and a large set would otherwise crowd out parallel fits.
    drop(bytes);
    let probes = play::openings(&out.join("probes.epd"), 1, &mut rng)?;
    let (weights, net) = fit::train(
        out,
        after,
        settings,
        rng.random(),
        parent.as_deref(),
        &probes,
    )?;
    fs::write(out.join("candidate.nnue"), weights)?;
    let recipe = json!({
        "parent": actor, "width": crate::WIDTH, "candidate": net.fingerprint(), "epochs": settings.epochs, "rate": settings.rate,
        "outcome_weight": settings.outcome_weight,
        "clean_outcomes": settings.clean_outcomes, "extreme_keep": keep, "seed": seed,
        "data": data, "before": before, "after": after,
    });
    fs::write(out.join("recipe.json"), serde_json::to_vec_pretty(&recipe)?)?;
    println!("{recipe}");
    Ok(())
}

/// Rebuilds the side-to-move-relative board, so the side to move is always White.
fn position(board: ChessBoard) -> Result<Position> {
    let mut squares = [' '; 64];
    for (piece, square) in board {
        let kind = b"PNBRQK"[usize::from(piece & 7)] as char;
        squares[usize::from(square)] = if piece & 8 == 0 {
            kind
        } else {
            kind.to_ascii_lowercase()
        };
    }
    let ranks: Vec<String> = squares
        .rchunks(8)
        .map(|rank| {
            let mut text = String::new();
            let mut empty = 0;
            for &piece in rank {
                if piece == ' ' {
                    empty += 1;
                    continue;
                }
                if empty > 0 {
                    text += &std::mem::take(&mut empty).to_string();
                }
                text.push(piece);
            }
            if empty > 0 {
                text += &empty.to_string();
            }
            text
        })
        .collect();
    Ok(Position::from_fen(&format!("{} w - - 0 1", ranks.join("/")))?.0)
}

fn boards(path: &Path) -> Result<Vec<ChessBoard>> {
    let count = records(path)?.len();
    if count == 0 {
        return Err(format!("{} has no positions", path.display()).into());
    }
    let mut boards = Vec::with_capacity(count);
    DataLoader::new(path, 1)?.map_positions(|board| boards.push(*board));
    Ok(boards)
}

#[derive(Default)]
struct Coverage {
    positions: usize,
    placements: HashSet<u64>,
    kings: HashSet<(u8, u8)>,
    results: [usize; 3],
    extreme: usize,
}

/// Shows whether each output bucket has enough varied positions behind it.
fn coverage(data: &[String]) -> Result<()> {
    let mut buckets: [Coverage; BUCKETS] = Default::default();
    for path in data {
        for board in boards(Path::new(path))? {
            let bucket = &mut buckets[usize::from(PieceBuckets.bucket(&board))];
            let mut hash = DefaultHasher::new();
            for piece in board {
                piece.hash(&mut hash);
            }
            bucket.positions += 1;
            bucket.placements.insert(hash.finish());
            bucket.kings.insert((board.our_ksq(), board.opp_ksq()));
            bucket.results[usize::from(board.result)] += 1;
            bucket.extreme += usize::from(board.score.unsigned_abs() >= 1000);
        }
    }
    let total: usize = buckets.iter().map(|bucket| bucket.positions).sum();
    println!(
        "bucket\tpieces\tpositions\tshare_pct\tdistinct_pct\tking_pairs\tloss_pct\tdraw_pct\twin_pct\textreme_pct"
    );
    for (i, bucket) in buckets.iter().enumerate() {
        let pieces: Vec<usize> = (2..=32).filter(|&n| piece_bucket(n) == i).collect();
        let share = |n: usize| 100.0 * n as f64 / bucket.positions.max(1) as f64;
        let [loss, draw, win] = bucket.results.map(share);
        println!(
            "{i}\t{}-{}\t{}\t{:.1}\t{:.1}\t{}\t{loss:.1}\t{draw:.1}\t{win:.1}\t{:.1}",
            pieces[0],
            pieces[pieces.len() - 1],
            bucket.positions,
            100.0 * bucket.positions as f64 / total as f64,
            share(bucket.placements.len()),
            bucket.kings.len(),
            share(bucket.extreme),
        );
    }
    Ok(())
}

/// Squared errors against the outcome, the search score and their average.
#[derive(Clone, Copy, Default)]
struct Errors {
    count: usize,
    sums: [f64; 3],
}

impl Errors {
    fn mean(&self) -> [f64; 3] {
        self.sums.map(|sum| sum / self.count.max(1) as f64)
    }
}

fn loss(data: &Path, nets: &[String]) -> Result<()> {
    let boards = boards(data)?;
    let positions = boards
        .iter()
        .map(|&board| position(board))
        .collect::<Result<Vec<_>>>()?;
    let sigmoid = |cp: f32| 1.0 / (1.0 + (-cp / SCALE as f32).exp());
    println!("network\tpositions\toutcome_mse\tscore_mse\tblend_mse\tblend_mse_by_bucket");
    for path in nets {
        let net = Network::decode(&fs::read(path)?)?;
        let mut errors = [Errors::default(); BUCKETS + 1];
        for (board, pos) in boards.iter().zip(&positions) {
            let raw = Accumulators::new(&net, pos).evaluate(0, pos);
            let guess = sigmoid(raw as f32 * 100.0 / PieceType::Pawn.value() as f32);
            let outcome = f32::from(board.result) / 2.0;
            let score = sigmoid(f32::from(board.score));
            let targets = [outcome, score, (outcome + score) / 2.0];
            for i in [usize::from(PieceBuckets.bucket(board)), BUCKETS] {
                errors[i].count += 1;
                for (sum, target) in errors[i].sums.iter_mut().zip(targets) {
                    *sum += f64::from((guess - target).powi(2));
                }
            }
        }
        let [outcome, score, blend] = errors[BUCKETS].mean();
        let split: Vec<_> = errors[..BUCKETS]
            .iter()
            .map(|bucket| format!("{:.5}", bucket.mean()[2]))
            .collect();
        println!(
            "{path}\t{}\t{outcome:.6}\t{score:.6}\t{blend:.6}\t{}",
            boards.len(),
            split.join(" ")
        );
    }
    Ok(())
}

fn duel(
    nets: [&Path; 2],
    out: &Path,
    fast: &Path,
    pairs: usize,
    seed: u64,
    sprt: Option<usize>,
    concurrency: usize,
) -> Result<()> {
    fs::create_dir(out)?;
    let book = out.join("openings.epd");
    play::openings(&book, pairs, &mut StdRng::seed_from_u64(seed))?;
    let report = matches::run(out, fast, nets[0], nets[1], pairs, sprt, concurrency)?;
    let margin = Margin::of(&report);
    let summary = json!({
        "a": series::digest(nets[0])?, "b": series::digest(nets[1])?,
        "clock": matches::CLOCK, "pairs": pairs, "seed": seed,
        "a_score_pct": 100.0 * margin.score, "elo": margin.elo[1],
        "elo_low": margin.elo[0], "elo_high": margin.elo[2], "match": report,
        "openings": series::digest(&book)?,
        "executable": series::digest(&std::env::current_exe()?)?,
        "fastchess": series::digest(fast)?,
    });
    fs::write(
        out.join("comparison.json"),
        serde_json::to_vec_pretty(&summary)?,
    )?;
    println!("{summary}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rebuilt_boards_put_the_side_to_move_first() {
        for (fen, expected) in [
            (
                "r3k3/pp6/8/3N4/8/8/PPP5/4K2R w - - 0 1",
                "r3k3/pp6/8/3N4/8/8/PPP5/4K2R w - - 0 1",
            ),
            (
                "r3k3/pp6/8/3N4/8/8/PPP5/4K2R b - - 0 1",
                "4k2r/ppp5/8/8/3n4/8/PP6/R3K3 w - - 0 1",
            ),
        ] {
            let board: ChessBoard = format!("{fen} | 40 | 1.0").parse().unwrap();
            let rebuilt = position(board).unwrap();
            let (wanted, _) = Position::from_fen(expected).unwrap();
            for colour in requin::types::Colour::ALL {
                assert_eq!(rebuilt.colour(colour).0, wanted.colour(colour).0);
            }
            for kind in PieceType::ALL {
                assert_eq!(rebuilt.kind(kind).0, wanted.kind(kind).0);
            }
        }
    }
}
