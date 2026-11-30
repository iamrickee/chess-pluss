//! Robotic army rules. Rooks and the queen's sideways moves wrap like a conveyor belt
//! (A <-> H), capturing straight across the edge if need be. Nothing else wraps.
//! Pawns self-destruct when they capture.
//! Straight moves have unlimited range; diagonal moves (bishop, queen) reach 3 squares.
//! Knights jump 1 or 2 squares diagonally.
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
fn rook_goes_the_full_way_round() {
    // Rook f4, own pawn e4: right goes g4 h4 a4 b4 c4 d4, no cap.
    let mut pos = robotic_vs_classic("4k3/8/8/8/4PR2/8/8/4K3 w - - 0 1");
    let r: Vec<String> = moves_from(&mut pos, "f4").into_iter().filter(|m| m.ends_with('4')).collect();
    assert_eq!(r, ["f4a4", "f4b4", "f4c4", "f4d4", "f4g4", "f4h4"]);
}
#[test]
fn wraps_capture_straight_across_the_edge() {
    // Rook g4, own pawn f4 blocks the direct path left; enemy knight on a4 sits right
    // across the edge and can be captured.
    let mut pos = robotic_vs_classic("4k3/8/8/8/n4PR1/8/8/4K3 w - - 0 1");
    assert!(has_move(&mut pos, "g4a4"), "captures straight across the edge");
    assert!(!has_move(&mut pos, "g4b4"), "but can't pass through it");
    // With a4 empty and the knight on b4: pass a4, capture b4.
    let mut pos = robotic_vs_classic("4k3/8/8/8/1n3PR1/8/8/4K3 w - - 0 1");
    assert!(has_move(&mut pos, "g4a4"));
    assert!(has_move(&mut pos, "g4b4"), "capture after crossing");
}

#[test]
fn attacks_follow_the_same_rules() {
    // Rook f1, black king b1, black knight d1 blocking the direct path:
    // f1 -> g1 -> h1 -> a1 -> b1 is check.
    let pos = robotic_vs_classic("4K3/8/8/8/8/8/8/1k1n1R2 b - - 0 1");
    assert!(pos.in_check(Color::Black));
    // Black king on a1, right across the edge: check too.
    let pos = robotic_vs_classic("4K3/8/8/8/8/8/8/k2n1R2 b - - 0 1");
    assert!(pos.in_check(Color::Black));
    // Rook on h1 next to the edge, king on a1: check straight across.
    let pos = robotic_vs_classic("4K3/8/8/8/8/8/8/k6R b - - 0 1");
    assert!(pos.in_check(Color::Black));
}
#[test]
fn rooks_wrap_sideways_only_bishops_reach_three() {
    // Rook d2 with its own pawn on d3: no vertical wrap (can't go d1 -> d8).
    let mut pos = robotic_vs_classic("4k3/8/8/8/8/3P4/3R4/4K3 w - - 0 1");
    assert!(!has_move(&mut pos, "d2d8"));
    // Bishop d2: diagonal only, 3 squares, never straight, no wrap.
    let mut pos = robotic_vs_classic("4k3/8/8/8/8/3P4/3B4/4K3 w - - 0 1");
    assert!(has_move(&mut pos, "d2g5") && !has_move(&mut pos, "d2h6") && has_move(&mut pos, "d2a5") && has_move(&mut pos, "d2c1"));
    let mut pos = robotic_vs_classic("4k3/8/8/8/8/8/8/B3K3 w - - 0 1");
    assert!(has_move(&mut pos, "a1d4") && !has_move(&mut pos, "a1e5"), "3 squares, not 4");
    assert!(!has_move(&mut pos, "d2d1") && !has_move(&mut pos, "d2a2"), "never straight");
    // Bishop h3 can't wrap diagonally to a4.
    let mut pos = robotic_vs_classic("4k3/8/8/8/8/7B/8/4K3 w - - 0 1");
    assert!(!has_move(&mut pos, "h3a4"));
}

