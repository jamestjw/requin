//! Recipe experiments that run beside a series and never promote a network.

use std::{fs, mem::offset_of, path::Path};

use bullet_lib::game::formats::bulletformat::{BulletFormat, ChessBoard, DataLoader};
use rand::{Rng, SeedableRng, rngs::StdRng, seq::SliceRandom};
use requin::{
    nnue::{Accumulators, Network},
    position::Position,
    types::PieceType,
};
use serde_json::json;

use crate::{Result, SCALE, fit, matches, play, ratings::Margin, series};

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
            epochs.parse()?,
            rate.parse()?,
            outcome.parse()?,
            keep.parse()?,
            seed.parse()?,
            data,
        ),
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
    epochs: usize,
    rate: f32,
    outcome_weight: f32,
    keep: f64,
    seed: u64,
    data: &[String],
) -> Result<()> {
    if epochs == 0
        || rate <= 0.0
        || !(0.0..=1.0).contains(&outcome_weight)
        || !(0.0..=1.0).contains(&keep)
    {
        return Err(crate::USAGE.into());
    }
    let parent = match parent.to_str() {
        Some("new") => None,
        _ => Some(fs::read(parent)?),
    };
    let actor = match &parent {
        Some(bytes) if bytes.len() == crate::zero().len() => {
            Some(Network::decode(bytes)?.fingerprint().to_owned())
        }
        Some(_) => return Err("the parent and trainer widths differ".into()),
        None => None,
    };
    let mut rng = StdRng::seed_from_u64(seed);
    let mut bytes = Vec::new();
    for path in data {
        bytes.extend(records(Path::new(path))?.into_flattened());
    }
    let before = bytes.len() / RECORD;
    let mut bytes = thin(&bytes, keep, &mut rng)?;
    let (rows, _) = bytes.as_chunks_mut::<RECORD>();
    rows.shuffle(&mut rng);
    fs::create_dir(out)?;
    fs::write(out.join("train.bin"), rows.as_flattened())?;
    let probes = play::openings(&out.join("probes.epd"), 1, &mut rng)?;
    let (weights, net) = fit::train(
        out,
        rows.len(),
        epochs,
        rng.random(),
        parent.as_deref(),
        outcome_weight,
        rate,
        &probes,
    )?;
    fs::write(out.join("candidate.nnue"), weights)?;
    let recipe = json!({
        "parent": actor, "width": crate::WIDTH, "candidate": net.fingerprint(), "epochs": epochs, "rate": rate,
        "outcome_weight": outcome_weight, "extreme_keep": keep, "seed": seed,
        "data": data, "before": before, "after": rows.len(),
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

fn loss(data: &Path, nets: &[String]) -> Result<()> {
    let count = records(data)?.len();
    if count == 0 {
        return Err("no validation positions".into());
    }
    let mut boards: Vec<ChessBoard> = Vec::with_capacity(count);
    DataLoader::new(data, 1)?.map_positions(|board| boards.push(*board));
    let positions = boards
        .iter()
        .map(|&board| position(board))
        .collect::<Result<Vec<_>>>()?;
    let sigmoid = |cp: f32| 1.0 / (1.0 + (-cp / SCALE as f32).exp());
    println!("network\tpositions\toutcome_mse\tscore_mse\tblend_mse");
    for path in nets {
        let net = Network::decode(&fs::read(path)?)?;
        let mut sums = [0.0f64; 3];
        for (board, pos) in boards.iter().zip(&positions) {
            let raw = Accumulators::new(&net, pos).evaluate(0, pos);
            let guess = sigmoid(raw as f32 * 100.0 / PieceType::Pawn.value() as f32);
            let outcome = f32::from(board.result) / 2.0;
            let score = sigmoid(f32::from(board.score));
            for (sum, target) in sums
                .iter_mut()
                .zip([outcome, score, (outcome + score) / 2.0])
            {
                *sum += f64::from((guess - target).powi(2));
            }
        }
        let [outcome, score, blend] = sums.map(|sum| sum / count as f64);
        println!("{path}\t{count}\t{outcome:.6}\t{score:.6}\t{blend:.6}");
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
