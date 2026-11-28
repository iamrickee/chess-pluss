//! Robotic army rules. All sliders move straight only and wrap like conveyor belts:
//! rooks sideways (A <-> H), bishops top/bottom (1 <-> 8), the queen both ways.
//! Crossing an edge needs an empty landing square. Knights jump 1 or 2 squares diagonally.
//! No castling or en passant.

use std::sync::Arc;

use engine::perft::perft;
use engine::variants::{self, Setup};
use engine::{Color, Position};

/// White = Robotic, Black = Classic.
fn robotic_vs_classic(fen: &str) -> Position {
    let rules = variants::matchup_by_name("Robotic", "Classic", Setup::Standard).unwrap();
    Position::from_fen(Arc::clone(&rules), fen).unwrap()
}

fn moves_from(pos: &mut Position, from: &str) -> Vec<String> {
    let moves = pos.legal_moves();
    let mut v: Vec<String> = moves.iter().map(|&m| pos.move_uci(m)).filter(|u| u.starts_with(from)).collect();
    v.sort();
    v
}

fn has_move(pos: &mut Position, uci: &str) -> bool {
    let moves = pos.legal_moves();
    moves.iter().any(|&m| pos.move_uci(m) == uci)
}

#[test]
fn rook_wraps_around_a_blocker() {
    // Your example, shifted: rook e4 with its own pawn on c4. Going right it wraps:
    // f4 g4 h4 -> a4 b4, then stops at c4.
    let mut pos = robotic_vs_classic("4k3/8/8/8/2P1R3/8/8/4K3 w - - 0 1");
    let r = moves_from(&mut pos, "e4");
    for sq in ["e4d4", "e4f4", "e4g4", "e4h4", "e4a4", "e4b4"] {
        assert!(r.contains(&sq.to_string()), "missing {sq} in {r:?}");
    }
    assert!(!r.contains(&"e4c4".to_string()), "own piece can't be captured");
}

#[test]
fn wrap_reaches_each_square_once_on_an_open_rank() {
    let mut pos = robotic_vs_classic("4k3/8/8/8/3R4/8/8/4K3 w - - 0 1");
    let rank_moves: Vec<String> = moves_from(&mut pos, "d4").into_iter().filter(|m| m.ends_with('4')).collect();
    assert_eq!(rank_moves.len(), 7, "every other square on the rank exactly once: {rank_moves:?}");
}

#[test]
fn crossing_an_edge_needs_an_empty_landing_square() {
    // Rook g4, own pawn f4 blocks the direct path left; enemy knight on a4 sits right
    // across the edge. No wrap capture.
    let mut pos = robotic_vs_classic("4k3/8/8/8/n4PR1/8/8/4K3 w - - 0 1");
    assert!(!has_move(&mut pos, "g4a4"), "can't capture straight across the edge");
    // With a4 empty and the knight on b4: land on a4, continue, capture b4.
    let mut pos = robotic_vs_classic("4k3/8/8/8/1n3PR1/8/8/4K3 w - - 0 1");
    assert!(has_move(&mut pos, "g4a4"));
    assert!(has_move(&mut pos, "g4b4"), "capture after landing");
}

#[test]
fn attacks_follow_the_same_rules() {
    // Rook f1, black king b1, black knight d1 blocking the direct path:
    // f1 -> g1 -> h1 -> (land a1) -> b1 is check.
    let pos = robotic_vs_classic("4K3/8/8/8/8/8/8/1k1n1R2 b - - 0 1");
    assert!(pos.in_check(Color::Black));
    // Black king on a1, right across the edge: no landing square, no check.
    let pos = robotic_vs_classic("4K3/8/8/8/8/8/8/k2n1R2 b - - 0 1");
    assert!(!pos.in_check(Color::Black));
}

