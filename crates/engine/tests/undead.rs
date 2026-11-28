//! Undead army rules: Q/R/B capped at 4 squares, normal knight and king. Undead pawns
//! can't capture pawns; capturing any other piece transforms the pawn into the undead
//! piece with the same symbol. Undead pawns never promote. Armour beats conversion.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use engine::rules::Conversion;
use engine::search::{self, SearchLimits};
use engine::variants::{self, Setup};
use engine::{Color, MoveFlag, Position};

/// White = Undead, Black = `black`.
fn undead_vs(black: &str, fen: &str) -> Position {
    let rules = variants::matchup_by_name("Undead", black, Setup::Standard).unwrap();
    Position::from_fen(Arc::clone(&rules), fen).unwrap()
}

fn board(pos: &Position) -> String {
    pos.to_fen().split(' ').next().unwrap().to_string()
}

fn play(pos: &mut Position, uci: &str) {
    let m = pos.parse_uci(uci).unwrap_or_else(|| panic!("{uci} is not legal in {}", pos.to_fen()));
    pos.make_move(m);
    assert!(pos.hash_is_consistent());
}

fn moves_from(pos: &mut Position, from: &str) -> Vec<String> {
    let moves = pos.legal_moves();
    let mut v: Vec<String> = moves.iter().map(|&m| pos.move_uci(m)).filter(|u| u.starts_with(from)).collect();
    v.sort();
    v
}

fn army_of(pos: &Position, sq: &str) -> String {
    let p = pos.piece_at(pos.rules().parse_square(sq).unwrap()).unwrap();
    pos.rules().army(p.color).name.clone()
}

#[test]
fn pawn_transforms_into_what_it_captures() {
    let mut pos = undead_vs("Classic", "4k3/8/8/3n4/4P3/8/8/4K3 w - - 0 1");
    let before = pos.to_fen();
    let m = pos.parse_uci("e4d5").unwrap();
    assert_eq!(m.flag, MoveFlag::Convert);
    assert!(pos.move_name(m).ends_with("(transforms)"), "{}", pos.move_name(m));
    play(&mut pos, "e4d5");
    assert_eq!(board(&pos), "4k3/8/8/3N4/8/8/8/4K3", "the pawn became a white knight on d5");
    assert_eq!(army_of(&pos, "d5"), "Undead");
    pos.unmake_move();
    assert_eq!(pos.to_fen(), before);
}

#[test]
fn transformed_pieces_follow_undead_rules() {
    // Pawn takes a classic queen and becomes an undead queen: 4-square cap.
    let mut pos = undead_vs("Classic", "4k3/8/8/8/8/8/1q5K/P7 w - - 0 1");
    play(&mut pos, "a1b2");
    play(&mut pos, "e8d8");
    let q = moves_from(&mut pos, "b2");
    assert!(q.contains(&"b2f6".to_string()) && !q.contains(&"b2g7".to_string()), "{q:?}");
}

#[test]
fn pawns_cannot_capture_pawns() {
    let mut pos = undead_vs("Classic", "4k3/8/8/3p1p2/4P3/8/8/4K3 w - - 0 1");
    assert_eq!(moves_from(&mut pos, "e4"), ["e4e5"]);
    // Geologic pawns (including demoted pieces) are pawns too.
    let mut pos = undead_vs("Geologic", "4k3/8/8/3p4/4P3/8/8/4K3 w - - 0 1");
    assert_eq!(moves_from(&mut pos, "e4"), ["e4e5"]);
    // Enemy pawns can still capture undead pawns normally.
    let mut pos = undead_vs("Classic", "4k3/8/8/3p4/4P3/8/8/4K3 b - - 0 1");
    play(&mut pos, "d5e4");
    assert_eq!(board(&pos), "4k3/8/8/8/4p3/8/8/4K3");
}

#[test]
fn king_captures_normally_and_cannot_take_protected_pieces() {
    let mut pos = undead_vs("Classic", "4k3/8/8/8/8/8/3r4/4K3 w - - 0 1");
    play(&mut pos, "e1d2");
    assert_eq!(board(&pos), "4k3/8/8/8/8/8/3K4/8");
    // Protected rook giving check: the king can't take it, so this is mate.
    let mut pos = undead_vs("Classic", "4k3/8/8/8/8/8/3q4/3rK3 w - - 0 1");
    assert!(pos.in_check(Color::White));
    assert!(pos.legal_moves().is_empty(), "checkmate");
}

#[test]
fn armour_beats_conversion() {
    // Undead pawn hits a geologic knight: it is demoted, the pawn stays on e4.
    let mut pos = undead_vs("Geologic", "4k3/8/8/3n4/4P3/8/8/4K3 w - - 0 1");
    let m = pos.parse_uci("e4d5").unwrap();
    assert!(matches!(m.flag, MoveFlag::Strike { .. }));
    play(&mut pos, "e4d5");
    assert_eq!(board(&pos), "4k3/8/8/3p4/4P3/8/8/4K3");
}

