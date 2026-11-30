//! Angelic army rules: queen/rook/bishop pass over one of their own pieces per move if
//! the square directly behind it is empty, then keep sliding (and may capture); range 4.
//! Pawns have no double step. No castling, no en passant (those are Traditional's).

use std::sync::Arc;

use engine::perft::perft;
use engine::variants::{self, Setup};
use engine::{Color, Position};

/// White = Angelic, Black = Classic.
fn angelic_vs_classic(fen: &str) -> Position {
    let rules = variants::matchup_by_name("Angelic", "Classic", Setup::Standard).unwrap();
    Position::from_fen(Arc::clone(&rules), fen).unwrap()
}

/// White = Classic, Black = Angelic.
fn classic_vs_angelic(fen: &str) -> Position {
    let rules = variants::matchup_by_name("Classic", "Angelic", Setup::Standard).unwrap();
    Position::from_fen(Arc::clone(&rules), fen).unwrap()
}

fn has_move(pos: &mut Position, uci: &str) -> bool {
    let moves = pos.legal_moves();
    moves.iter().any(|&m| pos.move_uci(m) == uci)
}

#[test]
fn hop_then_attack_through_the_blocker() {
    // Own pawn on d6, king on d8, rook on d4: the rook passes d6, lands on d7, reaches d8.
    let pos = angelic_vs_classic("3k4/8/3P4/8/3R4/8/8/4K3 b - - 0 1");
    assert!(pos.in_check(Color::Black));
    // An enemy pawn on d6 can't be hopped, so it blocks the check.
    let pos = angelic_vs_classic("3k4/8/3p4/8/3R4/8/8/4K3 b - - 0 1");
    assert!(!pos.in_check(Color::Black));
}

#[test]
fn enemy_pieces_cannot_be_hopped() {
    // Rook d4, black pawn d6: capture it, but no hop to d7 or d8.
    let mut pos = angelic_vs_classic("3r3k/8/3p4/8/3R4/8/8/4K3 w - - 0 1");
    assert!(has_move(&mut pos, "d4d6"));
    assert!(!has_move(&mut pos, "d4d7"));
    assert!(!has_move(&mut pos, "d4d8"));
}

#[test]
fn no_landing_square_no_hop() {
    // King on d7, directly behind the d6 pawn: nowhere to land, so no check and no hop.
    let pos = angelic_vs_classic("8/3k4/3p4/8/3R4/8/8/4K3 b - - 0 1");
    assert!(!pos.in_check(Color::Black));
    let mut pos_w = angelic_vs_classic("8/3k4/3p4/8/3R4/8/8/4K3 w - - 0 1");
    assert!(!has_move(&mut pos_w, "d4d7"));
    assert!(has_move(&mut pos_w, "d4d6"), "normal capture of the blocker still works");
}

#[test]
fn hop_lands_then_slides_and_captures() {
    // Rook d4, own pawn d6, black rook d8: land on d7, or continue and capture d8.
    let mut pos = angelic_vs_classic("3r3k/8/3P4/8/3R4/8/8/4K3 w - - 0 1");
    assert!(has_move(&mut pos, "d4d7"));
    assert!(has_move(&mut pos, "d4d8"), "capture after the hop");
}

#[test]
fn only_one_hop_per_move() {
    // White pawn d5, black pawn d7: hop d5, land d6, capture d7, but can't hop d7 to d8.
    let mut pos = angelic_vs_classic("7k/3p4/8/3P4/3R4/8/8/4K3 w - - 0 1");
    assert!(has_move(&mut pos, "d4d6"));
    assert!(has_move(&mut pos, "d4d7"), "may capture the second piece");
    assert!(!has_move(&mut pos, "d4d8"), "no second hop");
}

#[test]
fn enemy_blocks_work_but_own_pieces_dont_shield() {
    // Rook d8 checks the king on h8 (4 squares). A black knight can block anywhere,
    // since the rook can't hop enemy pieces.
    let mut pos = angelic_vs_classic("3R3k/8/5n2/8/8/8/8/4K3 b - - 0 1");
    assert!(pos.in_check(Color::Black));
    assert!(has_move(&mut pos, "f6e8"));
    assert!(has_move(&mut pos, "f6g8"));
    // A white knight on e8 doesn't shield the king: the rook hops it (f8 empty).
    let pos = angelic_vs_classic("3RN2k/8/8/8/8/8/8/4K3 b - - 0 1");
    assert!(pos.in_check(Color::Black));
}

