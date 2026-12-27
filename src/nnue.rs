use blake2::digest::consts::U32;
use blake2::{Blake2b, Digest};

use crate::position::{Change, Placed, Position};
use crate::types::{Colour, MAX_PLY, PieceType, Square, TB_WIN_IN_MAX_PLY};

const DEFAULT_NETWORK: &[u8] = include_bytes!("../networks/oxrequin.nnue");

const INPUTS: usize = 768;
const HEADER_BYTES: usize = 28;
const OUTPUT_SCALE: i32 = 4096;
const CENTIPAWN_SCALE: i32 = 200;
const MAX_ACCUMULATOR_SCALE: i32 = 8192;
const LANE: usize = 32;

#[derive(Clone, Copy)]
#[repr(C, align(64))]
struct Lane([i16; LANE]);

struct Output {
    us: Box<[Lane]>,
    them: Box<[Lane]>,
    bias: i64,
}

pub struct Network {
    lanes: usize,
    scale: i16,
    features: Box<[Lane]>,
    hidden_bias: Box<[Lane]>,
    outputs: Box<[Output]>,
    fingerprint: String,
}

fn to_lanes(weights: &[i16]) -> Box<[Lane]> {
    let (lanes, []) = weights.as_chunks::<LANE>() else {
        panic!("a network width is a whole number of lanes");
    };
    lanes.iter().copied().map(Lane).collect()
}

impl Default for Network {
    fn default() -> Self {
        Network::decode(DEFAULT_NETWORK).expect("the bundled network is valid")
    }
}

impl Network {
    pub fn load(path: &str) -> Result<Network, String> {
        let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
        Ok(Network::decode(&bytes)?)
    }

    pub fn decode(bytes: &[u8]) -> Result<Network, &'static str> {
        const BAD_LAYOUT: &str = "unsupported NNUE dimensions, scales or file size";
        let (header, body) = bytes
            .split_at_checked(HEADER_BYTES)
            .ok_or("truncated NNUE header")?;
        let buckets = match &header[..8] {
            b"OXNNUE02" => 1,
            b"OXNNUE03" => 8,
            b"OXNNUE04" => 27,
            _ => return Err("unsupported NNUE version"),
        };
        let field = |i: usize| i32::from_le_bytes(header[i..i + 4].try_into().unwrap());
        let (inputs, width, scale) = (field(8), field(12), field(16));
        let is_supported = inputs == INPUTS as i32
            && matches!(width, 128 | 256 | 512)
            && (1..=MAX_ACCUMULATOR_SCALE).contains(&scale)
            && scale.count_ones() == 1
            && field(20) == OUTPUT_SCALE
            && field(24) == CENTIPAWN_SCALE;
        let width = width as usize;
        let weight_bytes = 2 * width * (INPUTS + 1 + 2 * buckets);
        if !is_supported || body.len() != weight_bytes + 4 * buckets {
            return Err(BAD_LAYOUT);
        }

        let (weights, biases) = body.split_at(weight_bytes);
        let weights: Vec<i16> = weights
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&bytes| i16::from_le_bytes(bytes))
            .collect();
        if !fits_accumulator(&weights, width) {
            return Err("unsafe NNUE accumulator range");
        }
        let (features, rest) = weights.split_at(INPUTS * width);
        let (hidden_bias, output_weights) = rest.split_at(width);
        let outputs = output_weights
            .chunks_exact(2 * width)
            .zip(biases.as_chunks::<4>().0)
            .map(|(weights, &bias)| Output {
                us: to_lanes(&weights[..width]),
                them: to_lanes(&weights[width..]),
                bias: i32::from_le_bytes(bias).into(),
            })
            .collect();
        Ok(Network {
            lanes: width / LANE,
            scale: scale as i16,
            features: to_lanes(features),
            hidden_bias: to_lanes(hidden_bias),
            outputs,
            fingerprint: Blake2b::<U32>::digest(bytes)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect(),
        })
    }

    pub fn fingerprint(&self) -> &str {
        &self.fingerprint
    }

    fn row(&self, index: usize) -> &[Lane] {
        &self.features[index * self.lanes..][..self.lanes]
    }

    // Each count of pieces from 6 to 32 has its own output in a network with 27.
    fn output(&self, pieces: usize) -> &Output {
        &self.outputs[pieces.saturating_sub(6) * self.outputs.len() / 27]
    }

    fn centipawns(&self, us: &[Lane], them: &[Lane], pieces: usize) -> i32 {
        let output = self.output(pieces);
        let scale = i64::from(self.scale);
        let total = output.bias * scale
            + screlu_dot(us, &output.us, self.scale)
            + screlu_dot(them, &output.them, self.scale);
        let divisor = scale * scale * i64::from(OUTPUT_SCALE);
        let magnitude = (total.abs() * i64::from(CENTIPAWN_SCALE) + divisor / 2) / divisor;
        (magnitude * total.signum()) as i32
    }
}