#[test]
fn queen_wraps_sideways_and_reaches_three_diagonally() {
    let mut pos = robotic_vs_classic("4k3/8/8/8/8/8/8/Q3K3 w - - 0 1");
    assert!(has_move(&mut pos, "a1d4") && !has_move(&mut pos, "a1e5"), "3 squares diagonally");
    assert!(has_move(&mut pos, "a1a8"), "unlimited straight");
    // Queen e4, own pawn d4: going right wraps f4 g4 h4 -> a4 b4 c4.
    let mut pos = robotic_vs_classic("4k3/8/8/8/3PQ3/8/8/4K3 w - - 0 1");
    assert!(has_move(&mut pos, "e4a4") && has_move(&mut pos, "e4c4"), "sideways wrap");
    // Diagonals don't wrap: from h3, up-right would come back on a4.
    let mut pos = robotic_vs_classic("4k3/8/8/8/8/7Q/8/4K3 w - - 0 1");
    assert!(!has_move(&mut pos, "h3a4"));
    // No vertical wrap: from h1 with own pawn h2, no way to h8.
    let mut pos = robotic_vs_classic("4k3/8/8/8/8/8/7P/4K2Q w - - 0 1");
    assert!(!has_move(&mut pos, "h1h8"));
}
#[test]
fn wrapping_range_cap_counts_across_the_edge() {
    // A custom rook capped at 3: from f4 (own pawn on e4) it goes g4, h4, a4 (wrap) and stops.
    use engine::rules::{MoveMode::Both, PieceDef, orthogonal};
    let mut army = variants::robotic_army();
    for p in &mut army.pieces {
        if p.symbol == 'R' {
            *p = PieceDef::new("Rook", 'R', 500).wrapping_rider(orthogonal(), Some(3), true, false, Both);
        }
    }
    let rules = variants::matchup(army, variants::classic_army(), Setup::Standard).unwrap();
    let mut pos = Position::from_fen(rules, "4k3/8/8/8/4PR2/8/8/4K3 w - - 0 1").unwrap();
    let r: Vec<String> = moves_from(&mut pos, "f4").into_iter().filter(|m| m.ends_with('4')).collect();
    assert_eq!(r, ["f4a4", "f4g4", "f4h4"]);
}
#[test]
fn knight_jumps_one_or_two_diagonally() {
    // Own pawn on e5 doesn't block the jump to f6.
    let mut pos = robotic_vs_classic("4k3/8/8/4P3/3N4/8/8/4K3 w - - 0 1");
    let n = moves_from(&mut pos, "d4");
    assert!(n.contains(&"d4f6".to_string()), "jumps 2 squares diagonally");
    assert!(!n.contains(&"d4g7".to_string()), "not 3");
    assert!(!n.contains(&"d4e6".to_string()), "no classic knight jump");
    assert_eq!(n.len(), 7, "{n:?}");
}

#[test]
fn opening_position() {
    let rules = variants::matchup_by_name("Robotic", "Classic", Setup::Standard).unwrap();
    let mut pos = rules.start_position();
    let fen = pos.to_fen();
    assert!(fen.ends_with("RNBQKBNR w kq - 0 1"), "standard layout, no castling for Robotic: {fen}");
    // Only pawns and knights can move: nothing wraps vertically,
    // and sideways wraps land on their own pieces.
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

#[test]
fn pawns_self_destruct_when_they_capture() {
    let mut pos = robotic_vs_classic("4k3/8/8/3n4/4P3/8/8/4K3 w - - 0 1");
    let before = pos.to_fen();
    let m = pos.parse_uci("e4d5").unwrap();
    pos.make_move(m);
    assert!(pos.hash_is_consistent());
    assert!(pos.to_fen().starts_with("4k3/8/8/8/8/8/8/4K3 "), "both pieces gone: {}", pos.to_fen());
    pos.unmake_move();
    assert_eq!(pos.to_fen(), before);
    // A capture onto the last rank doesn't promote: just one move, and nothing is left.
    let mut pos = robotic_vs_classic("2r1k3/1P6/8/8/8/8/8/4K3 w - - 0 1");
    let caps: Vec<String> = moves_from(&mut pos, "b7").into_iter().filter(|m| m.starts_with("b7c8")).collect();
    assert_eq!(caps, ["b7c8"]);
    // Plain pushes still promote.
    assert!(has_move(&mut pos, "b7b8q"));
}

#[test]
fn self_destructing_pawn_striking_armour_is_lost_too() {
    let rules = variants::matchup_by_name("Robotic", "Geologic", Setup::Standard).unwrap();
    let mut pos = Position::from_fen(Arc::clone(&rules), "4k3/8/8/3n4/4P3/8/8/4K3 w - - 0 1").unwrap();
    let m = pos.parse_uci("e4d5").unwrap();
    pos.make_move(m);
    assert!(pos.hash_is_consistent());
    assert!(pos.to_fen().starts_with("4k3/8/8/3p4/8/8/8/4K3 "), "knight cracks, pawn gone: {}", pos.to_fen());
}