#[test]
fn range_limit_applies_to_slides_hops_and_attacks() {
    // a8 to h8 is 7 squares: out of range, no check.
    let pos = angelic_vs_classic("R6k/8/8/8/8/8/8/4K3 b - - 0 1");
    assert!(!pos.in_check(Color::Black));
    // Empty a-file: rook a1 reaches a5 (4 squares) but not a6.
    let mut pos = angelic_vs_classic("7k/8/8/8/8/8/8/R3K3 w - - 0 1");
    assert!(has_move(&mut pos, "a1a5"));
    assert!(!has_move(&mut pos, "a1a6"));
    // Hopping counts towards range: own blocker a4, land a5 (4) ok, a6 (5) not.
    let mut pos = angelic_vs_classic("7k/8/8/8/P7/8/8/R3K3 w - - 0 1");
    assert!(has_move(&mut pos, "a1a5"));
    assert!(!has_move(&mut pos, "a1a6"));
}

#[test]
fn opening_position_move_count() {
    // 12 normal moves (8 single pawn steps, no double step + 4 knight jumps)
    // + 22 hops over own pieces (range 4, so nothing passes rank 5):
    // Ra1: a3 a4 a5 (3), Rh1: 3, Bc1: a3 | e3 f4 g5 (4),
    // Bf1: d3 c4 b5 | h3 (4), Qd1: d3-d5 | b3 a4 | f3 g4 h5 (8).
    let rules = variants::matchup_by_name("Angelic", "Classic", Setup::Standard).unwrap();
    let mut pos = rules.start_position();
    assert_eq!(perft(&mut pos, 1), 34);
    let before = pos.to_fen();
    let n = perft(&mut pos, 3);
    assert!(n > 8_902, "more than standard chess (8,902): {n}");
    assert_eq!(pos.to_fen(), before);
}

#[test]
fn angelic_cannot_castle() {
    let rules = variants::matchup_by_name("Angelic", "Classic", Setup::Standard).unwrap();
    let fen = rules.start_position().to_fen();
    assert!(fen.contains(" w kq "), "only Classic (black) keeps castling rights: {fen}");
    // Even with the path cleared, the angelic king has no castling move.
    let mut pos = angelic_vs_classic("r3k2r/8/8/8/8/8/8/R3K2R w kq - 0 1");
    assert!(!has_move(&mut pos, "e1h1") && !has_move(&mut pos, "e1a1"));
}

#[test]
fn en_passant_is_traditional_only() {
    // Classic white pawn e5; Angelic black pawn just played d7-d5. Classic may take e.p.
    let mut pos = classic_vs_angelic("4k3/8/8/3pP3/8/8/8/4K3 w - d6 0 1");
    assert!(has_move(&mut pos, "e5d6"), "Traditional can capture an angel en passant");
    // Angelic white pawn e5; Classic black pawn just played d7-d5. Angels can't.
    let mut pos = angelic_vs_classic("4k3/8/8/3pP3/8/8/8/4K3 w - d6 0 1");
    assert!(!has_move(&mut pos, "e5d6"));
}

#[test]
fn hashing_stays_consistent_in_angelic_games() {
    let rules = variants::matchup_by_name("Angelic", "Angelic", Setup::Standard).unwrap();
    let mut pos = rules.start_position();
    let mut seed = 99u64;
    for _ in 0..80 {
        let moves = pos.legal_moves();
        if moves.is_empty() {
            break;
        }
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        pos.make_move(moves[(seed >> 33) as usize % moves.len()]);
        assert!(pos.hash_is_consistent());
    }
}

#[test]
fn attack_detection_matches_move_generation() {
    // For random Angelic positions: a square is "attacked" exactly when some
    // pseudo-legal capture of a piece placed there exists. Checks via the king:
    // in_check must agree with "the opponent has a move capturing the king".
    let rules = variants::matchup_by_name("Angelic", "Angelic", Setup::Standard).unwrap();
    let mut pos = rules.start_position();
    let mut seed = 7u64;
    for _ in 0..200 {
        let moves = pos.legal_moves();
        if moves.is_empty() {
            break;
        }
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        pos.make_move(moves[(seed >> 33) as usize % moves.len()]);
        // Side to move's opponent: does any of its pseudo-moves land on our king?
        let us = pos.side_to_move();
        let king = pos.royal_squares(us)[0];
        let attacked = pos.is_attacked(king, us.opposite());
        let mut flipped = pos.clone();
        flipped.set_side_to_move_for_testing(us.opposite());
        let mut pseudo = Vec::new();
        flipped.pseudo_moves(&mut pseudo);
        let can_capture = pseudo.iter().any(|m| m.to == king);
        assert_eq!(attacked, can_capture, "in {}", pos.to_fen());
    }
}

#[test]
fn every_army_pairing_builds_and_plays() {
    for white in variants::ARMY_NAMES {
        for black in variants::ARMY_NAMES {
            let rules = variants::matchup_by_name(white, black, Setup::Standard)
                .unwrap_or_else(|e| panic!("{white} vs {black}: {e}"));
            let mut pos = rules.start_position();
            assert!(perft(&mut pos, 2) > 0, "{white} vs {black} has moves");
        }
    }
}
