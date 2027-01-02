use std::{fs, path::Path};

use bullet_lib::{
    acyclib::graph::{like::GraphLike, save::GraphWeights},
    game::{
        formats::bulletformat::ChessBoard,
        inputs::{Chess768, SparseInputType},
        outputs::OutputBuckets,
    },
    nn::{Affine, InitSettings, Shape, optimiser},
    trainer::{
        save::SavedFormat,
        schedule::{TrainingSchedule, TrainingSteps, lr, wdl},
        settings::LocalSettings,
    },
    value::{ValueTrainer, ValueTrainerBuilder, loader::DirectSequentialDataLoader},
};
use rand::{Rng, SeedableRng, rngs::StdRng};
use requin::{
    nnue::{Accumulators, Network},
    position::Position,
    types::PieceType,
};

use crate::{BUCKETS, HEADER, QA, QB, Result, SCALE, WIDTH, encode, play::RANDOM_MOVES_LEFT};

const INPUT_WEIGHTS: &str = "l0w";
const INPUT_BIAS: &str = "l0b";
const OUTPUT_WEIGHTS: &str = "l1w";
const OUTPUT_BIAS: &str = "l1b";

const INPUT_RADIUS: f32 = 0.08;
const INPUT_BIAS_START: f32 = 0.1;

pub fn default_rate(warm: bool) -> f32 {
    if warm { 0.0005 } else { 0.001 }
}

/// Matches the engine's choice of output weights for an `OXNNUE03` network.
#[derive(Clone, Copy, Default)]
pub struct PieceBuckets;

pub fn piece_bucket(pieces: usize) -> usize {
    pieces.saturating_sub(6) * BUCKETS / 27
}

impl OutputBuckets<ChessBoard> for PieceBuckets {
    const BUCKETS: usize = BUCKETS;

    fn bucket(&self, board: &ChessBoard) -> u8 {
        piece_bucket(board.occ().count_ones() as usize) as u8
    }
}

type Trainer = ValueTrainer<optimiser::AdamWOptimiser, Chess768, PieceBuckets>;

#[derive(Clone, Copy, Debug)]
pub struct Settings {
    pub epochs: usize,
    pub rate: f32,
    pub outcome_weight: f32,
    /// Use the search score alone where a random move was still to come.
    pub clean_outcomes: bool,
}

fn blend_clean(board: &ChessBoard, weight: f32) -> f32 {
    if board.extra[RANDOM_MOVES_LEFT] == 0 {
        weight
    } else {
        0.0
    }
}

