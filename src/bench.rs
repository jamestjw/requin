use std::time::{Duration, Instant};

use crate::correction::Corrections;
use crate::history::History;
use crate::movepick::Stage;
use crate::nnue::Network;
use crate::position::Position;
use crate::search::{Engine, FailHighs, Info, Limits, Signals};
use crate::syzygy::Tablebase;
use crate::tt::TranspositionTable;

struct Case {
    name: String,
    fen: String,
    depth: i32,
}

const CASES: [(&str, &str, i32); 22] = [
    (
        "startpos_d5",
        "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
        5,
    ),
    (
        "mate_in_3_black",
        "5rk1/pp1Q3p/6p1/3pr3/2p5/2P3P1/PP2q1PK/R4N2 b - - 5 31",
        7,
    ),
    (
        "white_mate_in_2",
        "8/2p2p2/1nR4p/4k2K/1N2p2N/3p1n2/3Q2b1/b4RB1 w - - 0 1",
        5,
    ),
    (
        "black_mate_in_2",
        "3r2k1/2P2p1p/4p1p1/8/3b1Q2/8/3p1RPP/3q1BK1 b - - 0 1",
        5,
    ),
    (
        "italian_center",
        "r1bq1rk1/ppp2ppp/2n2n2/3pp3/2BPP3/2P2N2/PP3PPP/RNBQ1RK1 w - - 0 8",
        5,
    ),
    (
        "queens_gambit",
        "r2q1rk1/pp2bppp/2np1n2/2p1p3/2P1P3/2NP1N1P/PP2BPP1/R1BQ1RK1 w - - 0 10",
        5,
    ),
    (
        "rook_endgame",
        "8/5pk1/3r2p1/1p1Pp2p/pP2P2P/P3K1P1/5P2/3R4 w - - 0 40",
        6,
    ),
    (
        "minor_piece_endgame",
        "8/2k5/2p2pp1/3p4/3P1P2/2P1P1P1/2K5/8 w - - 0 50",
        6,
    ),
    (
        "kiwipete",
        "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
        5,
    ),
    ("in_check_evasion", "4k3/8/8/8/8/8/4r3/4K3 w - - 0 1", 5),
    ("promotion_race", "8/P7/8/8/8/8/7p/4K2k w - - 0 1", 6),
    (
        "closed_center",
        "r1bq1rk1/pp2bppp/2n1pn2/2pp4/3PPN2/2P1B3/PP1N1PPP/R2QKB1R w KQ - 0 8",
        5,
    ),
    (
        "queenless_rooks",
        "8/2r2pk1/3p1np1/1p1Pp2p/1P2P2P/2R3P1/5PK1/8 w - - 0 35",
        6,
    ),
    (
        "opposite_castling",
        "r3k2r/pppq1ppp/2npbn2/4p3/2B1P3/2NP1N2/PPP2PPP/R1BQ1RK1 w kq - 2 9",
        5,
    ),
    (
        "sicilian_pressure",
        "r2q1rk1/pp2bppp/2npbn2/2p1p3/2P1P3/2NPBN2/PPQ2PPP/R4RK1 w - - 0 11",
        5,
    ),
    (
        "kingside_attack",
        "r1bq1rk1/pp1n1ppp/2pbpn2/3p4/3P4/2NBPN2/PPQ2PPP/R1B2RK1 w - - 0 9",
        5,
    ),
    (
        "iqp_middlegame",
        "r2q1rk1/pp2bppp/2n2n2/2pp4/3P4/2P1PN2/PP1N1PPP/R1BQ1RK1 w - - 0 10",
        5,
    ),
    (
        "heavy_piece_tactics",
        "2r2rk1/pp1n1ppp/2p1pn2/q2p4/3P4/2NBPN2/PPQ2PPP/2RR2K1 w - - 0 14",
        5,
    ),
    (
        "carlsbad_structure",
        "2r2rk1/pp1b1pp1/2n1pn1p/q1bp4/3P4/2NBPN2/PPQ2PPP/2RR2K1 w - - 0 12",
        5,
    ),
    (
        "open_center_tension",
        "r2q1rk1/pp2bppp/2n1bn2/2pp4/3P4/2PBPN2/PPQN1PPP/R1B2RK1 w - - 0 9",
        5,
    ),
    (
        "pawn_race_endgame",
        "8/2k5/1p3pp1/pPp1p3/P1P1P3/2K3P1/5P2/8 w - - 0 45",
        6,
    ),
    (
        "rook_activity_endgame",
        "8/5pk1/1p4p1/1P1r3p/p2P1P1P/P3R1P1/5K2/8 w - - 0 45",
        6,
    ),
];

const RULE50_CASES: [&str; 4] = [
    "rook_endgame",
    "queenless_rooks",
    "pawn_race_endgame",
    "rook_activity_endgame",
];
const RULE50_CLOCKS: [u32; 4] = [14, 22, 54, 94];
const RULE50_DEPTH: i32 = 8;
const INDEX_BUCKETS: [&str; 6] = ["0", "1", "2", "3-4", "5-8", "9+"];