#[test]
fn pawns_never_promote_but_can_transform_on_the_last_rank() {
    let mut pos = undead_vs("Classic", "r3k3/1P6/8/8/8/8/8/4K3 w - - 0 1");
    assert_eq!(moves_from(&mut pos, "b7"), ["b7a8", "b7b8"], "no promotion choices");
    play(&mut pos, "b7a8");
    assert_eq!(board(&pos), "R3k3/8/8/8/8/8/8/4K3", "became a rook by taking one");
    // A pawn that just walks to the last rank stays a pawn, with no moves.
    let mut pos = undead_vs("Classic", "4k3/1P6/8/8/8/8/8/4K3 w - - 0 1");
    play(&mut pos, "b7b8");
    assert_eq!(board(&pos), "1P2k3/8/8/8/8/8/8/4K3");
    pos.set_side_to_move_for_testing(Color::White);
    assert!(moves_from(&mut pos, "b8").is_empty());
}

#[test]
fn undead_vs_undead_conversion() {
    let mut pos = undead_vs("Undead", "4k3/8/8/3n4/4P3/8/8/4K3 w - - 0 1");
    play(&mut pos, "e4d5");
    assert_eq!(board(&pos), "4k3/8/8/3N4/8/8/8/4K3");
}

#[test]
fn stay_put_variant_converts_the_victim_in_place() {
    // The alternative rule (kept as a one-word switch): the victim changes sides and
    // the pawn stays where it was.
    let mut undead = variants::undead_army();
    for p in &mut undead.pieces {
        if p.symbol == 'P' {
            p.converts = Some(Conversion::StayPut);
        }
    }
    let rules = variants::matchup(undead, variants::classic_army(), Setup::Standard).unwrap();
    let mut pos = Position::from_fen(rules, "4k3/8/8/3n4/4P3/8/8/4K3 w - - 0 1").unwrap();
    play(&mut pos, "e4d5");
    assert_eq!(board(&pos), "4k3/8/8/3N4/4P3/8/8/4K3");
}

#[test]
fn opening_position() {
    let rules = variants::matchup_by_name("Undead", "Classic", Setup::Standard).unwrap();
    let mut pos = rules.start_position();
    assert!(pos.to_fen().ends_with("RNBQKBNR w kq - 0 1"), "no castling for Undead");
    assert_eq!(pos.legal_moves().len(), 20, "same opening moves as classic");
}

/// Random games: hashing stays consistent, unmake restores exactly, and attack
/// detection agrees with move generation, for Undead against every army.
#[test]
fn random_games_are_consistent_against_every_army() {
    for opponent in ["Classic", "Angelic", "Robotic", "Geologic", "Undead"] {
        for undead_white in [true, false] {
            let (w, b) = if undead_white { ("Undead", opponent) } else { (opponent, "Undead") };
            let rules = variants::matchup_by_name(w, b, Setup::Standard).unwrap();
            let mut pos = rules.start_position();
            let mut seed = 7u64;
            let mut converts = 0;
            for _ in 0..400 {
                let moves = pos.legal_moves();
                if moves.is_empty() {
                    break;
                }
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                // Prefer conversions when available so they get exercised.
                let pick = moves
                    .iter()
                    .copied()
                    .find(|m| m.flag == MoveFlag::Convert && seed.is_multiple_of(2))
                    .unwrap_or(moves[(seed >> 33) as usize % moves.len()]);
                if pick.flag == MoveFlag::Convert {
                    converts += 1;
                }
                let before = pos.to_fen();
                pos.make_move(pick);
                assert!(pos.hash_is_consistent(), "{w} vs {b}: hash drift");
                pos.unmake_move();
                assert_eq!(pos.to_fen(), before, "{w} vs {b}: unmake mismatch");
                pos.make_move(pick);

                let us = pos.side_to_move();
                let king = pos.royal_squares(us)[0];
                let attacked = pos.is_attacked(king, us.opposite());
                let mut flipped = pos.clone();
                flipped.set_side_to_move_for_testing(us.opposite());
                let mut pseudo = Vec::new();
                flipped.pseudo_moves(&mut pseudo);
                assert_eq!(attacked, pseudo.iter().any(|m| m.to == king), "{w} vs {b}: {}", pos.to_fen());
            }
            // Geologic pieces are all armoured or pawns, so undead pawns can never convert them.
            if opponent == "Geologic" {
                assert_eq!(converts, 0, "armour always beats conversion");
            } else {
                assert!(converts > 0, "{w} vs {b}: conversion never came up");
            }
        }
    }
}

#[test]
fn cpu_can_search_undead_positions() {
    let rules = variants::matchup_by_name("Undead", "Classic", Setup::Standard).unwrap();
    let mut pos = rules.start_position();
    let stop = AtomicBool::new(false);
    let limits = SearchLimits { max_depth: 3, ..Default::default() };
    for _ in 0..12 {
        let res = search::search(&pos, &limits, &stop);
        let Some(m) = res.best_move else { break };
        assert!(pos.legal_moves().contains(&m));
        pos.make_move(m);
    }
}
