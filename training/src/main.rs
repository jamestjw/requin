mod fit;
mod play;

use std::error::Error;
use std::fs;
use std::path::Path;

use bullet_lib::game::formats::bulletformat::{BulletFormat, ChessBoard};
use rand::{Rng, SeedableRng, rngs::StdRng, seq::SliceRandom};
use requin::nnue::Network;
use requin::types::MAX_PLY;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const WIDTH: usize = 128;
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

fn material() -> Vec<u8> {
    const MAX_COPIES: usize = 10;
    let mut weights = vec![0i16; (768 + 1 + 2) * WIDTH];
    for (piece, cp) in [100, 320, 330, 500, 900].into_iter().enumerate() {
        let value = (cp * QB / SCALE) as i16;
        for threshold in 1..=MAX_COPIES {
            let neuron = piece * MAX_COPIES + threshold - 1;
            for square in 0..64 {
                weights[(piece * 64 + square) * WIDTH + neuron] = QA;
            }
            weights[768 * WIDTH + neuron] = (1 - threshold as i16) * QA;
            weights[769 * WIDTH + neuron] = value;
            weights[770 * WIDTH + neuron] = -value;
        }
    }
    let mut body: Vec<_> = weights.into_iter().flat_map(i16::to_le_bytes).collect();
    body.extend(0i32.to_le_bytes());
    encode(&body)
}

const USAGE: &str = "Usage: requin-training NEW_DIRECTORY GENERATIONS GAMES DEPTH EPOCHS SEED";

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [out, rounds, games, depth, epochs, seed] = args.as_slice() else {
        return Err(USAGE.into());
    };
    let rounds: usize = rounds.parse()?;
    let games: usize = games.parse()?;
    let depth: i32 = depth.parse()?;
    let epochs: usize = epochs.parse()?;
    let seed: u64 = seed.parse()?;
    if rounds == 0 || games == 0 || !(1..=MAX_PLY as i32).contains(&depth) || epochs == 0 {
        return Err(USAGE.into());
    }

    let out = Path::new(out);
    fs::create_dir(out)?;
    let mut actor = out.join("material.nnue");
    fs::write(&actor, material())?;
    let mut rng = StdRng::seed_from_u64(seed);
    for generation in 1..=rounds {
        let dir = out.join(format!("g{generation}"));
        fs::create_dir(&dir)?;
        let teacher = Network::decode(&fs::read(&actor)?)?;
        let mut data = Vec::new();
        let mut results = [0usize; 4];
        for _ in 0..games {
            let game = play::game(&teacher, depth, &mut rng);
            let index = match game.outcome {
                Some(1.0) => 0,
                Some(0.5) => 1,
                Some(_) => 2,
                None => 3,
            };
            results[index] += 1;
            data.extend(game.positions);
        }
        if data.is_empty() {
            return Err("no usable positions from completed games. Increase the game count".into());
        }
        data.shuffle(&mut rng);
        fs::write(dir.join("train.bin"), ChessBoard::as_bytes_slice(&data))?;
        let positions = data.len();
        drop(data);
        let init_seed = rng.random();
        let summary = format!(
            "generation={generation} seed={seed} init_seed={init_seed} depth={depth} epochs={epochs}\n\
             actor={} games={games} white_draw_black_capped={results:?} positions={positions}\n",
            teacher.fingerprint()
        );
        print!("{summary}");
        let (bytes, student) = fit::train(&dir, positions, epochs, init_seed)?;
        actor = dir.join("network.nnue");
        fs::write(dir.join("network.tmp"), bytes)?;
        fs::rename(dir.join("network.tmp"), &actor)?;
        let summary = format!("{summary}student={}\n", student.fingerprint());
        fs::write(dir.join("summary.txt"), summary)?;
        println!("{} {}", actor.display(), student.fingerprint());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use requin::{nnue::Accumulators, position::Position, types::PieceType};

    #[test]
    fn material_counts_duplicates_from_either_side() {
        let net = Network::decode(&material()).unwrap();
        for (side, sign) in [("w", 1), ("b", -1)] {
            let fen = format!("4k3/8/8/8/8/8/PP6/4K3 {side} - - 0 1");
            let (pos, _) = Position::from_fen(&fen).unwrap();
            let score = Accumulators::new(&net, &pos).evaluate(0, &pos);
            assert_eq!(score, sign * 2 * PieceType::Pawn.value());
        }
    }
}