pub fn train(
    dir: &Path,
    positions: usize,
    settings: Settings,
    seed: u64,
    parent: Option<&[u8]>,
    probes: &[String],
) -> Result<(Vec<u8>, Network)> {
    let Settings {
        epochs,
        rate,
        outcome_weight,
        clean_outcomes,
    } = settings;
    let data = dir.join("train.bin");
    let checkpoints = dir.join("checkpoints");
    fs::create_dir_all(&checkpoints)?;
    let data = data.to_str().ok_or("Bullet requires a UTF-8 data path")?;
    let checkpoints = checkpoints
        .to_str()
        .ok_or("Bullet requires a UTF-8 checkpoint path")?;

    let format = [
        SavedFormat::id(INPUT_WEIGHTS).round().quantise::<i16>(QA),
        SavedFormat::id(INPUT_BIAS).round().quantise::<i16>(QA),
        SavedFormat::id(OUTPUT_WEIGHTS)
            .round()
            .quantise::<i16>(QB as i16)
            .transpose(),
        SavedFormat::id(OUTPUT_BIAS)
            .round()
            .quantise::<i32>(i32::from(QA) * QB),
    ];
    let mut trainer = ValueTrainerBuilder::default()
        .dual_perspective()
        .inputs(Chess768)
        .output_buckets(PieceBuckets)
        .optimiser(optimiser::AdamW)
        .use_threads(1)
        .wdl_adjust_function(if clean_outcomes {
            blend_clean
        } else {
            |_, weight| weight
        })
        .save_format(&format)
        .loss_fn(|output, target| output.sigmoid().squared_error(target))
        .build(|builder, stm, ntm, buckets| {
            let input = Affine {
                weights: builder.new_weights(
                    INPUT_WEIGHTS,
                    Shape::new(WIDTH, Chess768.num_inputs()),
                    InitSettings::Zeroed,
                ),
                bias: builder.new_weights(INPUT_BIAS, Shape::new(WIDTH, 1), InitSettings::Zeroed),
            };
            let output = Affine {
                weights: builder.new_weights(
                    OUTPUT_WEIGHTS,
                    Shape::new(BUCKETS, 2 * WIDTH),
                    InitSettings::Zeroed,
                ),
                bias: builder.new_weights(
                    OUTPUT_BIAS,
                    Shape::new(BUCKETS, 1),
                    InitSettings::Zeroed,
                ),
            };
            output
                .forward(
                    input
                        .forward(stm)
                        .screlu()
                        .concat(input.forward(ntm).screlu()),
                )
                .select(buckets)
        });
    initialise(&mut trainer, seed, parent)?;

    let batch_size = positions.div_ceil(32).clamp(32, 4096).min(positions);
    let schedule = TrainingSchedule {
        net_id: "student".into(),
        eval_scale: SCALE as f32,
        steps: TrainingSteps {
            batch_size,
            batches_per_superbatch: positions.div_ceil(batch_size),
            start_superbatch: 1,
            end_superbatch: epochs,
        },
        wdl_scheduler: wdl::ConstantWDL {
            value: outcome_weight,
        },
        lr_scheduler: lr::DropLR {
            start: rate,
            gamma: 0.2,
            drop: epochs.div_ceil(2),
        },
        save_rate: (epochs / 5).max(1),
    };
    let settings = LocalSettings {
        threads: 1,
        test_set: None,
        output_directory: checkpoints,
        batch_queue_size: 32,
    };
    trainer.run(
        &schedule,
        &settings,
        &DirectSequentialDataLoader::new(&[data]),
    );

    let weights = GraphWeights::from(trainer.optimiser.graph.primary());
    let mut body = Vec::new();
    for tensor in format {
        body.extend(tensor.write_to_byte_buffer(&weights)?);
    }
    let bytes = encode(b"OXNNUE03", &body);
    let net = Network::decode(&bytes)?;
    verify_parity(&mut trainer, &net, probes)?;
    Ok((bytes, net))
}

/// Tensors of a saved network in Bullet's layout. A network with one output set starts
/// every bucket from that set.
fn load(bytes: &[u8]) -> Result<[Vec<f32>; 4]> {
    let buckets = match bytes.get(..8) {
        Some(b"OXNNUE02") => 1,
        Some(b"OXNNUE03") => BUCKETS,
        _ => return Err("unsupported parent network".into()),
    };
    let body = &bytes[HEADER..];
    let inputs = 768 * WIDTH;
    if body.len() != 2 * (inputs + WIDTH + 2 * WIDTH * buckets) + 4 * buckets {
        return Err("the parent and trainer widths differ".into());
    }
    let (weights, biases) = body.split_at(body.len() - 4 * buckets);
    let weights: Vec<f32> = weights
        .chunks_exact(2)
        .map(|v| f32::from(i16::from_le_bytes([v[0], v[1]])))
        .collect();
    let scaled = |values: &[f32], scale: f32| values.iter().map(|v| v / scale).collect();
    let (hidden, output) = weights.split_at(inputs + WIDTH);
    let row = |bucket: usize| bucket % buckets;
    Ok([
        scaled(&hidden[..inputs], f32::from(QA)),
        scaled(&hidden[inputs..], f32::from(QA)),
        (0..2 * WIDTH)
            .flat_map(|column| (0..BUCKETS).map(move |b| row(b) * 2 * WIDTH + column))
            .map(|i| output[i] / QB as f32)
            .collect(),
        (0..BUCKETS)
            .map(|b| {
                let at = 4 * row(b);
                let bias = i32::from_le_bytes(biases[at..at + 4].try_into().unwrap());
                bias as f32 / (i32::from(QA) * QB) as f32
            })
            .collect(),
    ])
}

