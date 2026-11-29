//! Generic evaluation. Works for any army: it only uses piece values and a few
//! board-shape heuristics. Ruleset-specific terms can be layered on later.

use crate::position::Position;
use crate::types::Color;

/// Below this much non-pawn material, royals are encouraged to centralise.
const ENDGAME_MATERIAL: i32 = 1500;

/// An unused Demonic double move: worth about a minor piece, so the CPU keeps it
/// until spending it wins more than that (tune via tournaments).
const DOUBLE_MOVE_BONUS: i32 = 300;

/// Score in centipawns from the side to move's point of view.
pub fn evaluate(pos: &Position) -> i32 {
    let r = pos.rules();
    let (w, h) = (r.width() as i32, r.height() as i32);

    let mut material = [0i32; 2];
    for (_, p) in pos.pieces() {
        let d = &r.piece(p.kind).def;
        if !d.royal && d.promotion.is_none() && d.symbol != 'P' {
            material[p.color.index()] += d.value;
        }
    }

    let mut score = [0i32; 2];
    for (sq, p) in pos.pieces() {
        let d = &r.piece(p.kind).def;
        let file = r.file(sq) as i32;
        let rank = r.rank(sq) as i32;
        let rel_rank = r.relative_rank(sq, p.color) as i32;
        // 0 in the corners, up to (w + h - 2) - 2 in the centre.
        let centrality = (w - 1 + h - 1) - ((2 * file - (w - 1)).abs() + (2 * rank - (h - 1)).abs());

        let mut v = d.value;
        if d.royal {
            if material[p.color.opposite().index()] < ENDGAME_MATERIAL {
                v += centrality * 3;
            } else {
                v -= centrality * 2;
            }
        } else if d.promotion.is_some() {
            v += rel_rank * rel_rank * 2 + centrality;
        } else if d.symbol == 'P' {
            // Pawns that can't promote: advancing is worth little in itself.
            v += rel_rank * 2 + centrality;
        } else {
            v += centrality * 3;
        }
        score[p.color.index()] += v;
    }

    for c in Color::ALL {
        if pos.double_move_available(c) {
            score[c.index()] += DOUBLE_MOVE_BONUS;
        }
    }

    let s = score[0] - score[1];
    if pos.side_to_move() == Color::White { s } else { -s }
}
