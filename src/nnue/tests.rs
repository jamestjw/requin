use super::*;
use crate::movegen;
use crate::testing::{Random, after, load};

struct Fixture {
    magic: &'static [u8; 8],
    buckets: usize,
    width: usize,
    scale: i32,
    input: fn(usize, usize) -> i16,
    hidden_bias: fn(usize) -> i16,
    output_weight: fn(usize, usize) -> i16,
    output_bias: fn(i32) -> i32,
}

const BLANK: Fixture = Fixture {
    magic: b"OXNNUE02",
    buckets: 1,
    width: 128,
    scale: 1024,
    input: |_, _| 0,
    hidden_bias: |_| 0,
    output_weight: |_, _| 0,
    output_bias: |_| 0,
};

impl Fixture {
    fn bytes(&self) -> Vec<u8> {
        let mut bytes = self.magic.to_vec();
        for field in [768, self.width as i32, self.scale, 4096, 200] {
            bytes.extend(field.to_le_bytes());
        }
        let inputs = (0..768).flat_map(|row| (0..self.width).map(move |i| (row, i)));
        let outputs = (0..self.buckets).flat_map(|row| (0..2 * self.width).map(move |i| (row, i)));
        let weights = inputs
            .map(|(row, i)| (self.input)(row, i))
            .chain((0..self.width).map(self.hidden_bias))
            .chain(outputs.map(|(bucket, i)| (self.output_weight)(bucket, i)));
        bytes.extend(weights.flat_map(i16::to_le_bytes));
        let biases = (0..self.buckets as i32).map(self.output_bias);
        bytes.extend(biases.flat_map(i32::to_le_bytes));
        bytes
    }

    fn network(&self) -> Network {
        Network::decode(&self.bytes()).unwrap()
    }

    fn error(&self) -> Option<&'static str> {
        Network::decode(&self.bytes()).err()
    }
}

fn sample(width: usize) -> Network {
    let value = |row: usize, i: usize| {
        let i = row * width + i;
        ((i * 11 + row * 37) % 101) as i16 - 50
    };
    let mut bytes = Fixture { width, ..BLANK }.bytes();
    let hidden_bias = (0..width).map(|i| value(768, i) + 500);
    let output = (0..2 * width).map(|i| value(769 + i / width, i % width) * 41);
    let weights = (0..768)
        .flat_map(|row| (0..width).map(move |i| value(row, i)))
        .chain(hidden_bias)
        .chain(output)
        .flat_map(i16::to_le_bytes);
    bytes.truncate(HEADER_BYTES);
    bytes.extend(weights);
    bytes.extend((-350_000i32).to_le_bytes());
    Network::decode(&bytes).unwrap()
}

fn root_centipawns(network: &Network, fen: &str) -> i64 {
    let pos = load(fen).0;
    Accumulators::new(network, &pos).centipawns(0, &pos)
}

#[test]
fn matches_the_integer_predictions_of_the_trainer() {
    for (width, white, black) in [(128, -180, -151), (256, -520, -161), (512, -1041, -1519)] {
        let network = sample(width);
        assert_eq!(
            root_centipawns(&network, "4k3/8/8/8/8/8/8/R3K3 w - - 0 1"),
            white
        );
        assert_eq!(
            root_centipawns(&network, "4k3/8/8/8/8/8/8/R3K3 b - - 0 1"),
            black
        );
    }
}

#[test]
fn dot_products_match_the_portable_version_at_the_extremes() {
    let mut random = Random(126);
    let extremes = [i16::MIN, -1, 0, 1, 31, 32, 1023, 1024, 1025, i16::MAX];
    for scale in [1, 512, 1024, 2048, 8192] {
        for lanes in [1, 4, 8, 16] {
            let mut lane = || Lane([0; LANE].map(|_| random.pick(&extremes).unwrap()));
            let sums: Vec<Lane> = (0..lanes).map(|_| lane()).collect();
            let weights: Vec<Lane> = (0..lanes).map(|_| lane()).collect();
            let all = |value| vec![Lane([value; LANE]); lanes];
            for (sums, weights) in [
                (sums, weights),
                (all(scale), all(i16::MIN)),
                (all(scale), all(i16::MAX)),
                (all(scale - 1), all(i16::MIN)),
            ] {
                assert_eq!(
                    screlu_dot(&sums, &weights, scale),
                    portable_screlu_dot(&sums, &weights, scale)
                );
            }
        }
    }
}

#[test]
fn malformed_networks_are_rejected() {
    let good = BLANK.bytes();
    assert!(Network::decode(&good).is_ok());
    assert!(Network::decode(b"OXNNUE02").is_err());
    assert!(Network::decode(&good[..good.len() - 1]).is_err());
    for (offset, field) in [(0, 0), (8, 767), (12, 0), (20, 4095), (24, 0)] {
        let mut bad = good.clone();
        bad[offset..offset + 4].copy_from_slice(&i32::to_le_bytes(field));
        assert!(Network::decode(&bad).is_err(), "offset {offset}");
    }
    for (scale, is_valid) in [
        (-1, false),
        (0, false),
        (1, true),
        (1023, false),
        (8192, true),
        (16384, false),
    ] {
        let error = Fixture { scale, ..BLANK }.error();
        assert_eq!(error.is_none(), is_valid, "scale {scale}");
    }
}