// With at most 32 pieces on the board, no hidden sum can overflow if its bias and
// its 32 largest weights fit.
fn fits_accumulator(weights: &[i16], width: usize) -> bool {
    (0..width).all(|neuron| {
        let magnitude = |row: usize| i32::from(weights[row * width + neuron]).abs();
        let mut inputs: Vec<i32> = (0..INPUTS).map(magnitude).collect();
        inputs.sort_unstable_by(|a, b| b.cmp(a));
        magnitude(INPUTS) + inputs[..32].iter().sum::<i32>() <= i32::from(i16::MAX)
    })
}

fn screlu_dot(sums: &[Lane], weights: &[Lane], scale: i16) -> i64 {
    let mut total = 0;
    for (sums, weights) in sums.iter().zip(weights) {
        for (&sum, &weight) in sums.0.iter().zip(&weights.0) {
            let active = i32::from(sum.clamp(0, scale));
            total += i64::from(active * active) * i64::from(weight);
        }
    }
    total
}

fn to_internal(centipawns: i32) -> i32 {
    let magnitude = (centipawns.abs() * PieceType::Pawn.value() + 50) / 100;
    magnitude.min(TB_WIN_IN_MAX_PLY - 1) * centipawns.signum()
}

fn feature(Placed { piece, sq }: Placed, perspective: Colour) -> usize {
    match perspective {
        Colour::White => piece.index() * 64 + sq.index(),
        Colour::Black => (piece.index() + 6) % 12 * 64 + sq.flip_rank().index(),
    }
}

// The hidden sums of each position on the current line. `enter` only notes the
// change, and `evaluate` catches up from the last ply with known sums.
pub struct Accumulators<'a> {
    network: &'a Network,
    sums: Box<[Lane]>,
    changes: [Option<Change>; MAX_PLY + 1],
    ready: usize,
}

impl<'a> Accumulators<'a> {
    pub fn new(network: &'a Network, root: &Position) -> Accumulators<'a> {
        let lanes = network.lanes;
        let mut sums = vec![Lane([0; LANE]); (MAX_PLY + 1) * 2 * lanes].into_boxed_slice();
        for (perspective, sums) in Colour::ALL.into_iter().zip(sums.chunks_exact_mut(lanes)) {
            sums.copy_from_slice(&network.hidden_bias);
            for sq in Square::all() {
                if let Some(piece) = root.piece_on(sq) {
                    let row = network.row(feature(Placed { piece, sq }, perspective));
                    for (sums, row) in sums.iter_mut().zip(row) {
                        for (sum, weight) in sums.0.iter_mut().zip(row.0) {
                            *sum += weight;
                        }
                    }
                }
            }
        }
        Accumulators {
            network,
            sums,
            changes: [None; MAX_PLY + 1],
            ready: 0,
        }
    }

    pub fn enter(&mut self, ply: usize, change: Option<Change>) {
        self.changes[ply] = change;
        self.ready = self.ready.min(ply - 1);
    }

    fn update(&mut self, ply: usize) {
        let network = self.network;
        let lanes = network.lanes;
        let (known, unknown) = self.sums.split_at_mut(ply * 2 * lanes);
        let parent = &known[(ply - 1) * 2 * lanes..];
        let child = &mut unknown[..2 * lanes];
        let Some(change) = self.changes[ply] else {
            child.copy_from_slice(parent);
            return;
        };
        for (perspective, (child, parent)) in Colour::ALL.into_iter().zip(
            child
                .chunks_exact_mut(lanes)
                .zip(parent.chunks_exact(lanes)),
        ) {
            let row = |placed| network.row(feature(placed, perspective));
            let (left, arrived) = (row(change.left), row(change.arrived));
            match (change.also_left, change.also_arrived) {
                (None, None) => combine(child, [parent, arrived, left], |[p, a, l]| p + a - l),
                (Some(also_left), None) => combine(
                    child,
                    [parent, arrived, left, row(also_left)],
                    |[p, a, l, m]| p + a - l - m,
                ),
                (None, Some(_)) => unreachable!("a second piece only moves in castling"),
                (Some(also_left), Some(also_arrived)) => combine(
                    child,
                    [parent, arrived, row(also_arrived), left, row(also_left)],
                    |[p, a, b, l, m]| p + a + b - l - m,
                ),
            }
        }
    }

    pub fn evaluate(&mut self, ply: usize, pos: &Position) -> i32 {
        for ply in self.ready + 1..=ply {
            self.update(ply);
        }
        self.ready = ply;
        to_internal(self.centipawns(ply, pos))
    }

    fn centipawns(&self, ply: usize, pos: &Position) -> i32 {
        let lanes = self.network.lanes;
        let (white, black) = self.sums[ply * 2 * lanes..][..2 * lanes].split_at(lanes);
        let (us, them) = match pos.side_to_move() {
            Colour::White => (white, black),
            Colour::Black => (black, white),
        };
        self.network.centipawns(us, them, pos.occupied().count())
    }
}

fn combine<const N: usize>(out: &mut [Lane], inputs: [&[Lane]; N], f: impl Fn([i16; N]) -> i16) {
    for (i, out) in out.iter_mut().enumerate() {
        let inputs = inputs.map(|input| &input[i].0);
        for (j, out) in out.0.iter_mut().enumerate() {
            *out = f(inputs.map(|input| input[j]));
        }
    }
}

#[cfg(test)]
mod tests;