/// Multiplies every evaluation by `factor`, which has the same effect on search as
/// dividing its centipawn margins by it.
pub fn scale_output(bytes: &[u8], factor: f64) -> Result<Vec<u8>> {
    let split = HEADER + 2 * (768 + 1) * WIDTH;
    if load(bytes).is_err() || !(0.1..=10.0).contains(&factor) {
        return Err("expected a network of this width and a factor from 0.1 to 10".into());
    }
    let buckets = (bytes.len() - split) / (4 * WIDTH + 4);
    let (head, output) = bytes.split_at(split);
    let (weights, biases) = output.split_at(4 * WIDTH * buckets);
    let mut scaled = head.to_vec();
    for pair in weights.chunks_exact(2) {
        let weight = (f64::from(i16::from_le_bytes([pair[0], pair[1]])) * factor).round();
        if weight.abs() > f64::from(i16::MAX) {
            return Err("a scaled weight does not fit".into());
        }
        scaled.extend((weight as i16).to_le_bytes());
    }
    for bias in biases.as_chunks::<4>().0 {
        let bias = f64::from(i32::from_le_bytes(*bias)) * factor;
        scaled.extend((bias.round() as i32).to_le_bytes());
    }
    Ok(scaled)
}

/// Adds hidden units until a narrower network has this build's width. The new units start
/// with random input weights and no say in the output, so every evaluation stays the same.
pub fn widen(bytes: &[u8], seed: u64) -> Result<Vec<u8>> {
    Network::decode(bytes)?;
    let field = |at: usize| i32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
    let old = field(12) as usize;
    if old >= WIDTH || field(16) != i32::from(QA) {
        return Err("expected a narrower network from this trainer".into());
    }
    let mut rng = StdRng::seed_from_u64(seed);
    let radius = (INPUT_RADIUS * f32::from(QA)) as i16;
    let (inputs, rest) = bytes[HEADER..].split_at(2 * 768 * old);
    let (bias, outputs) = rest.split_at(2 * old);
    let buckets = outputs.len() / (4 * old + 4);
    let (outputs, output_bias) = outputs.split_at(4 * old * buckets);

    let mut body = Vec::new();
    for row in inputs.chunks_exact(2 * old) {
        body.extend(row);
        for _ in old..WIDTH {
            body.extend(rng.random_range(-radius..=radius).to_le_bytes());
        }
    }
    body.extend(bias);
    for _ in old..WIDTH {
        body.extend(((INPUT_BIAS_START * f32::from(QA)) as i16).to_le_bytes());
    }
    for side in outputs.chunks_exact(2 * old) {
        body.extend(side);
        body.resize(body.len() + 2 * (WIDTH - old), 0);
    }
    body.extend(output_bias);
    let version = bytes[..8].try_into().unwrap();
    let wide = encode(version, &body);
    Network::decode(&wide)?;
    Ok(wide)
}

fn initialise(trainer: &mut Trainer, seed: u64, parent: Option<&[u8]>) -> Result<()> {
    let mut rng = StdRng::seed_from_u64(seed);
    let mut saved = parent.map(load).transpose()?.map(IntoIterator::into_iter);
    for (id, centre, radius) in [
        (INPUT_WEIGHTS, 0.0, INPUT_RADIUS),
        (INPUT_BIAS, INPUT_BIAS_START, 0.0),
        (OUTPUT_WEIGHTS, 0.0, 0.1),
        (OUTPUT_BIAS, 0.0, 0.0),
    ] {
        let tensor = trainer.optimiser.graph.get_weights(id);
        let len = tensor.single_size();
        let values: Vec<f32> = if let Some(saved) = &mut saved {
            saved.next().expect("a network has four tensors")
        } else if radius == 0.0 {
            vec![centre; len]
        } else if id == OUTPUT_WEIGHTS {
            // Identical buckets at the start, so they only part where the data differs.
            let one: Vec<f32> = (0..len / BUCKETS)
                .map(|_| rng.random_range(centre - radius..centre + radius))
                .collect();
            one.into_iter()
                .flat_map(|v| std::iter::repeat_n(v, BUCKETS))
                .collect()
        } else {
            (0..len)
                .map(|_| rng.random_range(centre - radius..centre + radius))
                .collect()
        };
        tensor
            .dense_mut()
            .load_from_slice(None, &values)
            .map_err(|err| format!("initialising Bullet tensor {id}: {err:?}"))?;
    }

    // The default AdamW clip can exceed Requin's i16 bound across 32 pieces plus bias.
    for id in [INPUT_WEIGHTS, INPUT_BIAS] {
        trainer.optimiser.set_params_for_weight(
            id,
            optimiser::AdamWParams {
                min_weight: -1.9,
                max_weight: 1.9,
                ..Default::default()
            },
        );
    }
    Ok(())
}

