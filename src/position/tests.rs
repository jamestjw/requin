use super::*;
use crate::movegen;
use crate::testing::{Random, SPECIAL_POSITIONS, after, load};
use crate::uci::find_move;

fn fen(pos: &Position) -> String {
    let ranks = (0..8).rev().map(|rank| {
        let mut text = String::new();
        for file in 0..8 {
            match pos.piece_on(Square::new(file, rank)) {
                Some(piece) => text.push(piece.letter()),
                None => text.push('1'),
            }
        }
        text
    });
    let mut castling = String::new();
    for us in Colour::ALL {
        for kingside in [true, false] {
            if pos.can_castle(us, kingside) {
                let letter = b'A' + pos.castling_rook(us, kingside).file();
                castling.push(match us {
                    Colour::White => letter.into(),
                    Colour::Black => letter.to_ascii_lowercase().into(),
                });
            }
        }
    }
    format!(
        "{} {} {} {} {} 1",
        ranks.collect::<Vec<_>>().join("/"),
        if pos.side_to_move == Colour::White {
            "w"
        } else {
            "b"
        },
        if castling.is_empty() { "-" } else { &castling },
        pos.ep_square.map_or("-".to_string(), |sq| sq.to_string()),
        pos.rule50,
    )
}

fn assert_same_as_loaded(pos: &Position) {
    let fen = fen(pos);
    let (loaded, _) = load(&fen);
    let state = |pos: &Position| {
        let pins = Colour::ALL.map(|colour| {
            let pins = pos.pins(colour);
            (pins.blockers, pins.pinners)
        });
        let checks = PieceType::ALL.map(|kind| pos.check_squares().of(kind));
        let keys = (pos.key, pos.key(), pos.pawn_key, pos.non_pawn_keys);
        (keys, pos.checkers, pins, checks)
    };
    assert_eq!(state(pos), state(&loaded), "{fen}");
    assert_eq!(pos.board, loaded.board, "{fen}");
    assert_eq!(pos.by_type, loaded.by_type, "{fen}");
    assert_eq!(pos.by_colour, loaded.by_colour, "{fen}");
}

#[test]
fn moves_leave_the_same_state_as_loading_the_position() {
    let mut random = Random(126);
    let (mut castles, mut promotions, mut en_passants) = (0, 0, 0);
    for fen in SPECIAL_POSITIONS {
        for _ in 0..8 {
            let (mut pos, mut line) = load(fen);
            for _ in 0..30 {
                let moves = movegen::legal(&pos);
                for &m in &moves {
                    match m.kind() {
                        MoveKind::Castling => castles += 1,
                        MoveKind::Promotion(_) => promotions += 1,
                        MoveKind::EnPassant => en_passants += 1,
                        MoveKind::Normal => {}
                    }
                    let gives_check = pos.gives_check(m);
                    let child = pos.play(m, &mut line);
                    assert_eq!(gives_check, child.in_check());
                    assert_same_as_loaded(&child);
                }
                if !pos.in_check() {
                    assert_same_as_loaded(&pos.play_null(&mut line));
                }
                let Some(m) = random.pick(&moves) else { break };
                pos = pos.play(m, &mut line);
            }
        }
    }
    assert!(castles > 0 && promotions > 0 && en_passants > 0);
}

#[test]
fn a_move_is_playable_exactly_when_it_is_generated() {
    const PROMOTION_BITS: u16 = 0x3000;
    let mut random = Random(126);
    for fen in SPECIAL_POSITIONS {
        let (mut pos, mut line) = load(fen);
        for _ in 0..40 {
            let moves = movegen::legal(&pos);
            let mut generated: Vec<u16> = moves.iter().map(|m| m.bits()).collect();
            generated.sort_unstable();
            let playable: Vec<u16> = (0..=u16::MAX)
                .filter_map(Move::from_bits)
                .filter(|m| m.is_promotion() || m.bits() & PROMOTION_BITS == 0)
                .filter(|&m| pos.is_playable(m))
                .map(Move::bits)
                .collect();
            assert_eq!(playable, generated, "{pos:?}");
            let Some(m) = random.pick(&moves) else { break };
            pos = pos.play(m, &mut line);
        }
    }
}

