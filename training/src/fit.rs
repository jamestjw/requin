use std::{fs, path::Path};

use bullet_lib::{
    acyclib::graph::{like::GraphLike, save::GraphWeights},
    game::inputs::{Chess768, SparseInputType},
    nn::{Affine, InitSettings, Shape, optimiser},
    trainer::{
        save::SavedFormat,
        schedule::{TrainingSchedule, TrainingSteps, lr, wdl},
        settings::LocalSettings,
    },
    value::{
        NoOutputBuckets, ValueTrainer, ValueTrainerBuilder, loader::DirectSequentialDataLoader,
    },
};
use rand::{Rng, SeedableRng, rngs::StdRng};
use requin::{
    nnue::{Accumulators, Network},
    position::Position,
    types::PieceType,
};

use crate::{QA, QB, Result, SCALE, WIDTH, encode};

const INPUT_WEIGHTS: &str = "l0w";
const INPUT_BIAS: &str = "l0b";
const OUTPUT_WEIGHTS: &str = "l1w";
const OUTPUT_BIAS: &str = "l1b";

type Trainer = ValueTrainer<optimiser::AdamWOptimiser, Chess768, NoOutputBuckets>;

pub fn train(dir: &Path, positions: usize, epochs: usize, seed: u64) -> Result<(Vec<u8>, Network)> {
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
            .quantise::<i16>(QB as i16),
        SavedFormat::id(OUTPUT_BIAS)
            .round()
            .quantise::<i32>(i32::from(QA) * QB),
    ];
    let mut trainer = ValueTrainerBuilder::default()
        .dual_perspective()
        .inputs(Chess768)
        .optimiser(optimiser::AdamW)
        .use_threads(1)
        .save_format(&format)
        .loss_fn(|output, target| output.sigmoid().squared_error(target))
        .build(|builder, stm, ntm| {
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
                    Shape::new(1, 2 * WIDTH),
                    InitSettings::Zeroed,
                ),
                bias: builder.new_weights(OUTPUT_BIAS, Shape::new(1, 1), InitSettings::Zeroed),
            };
            output.forward(
                input
                    .forward(stm)
                    .screlu()
                    .concat(input.forward(ntm).screlu()),
            )
        });
    initialise(&mut trainer, seed)?;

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
        wdl_scheduler: wdl::ConstantWDL { value: 0.5 },
        lr_scheduler: lr::DropLR {
            start: 0.001,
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
    let bytes = encode(&body);
    let net = Network::decode(&bytes)?;
    verify_parity(&mut trainer, &net)?;
    Ok((bytes, net))
}

fn initialise(trainer: &mut Trainer, seed: u64) -> Result<()> {
    let mut rng = StdRng::seed_from_u64(seed);
    for (id, centre, radius) in [
        (INPUT_WEIGHTS, 0.0, 0.08),
        (INPUT_BIAS, 0.1, 0.0),
        (OUTPUT_WEIGHTS, 0.0, 0.1),
        (OUTPUT_BIAS, 0.0, 0.0),
    ] {
        let tensor = trainer.optimiser.graph.get_weights(id);
        let len = tensor.single_size();
        let values: Vec<f32> = if radius == 0.0 {
            vec![centre; len]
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

fn verify_parity(trainer: &mut Trainer, net: &Network) -> Result<()> {
    for board in [
        "r1bqkbnr/pppp1ppp/2n5/4p3/4P3/5N2/PPPP1PPP/RNBQKB1R",
        "8/5pk1/1r3p1p/3P4/8/4B1P1/5P1P/2R3K1",
    ] {
        for side in ["w", "b"] {
            let fen = format!("{board} {side} - - 0 1");
            let (pos, _) = Position::from_fen(&fen)?;
            let expected = trainer.eval(&fen) * SCALE as f32;
            let internal = Accumulators::new(net, &pos).evaluate(0, &pos);
            let actual = internal as f32 * 100.0 / PieceType::Pawn.value() as f32;
            if !expected.is_finite() || (actual - expected).abs() > 10.0 {
                return Err(format!(
                    "NNUE parity failed for {fen}. Bullet {expected:.2} cp, Requin {actual:.2} cp"
                )
                .into());
            }
        }
    }
    Ok(())
}
