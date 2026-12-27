use requin::perft::perft;
use requin::position::{Position, START_FEN};

fn check(fen: &str, counts: &[u64]) {
    let (pos, mut line) = Position::from_fen(fen).unwrap();
    for (depth, &count) in (1..).zip(counts) {
        assert_eq!(perft(&pos, &mut line, depth), count, "{fen} depth {depth}");
    }
}

#[test]
fn start_position() {
    check(START_FEN, &[20, 400, 8902, 197281, 4865609]);
}

#[test]
fn kiwipete() {
    check(
        "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
        &[48, 2039, 97862, 4085603],
    );
}

#[test]
fn rook_endgame_with_en_passant_pins() {
    check(
        "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1",
        &[14, 191, 2812, 43238, 674624],
    );
}

#[test]
fn promotions_and_castling_for_both_sides() {
    let counts = &[6, 264, 9467, 422333];
    check(
        "r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1",
        counts,
    );
    check(
        "r2q1rk1/pP1p2pp/Q4n2/bbp1p3/Np6/1B3NBn/pPPP1PPP/R3K2R b KQ - 0 1",
        counts,
    );
}

#[test]
fn promotion_with_check() {
    check(
        "rnbq1k1r/pp1Pbppp/2p5/8/2B5/8/PPP1NnPP/RNBQK2R w KQ - 1 8",
        &[44, 1486, 62379, 2103487],
    );
}

#[test]
fn middlegame() {
    check(
        "r4rk1/1pp1qppp/p1np1n2/2b1p1B1/2B1P1b1/P1NP1N2/1PP1QPPP/R4RK1 w - - 0 10",
        &[46, 2079, 89890, 3894594],
    );
}

#[test]
fn a_board_full_of_queens() {
    check(
        "QQQQQQnk/Q4Qnn/Q5QQ/Q6Q/Q6Q/Q6Q/K6Q/QQQQQQQQ w - - 0 1",
        &[260],
    );
}