#[test]
fn has_legal_move_agrees_with_generation() {
    for fen in [
        START_FEN,
        "7k/R7/6K1/8/8/8/8/8 b - - 0 1",
        "n6k/5Q2/6K1/8/8/8/8/8 b - - 0 1",
        "7k/5Q2/6K1/8/8/8/8/8 b - - 0 1",
        "7k/5Qn1/5BK1/8/8/8/8/8 b - - 0 1",
        "7k/5Q2/6Kp/8/8/8/8/7R b - - 0 1",
        "4k3/P7/8/8/8/8/8/4K3 w - - 0 1",
        "7k/6Q1/6K1/8/8/8/8/8 b - - 0 1",
        "4k3/8/8/8/8/8/4r3/4K3 w - - 0 1",
    ] {
        let pos = load(fen).0;
        let expected = !movegen::legal(&pos).is_empty();
        assert_eq!(movegen::has_legal_move(&pos), expected, "{fen}");
    }
}

#[test]
fn dead_material_is_a_draw() {
    for board in [
        "4k3/8/8/8/8/8/8/4K3 w",
        "4k3/8/8/8/8/8/2N5/4K3 w",
        "4k3/8/8/1B6/8/8/8/4K3 b",
        "4k3/8/2b5/8/B3B3/8/8/4K3 w",
        "4k3/8/8/2b5/8/4B3/8/4K3 b",
    ] {
        assert!(load(&format!("{board} - - 0 1")).0.is_draw(0), "{board}");
    }
    for board in [
        "4k3/8/8/8/8/8/2N2N2/4K3",
        "4k3/8/2n5/8/8/8/2N5/4K3",
        "4k3/8/8/8/8/8/2N2B2/4K3",
        "4k3/8/2b5/8/8/4B3/8/4K3",
        "4k3/8/2b5/8/B7/8/7P/4K3",
        "4k3/8/8/8/8/8/2R5/4K3",
        "4k3/8/8/8/8/8/2Q5/4K3",
    ] {
        assert!(!load(&format!("{board} w - - 0 1")).0.is_draw(1), "{board}");
    }
}

#[test]
fn a_second_visit_is_a_draw_only_inside_the_search() {
    let (mut pos, mut line) = Position::start();
    let mut shuffle = |pos: &mut Position| {
        for name in ["g1f3", "g8f6", "f3g1", "f6g8"] {
            *pos = pos.play(find_move(pos, name).unwrap(), &mut line);
        }
    };
    shuffle(&mut pos);
    assert!(!pos.is_draw(0) && !pos.is_draw(4) && pos.is_draw(5));
    assert!(!pos.is_threefold());
    shuffle(&mut pos);
    assert!(pos.is_draw(0) && pos.is_threefold());
}

#[test]
fn a_repetition_is_remembered_until_a_capture_or_pawn_move() {
    for (moves, has_repeated) in [
        ("", false),
        ("h1h2 e8e7 h2h1", false),
        ("h1h2 e8e7 h2h1 e7e8", true),
        ("h1h2 e8e7 h2h1 e7e8 h1g1", true),
        ("h1h2 e8e7 h2h1 e7e8 h1g1 e8d7 g1g5 d7d6", true),
        ("h1h2 e8e7 h2h1 e7e8 a2a3", false),
        ("h1h2 e8e7 h2h1 e7e8 a2a3 e8e7 h1h2 e7e6 h2h3", false),
    ] {
        let (pos, line) = after("4k3/8/8/8/8/8/P7/K6R w - - 0 1", moves);
        assert_eq!(pos.has_repeated(&line), has_repeated, "{moves}");
    }
}