#[test]
fn rooks_wrap_sideways_only_bishops_top_bottom_only() {
    // Rook d2 with its own pawn on d3: no vertical wrap (can't go d1 -> d8).
    let mut pos = robotic_vs_classic("4k3/8/8/8/8/3P4/3R4/4K3 w - - 0 1");
    assert!(!has_move(&mut pos, "d2d8"));
    // Bishop d2 (own pawn d3 above) moves straight, wraps 1 -> 8, landing on empty d8.
    let mut pos = robotic_vs_classic("4k3/8/8/8/8/3P4/3B4/4K3 w - - 0 1");
    assert!(has_move(&mut pos, "d2d1"));
    assert!(has_move(&mut pos, "d2d8"), "down off rank 1, landing on d8");
    assert!(has_move(&mut pos, "d2a2") && !has_move(&mut pos, "d2e3"), "straight, never diagonal");
    // Bishop on h2 (own pawn g2 blocks the direct path) can't wrap sideways to a2.
    let mut pos = robotic_vs_classic("4k3/8/8/8/8/8/6PB/4K3 w - - 0 1");
    assert!(!has_move(&mut pos, "h2a2"));
}

#[test]
fn queen_moves_straight_and_wraps_both_ways() {
    let mut pos = robotic_vs_classic("4k3/8/8/8/8/7Q/8/4K3 w - - 0 1");
    assert!(has_move(&mut pos, "h3a3"), "sideways wrap");
    assert!(has_move(&mut pos, "h3h8") && has_move(&mut pos, "h3h1"));
    assert!(!has_move(&mut pos, "h3g4"), "no diagonals");
    // Down from h1 wraps to h8 (landing on an empty square).
    let mut pos = robotic_vs_classic("4k3/8/8/8/8/8/8/4K2Q w - - 0 1");
    assert!(has_move(&mut pos, "h1h8"));
}

#[test]
fn knight_jumps_one_or_two_diagonally() {
    // Own pawn on e5 doesn't block the jump to f6.
    let mut pos = robotic_vs_classic("4k3/8/8/4P3/3N4/8/8/4K3 w - - 0 1");
    let n = moves_from(&mut pos, "d4");
    assert!(n.contains(&"d4f6".to_string()), "jumps 2 squares diagonally");
    assert!(!n.contains(&"d4g7".to_string()), "not 3");
    assert!(!n.contains(&"d4e6".to_string()), "no classic knight jump");
    assert!(!n.contains(&"d4e6".to_string()), "no classic knight jump");
    assert_eq!(n.len(), 7, "{n:?}");
}

#[test]
fn opening_position() {
    let rules = variants::matchup_by_name("Robotic", "Classic", Setup::Standard).unwrap();
    let mut pos = rules.start_position();
    let fen = pos.to_fen();
    assert!(fen.ends_with("RNBQKBNR w kq - 0 1"), "standard layout, no castling for Robotic: {fen}");
    // Only pawns and knights can move: the back rank can't wrap onto the occupied enemy back rank
    // (landing rule), and sideways wraps land on their own pieces.
    assert_eq!(perft(&mut pos, 1), 18, "16 pawn moves + knights jumping b1-d3, g1-e3");
    let n = perft(&mut pos, 3);
    assert!(n > 0);
}

#[test]
fn attack_detection_matches_move_generation() {
    let rules = variants::matchup_by_name("Robotic", "Robotic", Setup::Standard).unwrap();
    let mut pos = rules.start_position();
    let mut seed = 11u64;
    for _ in 0..400 {
        let moves = pos.legal_moves();
        if moves.is_empty() {
            break;
        }
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        pos.make_move(moves[(seed >> 33) as usize % moves.len()]);
        assert!(pos.hash_is_consistent());
        let us = pos.side_to_move();
        let king = pos.royal_squares(us)[0];
        let attacked = pos.is_attacked(king, us.opposite());
        let mut flipped = pos.clone();
        flipped.set_side_to_move_for_testing(us.opposite());
        let mut pseudo = Vec::new();
        flipped.pseudo_moves(&mut pseudo);
        assert_eq!(attacked, pseudo.iter().any(|m| m.to == king), "in {}", pos.to_fen());
    }
}
