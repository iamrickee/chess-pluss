//! Perft: count leaf nodes of the legal move tree. The standard way to verify
//! a move generator against known-correct numbers.

use crate::position::Position;

pub fn perft(pos: &mut Position, depth: u32) -> u64 {
    if depth == 0 {
        return 1;
    }
    let moves = pos.legal_moves();
    if depth == 1 {
        return moves.len() as u64;
    }
    let mut total = 0;
    for m in moves {
        pos.make_move(m);
        total += perft(pos, depth - 1);
        pos.unmake_move();
    }
    total
}

/// Per-root-move breakdown, for diffing against another engine when a count is off.
pub fn divide(pos: &mut Position, depth: u32) -> Vec<(String, u64)> {
    let mut out = Vec::new();
    for m in pos.legal_moves() {
        let name = pos.move_uci(m);
        pos.make_move(m);
        let n = if depth > 1 { perft(pos, depth - 1) } else { 1 };
        pos.unmake_move();
        out.push((name, n));
    }
    out.sort();
    out
}