fn verify_parity(trainer: &mut Trainer, net: &Network, probes: &[String]) -> Result<()> {
    for fen in probes {
        let (pos, _) = Position::from_fen(fen)?;
        let expected = trainer.eval(fen) * SCALE as f32;
        let internal = Accumulators::new(net, &pos).evaluate(0, &pos);
        let actual = internal as f32 * 100.0 / PieceType::Pawn.value() as f32;
        if !expected.is_finite() || (actual - expected).abs() > 10.0 {
            return Err(format!(
                "NNUE parity failed for {fen}. Bullet {expected:.2} cp, Requin {actual:.2} cp"
            )
            .into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scaling_changes_scores_by_the_factor() {
        let mut body = vec![0; 2 * WIDTH * (768 + 1 + 2 * BUCKETS)];
        for _ in 0..BUCKETS {
            body.extend((i32::from(QA) * QB / 2).to_le_bytes());
        }
        let bytes = encode(b"OXNNUE03", &body);
        let (pos, _) = Position::from_fen("4k3/8/8/8/8/8/8/4K3 w - - 0 1").unwrap();
        let score = |bytes: &[u8]| {
            let net = Network::decode(bytes).unwrap();
            let score = Accumulators::new(&net, &pos).evaluate(0, &pos);
            score as f64
        };
        let ratio = score(&scale_output(&bytes, 1.5).unwrap()) / score(&bytes);
        assert!((ratio - 1.5).abs() < 0.02);
        assert_eq!(scale_output(&bytes, 1.0).unwrap(), bytes);
    }

    #[test]
    fn widening_keeps_every_evaluation() {
        let mut rng = StdRng::seed_from_u64(7);
        let old = WIDTH / 2;
        let mut body = Vec::new();
        for _ in 0..old * (768 + 1 + 2 * BUCKETS) {
            body.extend(rng.random_range(-200i16..=200).to_le_bytes());
        }
        for _ in 0..BUCKETS {
            body.extend(rng.random_range(-100_000i32..=100_000).to_le_bytes());
        }
        let mut narrow = encode(b"OXNNUE03", &body);
        narrow[12..16].copy_from_slice(&(old as i32).to_le_bytes());
        let Ok(before) = Network::decode(&narrow) else {
            assert_eq!(old, 16, "the engine reads every width from 32");
            return;
        };
        let wide = widen(&narrow, 1).unwrap();
        let after = Network::decode(&wide).unwrap();
        for fen in [
            "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
            "r3k3/pp6/8/3N4/8/8/PPP5/4K2R b - - 0 1",
            "4k3/8/8/8/8/8/4P3/4K3 w - - 0 1",
        ] {
            let (pos, _) = Position::from_fen(fen).unwrap();
            let score = |net: &Network| Accumulators::new(net, &pos).evaluate(0, &pos);
            assert_eq!(score(&before), score(&after), "{fen}");
        }
        assert!(widen(&wide, 1).is_err());
    }

    #[test]
    fn buckets_agree_with_the_engine() {
        // Each bucket answers with a different constant, through its bias alone.
        let mut body = vec![0; 2 * WIDTH * (768 + 1 + 2 * BUCKETS)];
        for bucket in 0..BUCKETS as i32 {
            body.extend(((bucket + 1) * i32::from(QA) * QB / 10).to_le_bytes());
        }
        let net = Network::decode(&encode(b"OXNNUE03", &body)).unwrap();
        for pawns in 0..=30usize {
            let mut squares = ["........"; 8].map(|row| row.as_bytes().to_vec());
            squares[0][4] = b'k';
            squares[7][4] = b'K';
            for pawn in 0..pawns {
                squares[1 + pawn / 8][pawn % 8] = b'n';
            }
            let fen: Vec<String> = squares
                .iter()
                .map(|row| {
                    row.iter()
                        .map(|&c| match c {
                            b'.' => '1',
                            c => c as char,
                        })
                        .collect()
                })
                .collect();
            let fen = format!("{} w - - 0 1", fen.join("/"));
            let board: ChessBoard = format!("{fen} | 0 | 0.5").parse().unwrap();
            let Ok((pos, _)) = Position::from_fen(&fen) else {
                continue;
            };
            let raw = Accumulators::new(&net, &pos).evaluate(0, &pos);
            let cp = raw as f32 * 100.0 / PieceType::Pawn.value() as f32;
            let bucket = (cp / 20.0).round() as u8 - 1;
            assert_eq!(bucket, PieceBuckets.bucket(&board), "{pawns} extra pieces");
        }
    }
}