#[test]
fn clocks_split_keys_into_groups_of_eight() {
    let key = |rule50| {
        let fen = format!("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - {rule50} 1");
        load(&fen).0.key()
    };
    let groups = [0..=13, 14..=21, 22..=29, 30..=37, 94..=100];
    let mut keys = Vec::new();
    for clocks in groups {
        let first = key(*clocks.start());
        assert!(clocks.map(key).all(|other| other == first));
        assert!(!keys.contains(&first));
        keys.push(first);
    }
}

#[test]
fn the_prefetched_key_is_the_key_after_an_ordinary_move() {
    for rule50 in [0, 13, 21] {
        let (pos, mut line) = load(&format!(
            "r2q1rk1/pp2bppp/2n1bn2/3p4/3N4/1BN1B3/PPP2PPP/R2Q1RK1 w - - {rule50} 1"
        ));
        for m in movegen::legal(&pos) {
            if pos.is_capture(m) || pos.moved_piece(m).kind() != PieceType::Pawn {
                assert_eq!(
                    pos.approximate_key_after(m),
                    pos.play(m, &mut line).key(),
                    "{m}"
                );
            }
        }
    }
}

#[test]
fn see_counts_the_whole_exchange() {
    let rook = PieceType::Rook.value();
    for (fen, name, gain) in [
        ("r3k3/8/8/8/8/8/8/R3K3 w - - 0 1", "a1a8", rook),
        ("rk6/8/8/8/8/8/8/R3K3 w - - 0 1", "a1a8", 0),
        (
            "3r2k1/8/8/3p4/8/8/8/3Q2K1 w - - 0 1",
            "d1d5",
            PieceType::Pawn.value() - PieceType::Queen.value(),
        ),
        (
            "2b1k3/4n3/8/8/8/8/8/2R1R1K1 w - - 0 1",
            "c1c8",
            PieceType::Bishop.value(),
        ),
        ("k7/4P3/8/8/8/8/8/7K w - - 0 1", "e7e8q", 0),
    ] {
        let pos = load(fen).0;
        let m = find_move(&pos, name).unwrap();
        assert!(pos.see_at_least(m, gain), "{fen}");
        assert!(!pos.see_at_least(m, gain + 1), "{fen}");
    }
}

#[test]
fn castling_rights_need_a_rook_and_a_king_on_the_back_rank() {
    let has_rights = |fen| load(fen).0.has_castling_rights();
    assert!(has_rights("4k3/8/8/8/8/8/8/R3K3 w A - 0 1"));
    assert!(!has_rights("4k3/8/8/8/8/8/8/R3K3 w B - 0 1"));
    assert!(!has_rights("4k3/8/8/8/8/8/4K3/R7 w Q - 0 1"));
}

#[test]
fn malformed_fens_are_rejected() {
    for fen in [
        "",
        "8/8/8/8/8/8/8/8 w - - 0 1",
        "7k/8/8/8/8/8/8/8K w - - 0 1",
        "4k3/8/8/8/8/8/8/4R1K1 w - - 0 1",
        "P3k3/8/8/8/8/8/8/4K3 w - - 0 1",
        "4k3/8/8/8/8/8/8/p3K3 w - - 0 1",
        "4k3/8/8/8/8/8/8/4K3 x - - 0 1",
        "4k3/8/8/8/8/8/8/4K3 w Z - 0 1",
        "4k3/8/8/8/8/8/8/4K3 w - e4 0 1",
        "4k3/8/8/8/8/8/8/4K3 w - - x 1",
        "4k3/8/8/8/8/8/8/4K3 w - - 0 1 2",
        &format!("n7{}q7/8/7k/8/8/8/8/R3K3 w - - 0 1", "8".repeat(31)),
    ] {
        assert!(Position::from_fen(fen).is_err(), "{fen}");
    }
}