#[test]
fn the_accumulator_bound_counts_the_bias_and_the_32_largest_weights() {
    let edge = Fixture {
        input: |row, i| match (i, row) {
            (127, 736..) => -1000,
            (127, _) => 1,
            _ => 0,
        },
        hidden_bias: |_| -767,
        ..BLANK
    };
    assert_eq!(edge.error(), None);
    let beyond = Fixture {
        hidden_bias: |_| -768,
        ..edge
    };
    assert_eq!(beyond.error(), Some("unsafe NNUE accumulator range"));
}

#[test]
fn a_capture_switches_the_output() {
    let eight = Fixture {
        magic: b"OXNNUE03",
        buckets: 8,
        output_bias: |bucket| (bucket - 4) * 524_288,
        ..BLANK
    };
    let every_count = Fixture {
        magic: b"OXNNUE04",
        buckets: 27,
        width: 512,
        output_bias: |bucket| (bucket - 4) * 524_288,
        ..BLANK
    };
    const START: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
    const KINGS: &str = "4k3/8/8/8/8/8/8/4K3 w - - 0 1";
    for (fixture, fen, name, before, after_move, at_start, with_kings) in [
        (
            eight,
            "r3k3/5ppp/8/8/8/8/5PPP/R3K3 w - - 0 1",
            "a1a8",
            -75,
            -100,
            75,
            -100,
        ),
        (
            every_count,
            "r3k3/5ppp/8/8/8/8/4PPPP/R3K3 w - - 0 1",
            "a1a8",
            25,
            0,
            550,
            -100,
        ),
    ] {
        let network = fixture.network();
        assert_eq!(root_centipawns(&network, fen), before);
        let child = after(fen, name).0;
        let child = Accumulators::new(&network, &child).centipawns(0, &child);
        assert_eq!(child, after_move);
        assert_eq!(root_centipawns(&network, START), at_start);
        assert_eq!(root_centipawns(&network, KINGS), with_kings);
    }
}

fn assert_same_as_fresh(accumulators: &mut Accumulators, ply: usize, pos: &Position) {
    let network = accumulators.network;
    let size = 2 * network.lanes;
    let sums = |lanes: &[Lane]| -> Vec<i16> { lanes.iter().flat_map(|lane| lane.0).collect() };
    accumulators.evaluate(ply, pos);
    let fresh = Accumulators::new(network, pos);
    assert_eq!(
        sums(&accumulators.sums[ply * size..][..size]),
        sums(&fresh.sums[..size]),
        "{pos:?}"
    );
}

#[test]
fn lazy_sums_match_a_fresh_start_across_skipped_plies_and_siblings() {
    for width in [32, 64, 128, 256, 512] {
        check_lazy_sums(sample(width));
    }
}

fn check_lazy_sums(network: Network) {
    let mut random = Random(126);
    for (fen, plies) in [
        (crate::position::START_FEN, MAX_PLY),
        ("4k3/8/8/8/8/8/8/R3K2R w KQ - 0 1", 3),
        ("1r2k3/P7/8/8/8/8/8/4K3 w - - 0 1", 3),
        ("4k3/8/8/3pP3/8/8/8/4K3 w - d6 0 1", 3),
        ("4k3/8/8/8/8/8/8/5KR1 w G - 0 1", 3),
    ] {
        let (mut pos, mut line) = load(fen);
        let mut accumulators = Accumulators::new(&network, &pos);
        for ply in 1..=plies {
            let moves = movegen::legal(&pos);
            if ply % 3 == 1 {
                for &m in &moves {
                    let child = pos.play(m, &mut line);
                    accumulators.enter(ply, child.change());
                    assert_same_as_fresh(&mut accumulators, ply, &child);
                }
                if !pos.in_check() {
                    accumulators.enter(ply, None);
                    assert_same_as_fresh(&mut accumulators, ply, &pos.play_null(&mut line));
                }
            }
            let Some(m) = random.pick(&moves) else { break };
            let child = pos.play(m, &mut line);
            accumulators.enter(ply, child.change());
            pos = child;
        }
    }
}

#[test]
fn an_extreme_network_does_not_claim_a_mate() {
    let pos = load("4k3/8/8/8/8/8/8/4K3 w - - 0 1").0;
    for (output_bias, sign) in [
        ((|_| i32::MAX) as fn(i32) -> i32, 1),
        (|_| i32::MIN, -1),
        (|_| 307_200_000, 1),
    ] {
        let network = Fixture {
            scale: 1,
            output_bias,
            ..BLANK
        }
        .network();
        let score = Accumulators::new(&network, &pos).evaluate(0, &pos);
        assert_eq!(score, sign * (TB_WIN_IN_MAX_PLY - 1));
    }
}