fn main_cases() -> Vec<Case> {
    CASES
        .iter()
        .map(|&(name, fen, depth)| Case {
            name: name.to_string(),
            fen: fen.to_string(),
            depth,
        })
        .collect()
}

fn rule50_cases() -> Vec<Case> {
    let mut cases = Vec::new();
    for (name, fen, _) in CASES.iter().filter(|case| RULE50_CASES.contains(&case.0)) {
        for clock in RULE50_CLOCKS {
            let mut fields: Vec<&str> = fen.split(' ').collect();
            let clock = clock.to_string();
            fields[4] = &clock;
            cases.push(Case {
                name: format!("{name}_rule50_{clock}"),
                fen: fields.join(" "),
                depth: RULE50_DEPTH,
            });
        }
    }
    cases
}

fn nonzero(label: impl Fn(usize) -> String, counts: &[u64]) -> String {
    let shown: Vec<String> = counts
        .iter()
        .enumerate()
        .filter(|&(_, &count)| count > 0)
        .map(|(i, count)| format!("{}={count}", label(i)))
        .collect();
    shown.join(",")
}

fn print_fail_highs(prefix: &str, fail_highs: &FailHighs) {
    let by_stage = nonzero(|i| Stage::ALL[i].name().to_string(), &fail_highs.by_stage);
    let by_index = nonzero(|i| INDEX_BUCKETS[i].to_string(), &fail_highs.by_index);
    let by_depth = nonzero(|i| format!("d{i}"), &fail_highs.by_depth);
    println!("{prefix} fh_stage: {by_stage}");
    println!("{prefix} fh_index: {by_index}");
    println!("{prefix} fh_depth: {by_depth}");
}

fn nodes_per_second(nodes: u64, elapsed: Duration) -> u64 {
    (nodes as f64 / elapsed.as_secs_f64()) as u64
}

fn run_case(network: &Network, case: &Case) -> (Info, Duration) {
    let root = Position::from_fen(&case.fen).expect("benchmark positions are valid");
    let start = Instant::now();
    let engine = Engine {
        network,
        table: &TranspositionTable::default(),
        corrections: &Corrections::default(),
        tablebase: &Tablebase::default(),
        signals: &Signals::default(),
    };
    let mut last_info = None;
    let best_move = engine
        .best_move(
            &root,
            Limits::depth(case.depth),
            &mut [History::default()],
            &mut |info| last_info = Some(info.clone()),
        )
        .expect("benchmark positions have a legal move");
    let elapsed = start.elapsed();
    let info = last_info.expect("depth one always finishes");
    let (counts, diagnostics) = (&info.counts, &info.diagnostics);
    println!(
        "{} depth={} requested_depth={} rule50={} best={best_move} score={} nodes={} main_nodes={} \
         qnodes={} seldepth={} nps={} lmr={} lmr_re={} aspiration_retries={} \
         aspiration_nodes={} time={:.6}",
        case.name,
        info.depth,
        case.depth,
        root.0.rule50(),
        info.score,
        counts.nodes(),
        counts.main_nodes,
        counts.quiescence_nodes,
        info.deepest_ply,
        nodes_per_second(counts.nodes(), elapsed),
        diagnostics.reductions,
        diagnostics.reduction_retries,
        diagnostics.aspiration_retries,
        diagnostics.aspiration_nodes,
        elapsed.as_secs_f64(),
    );
    print_fail_highs(" ", &diagnostics.fail_highs);
    (info, elapsed)
}

pub fn run(network: &Network, rule50: bool) {
    let cases = if rule50 { rule50_cases() } else { main_cases() };
    let (mut main_nodes, mut quiescence_nodes) = (0, 0);
    let (mut retries, mut retry_nodes) = (0, 0);
    let mut elapsed = Duration::ZERO;
    let mut fail_highs = FailHighs::NONE;
    for case in &cases {
        let (info, case_elapsed) = run_case(network, case);
        main_nodes += info.counts.main_nodes;
        quiescence_nodes += info.counts.quiescence_nodes;
        retries += info.diagnostics.aspiration_retries;
        retry_nodes += info.diagnostics.aspiration_nodes;
        elapsed += case_elapsed;
        fail_highs.add(&info.diagnostics.fail_highs);
    }
    let nodes = main_nodes + quiescence_nodes;
    println!(
        "total nodes={nodes} main_nodes={main_nodes} qnodes={quiescence_nodes} nps={} \
         aspiration_retries={retries} aspiration_nodes={retry_nodes} total_time={:.6}",
        nodes_per_second(nodes, elapsed),
        elapsed.as_secs_f64(),
    );
    print_fail_highs("total", &fail_highs);
}
