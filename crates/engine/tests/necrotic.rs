//! Necrotic army rules: Q/R/B capped at 5 squares; knight, king and pawns are normal
//! (pawns promote). Respawn: any captured necrotic piece except king and pawns rises again as an
//! necrotic pawn on its own second rank, same file, if that square is empty.
//!
//! The conversion mechanic (Necrotic's earlier rule) is still in the engine; it is
//! covered here with a custom "vampire" army.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use engine::rules::{Army, Conversion};
use engine::search::{self, SearchLimits};
use engine::variants::{self, Setup};
use engine::{Color, MoveFlag, Position};

/// White = Necrotic, Black = `black`.
fn necrotic_vs(black: &str, fen: &str) -> Position {
    let rules = variants::matchup_by_name("Necrotic", black, Setup::Standard).unwrap();
    Position::from_fen(Arc::clone(&rules), fen).unwrap()
}

/// White = Classic, Black = Necrotic.
fn classic_vs_necrotic(fen: &str) -> Position {
    let rules = variants::matchup_by_name("Classic", "Necrotic", Setup::Standard).unwrap();
    Position::from_fen(Arc::clone(&rules), fen).unwrap()
}

fn board(pos: &Position) -> String {
    pos.to_fen().split(' ').next().unwrap().to_string()
}

fn piece_count(pos: &Position) -> usize {
    board(pos).chars().filter(|c| c.is_ascii_alphabetic()).count()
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

// ---------------------------------------------------------------------------
// Respawn
// ---------------------------------------------------------------------------

#[test]
fn captured_knight_rises_as_a_pawn_on_its_file() {
    let mut pos = necrotic_vs("Classic", "3rk3/8/8/3N4/8/8/8/4K3 b - - 0 1");
    let before = pos.to_fen();
    play(&mut pos, "d8d5");
    assert_eq!(board(&pos), "4k3/8/8/3r4/8/8/3P4/4K3", "a pawn rose on d2");
    assert_eq!(army_of(&pos, "d2"), "Necrotic");
    pos.unmake_move();
    assert_eq!(pos.to_fen(), before, "unmake removes the risen pawn");
}

#[test]
fn black_necrotic_rise_on_their_own_second_rank() {
    let mut pos = classic_vs_necrotic("4k3/8/8/8/3b4/8/8/3RK3 w - - 0 1");
    play(&mut pos, "d1d4");
    assert_eq!(board(&pos), "4k3/3p4/8/8/3R4/8/8/4K3", "bishop rose as a pawn on d7");
}

#[test]
fn own_piece_on_the_grave_means_the_piece_stays_dead() {
    // Own rook on d2 occupies the grave.
    let mut pos = necrotic_vs("Classic", "3rk3/8/8/3N4/8/8/3R4/4K3 b - - 0 1");
    play(&mut pos, "d8d5");
    assert_eq!(board(&pos), "4k3/8/8/3r4/8/8/3R4/4K3");
    // Captured on the grave square itself: the pawn rises under the capturer and
    // destroys it.
    let mut pos = necrotic_vs("Classic", "3rk3/8/8/8/8/8/3B4/4K3 b - - 0 1");
    play(&mut pos, "d8d2");
    assert_eq!(board(&pos), "4k3/8/8/8/8/8/3P4/4K3");
}

#[test]
fn every_piece_but_pawns_respawns() {
    for (piece, rises) in [('Q', true), ('R', true), ('B', true), ('N', true), ('P', false)] {
        let fen = format!("3rk3/8/8/3{piece}4/8/8/8/4K3 b - - 0 1");
        let mut pos = necrotic_vs("Classic", &fen);
        let n = piece_count(&pos);
        play(&mut pos, "d8d5");
        let expected = if rises { n } else { n - 1 };
        assert_eq!(piece_count(&pos), expected, "{piece}: rises = {rises}");
    }
}

// ---------------------------------------------------------------------------
// Roster
// ---------------------------------------------------------------------------

#[test]
fn sliders_reach_four_squares() {
    let mut pos = necrotic_vs("Classic", "4k3/8/8/8/8/8/1Q6/7K w - - 0 1");
    let q = moves_from(&mut pos, "b2");
    assert!(q.contains(&"b2f6".to_string()) && !q.contains(&"b2g7".to_string()), "{q:?}");
}

#[test]
fn pawns_promote() {
    let mut pos = necrotic_vs("Classic", "4k3/1P6/8/8/8/8/8/4K3 w - - 0 1");
    assert_eq!(moves_from(&mut pos, "b7"), ["b7b8b", "b7b8n", "b7b8q", "b7b8r"]);
    play(&mut pos, "b7b8q");
    assert_eq!(army_of(&pos, "b8"), "Necrotic");
}

#[test]
fn king_captures_normally_and_cannot_take_protected_pieces() {
    let mut pos = necrotic_vs("Classic", "4k3/8/8/8/8/8/3r4/4K3 w - - 0 1");
    play(&mut pos, "e1d2");
    assert_eq!(board(&pos), "4k3/8/8/8/8/8/3K4/8");
    let mut pos = necrotic_vs("Classic", "4k3/8/8/8/8/8/3q4/3rK3 w - - 0 1");
    assert!(pos.in_check(Color::White));
    assert!(pos.legal_moves().is_empty(), "checkmate");
}

#[test]
fn opening_position() {
    let rules = variants::matchup_by_name("Necrotic", "Classic", Setup::Standard).unwrap();
    let mut pos = rules.start_position();
    assert!(pos.to_fen().ends_with("RNBQKBNR w kq - 0 1"), "no castling for Necrotic");
    assert_eq!(pos.legal_moves().len(), 20, "same opening moves as classic");
}

// ---------------------------------------------------------------------------
// Conversion mechanic (custom vampire army)
// ---------------------------------------------------------------------------

/// Necrotic with converting pawns (the earlier Necrotic rule).
fn vampires(mode: Conversion) -> Army {
    let mut army = variants::necrotic_army();
    for p in &mut army.pieces {
        if p.symbol == 'P' {
            p.converts = Some(mode);
        }
    }
    army
}

fn vampires_vs(black: Army, fen: &str) -> Position {
    let rules = variants::matchup(vampires(Conversion::Transform), black, Setup::Standard).unwrap();
    Position::from_fen(rules, fen).unwrap()
}

#[test]
fn conversion_transforms_the_pawn_into_what_it_captures() {
    let mut pos = vampires_vs(variants::classic_army(), "4k3/8/8/3n4/4P3/8/8/4K3 w - - 0 1");
    let before = pos.to_fen();
    let m = pos.parse_uci("e4d5").unwrap();
    assert_eq!(m.flag, MoveFlag::Convert);
    assert!(pos.move_name(m).ends_with("(transforms)"), "{}", pos.move_name(m));
    play(&mut pos, "e4d5");
    assert_eq!(board(&pos), "4k3/8/8/3N4/8/8/8/4K3");
    assert_eq!(army_of(&pos, "d5"), "Necrotic");
    pos.unmake_move();
    assert_eq!(pos.to_fen(), before);
    // Pawn takes pawn is a plain capture.
    let mut pos = vampires_vs(variants::classic_army(), "4k3/8/8/3p4/4P3/8/8/4K3 w - - 0 1");
    assert_eq!(pos.parse_uci("e4d5").unwrap().flag, MoveFlag::Normal);
}

#[test]
fn conversion_beats_armour() {
    let mut pos = vampires_vs(variants::geologic_army(), "4k3/8/8/3n4/4P3/8/8/4K3 w - - 0 1");
    assert_eq!(pos.parse_uci("e4d5").unwrap().flag, MoveFlag::Convert);
    play(&mut pos, "e4d5");
    assert_eq!(board(&pos), "4k3/8/8/3N4/8/8/8/4K3");
}

#[test]
fn stay_put_conversion_converts_the_victim_in_place() {
    let rules = variants::matchup(vampires(Conversion::StayPut), variants::classic_army(), Setup::Standard).unwrap();
    let mut pos = Position::from_fen(rules, "4k3/8/8/3n4/4P3/8/8/4K3 w - - 0 1").unwrap();
    play(&mut pos, "e4d5");
    assert_eq!(board(&pos), "4k3/8/8/3N4/4P3/8/8/4K3");
}

// ---------------------------------------------------------------------------
// Consistency
// ---------------------------------------------------------------------------

/// Plays a random game (preferring captures half the time, so respawns and
/// conversions come up), checking hashing, unmake and attack detection. Returns
/// (respawns, conversions) seen.
fn random_game(white: Army, black: Army, seed: u64) -> (usize, usize) {
    let name = format!("{} vs {}", white.name, black.name);
    let rules = variants::matchup(white, black, Setup::Standard).unwrap();
    let mut pos = rules.start_position();
    let mut seed = seed;
    let (mut respawns, mut converts) = (0, 0);
    for _ in 0..400 {
        let moves = pos.legal_moves();
        if moves.is_empty() {
            break;
        }
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let captures: Vec<_> = moves.iter().copied().filter(|m| pos.piece_at(m.to).is_some()).collect();
        let pick = if seed.is_multiple_of(2) && !captures.is_empty() {
            captures[(seed >> 40) as usize % captures.len()]
        } else {
            moves[(seed >> 33) as usize % moves.len()]
        };
        let before = pos.to_fen();
        let n = piece_count(&pos);
        let is_capture = pos.piece_at(pick.to).is_some();
        pos.make_move(pick);
        assert!(pos.hash_is_consistent(), "{name}: hash drift");
        if pick.flag == MoveFlag::Convert {
            converts += 1;
        } else if is_capture && matches!(pick.flag, MoveFlag::Normal | MoveFlag::Promotion(_)) && piece_count(&pos) == n {
            respawns += 1;
        }
        pos.unmake_move();
        assert_eq!(pos.to_fen(), before, "{name}: unmake mismatch");
        pos.make_move(pick);

        let us = pos.side_to_move();
        let king = pos.royal_squares(us)[0];
        let attacked = pos.is_attacked(king, us.opposite());
        let mut flipped = pos.clone();
        flipped.set_side_to_move_for_testing(us.opposite());
        let mut pseudo = Vec::new();
        flipped.pseudo_moves(&mut pseudo);
        assert_eq!(attacked, pseudo.iter().any(|m| m.to == king), "{name}: {}", pos.to_fen());
    }
    (respawns, converts)
}

#[test]
fn random_games_are_consistent_against_every_army() {
    for opponent in variants::ARMY_NAMES {
        let other = || variants::army(opponent).unwrap();
        let mut respawns = 0;
        for seed in [7, 11, 13] {
            respawns += random_game(variants::necrotic_army(), other(), seed).0;
            respawns += random_game(other(), variants::necrotic_army(), seed).0;
        }
        assert!(respawns > 0, "Necrotic vs {opponent}: respawn never came up");
    }
}

#[test]
fn random_games_with_conversion_are_consistent() {
    for opponent in ["Classic", "Geologic"] {
        let other = || variants::army(opponent).unwrap();
        let mut converts = 0;
        for seed in [7, 11] {
            converts += random_game(vampires(Conversion::Transform), other(), seed).1;
            converts += random_game(other(), vampires(Conversion::Transform), seed).1;
        }
        assert!(converts > 0, "vampires vs {opponent}: conversion never came up");
    }
}

#[test]
fn cpu_can_search_necrotic_positions() {
    let rules = variants::matchup_by_name("Necrotic", "Classic", Setup::Standard).unwrap();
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

#[test]
fn rising_pawn_crushes_an_enemy_piece_on_its_square() {
    // Black (Necrotic) knight e4, white rook e1 takes it; a white bishop sits on e7, the
    // Necrotic pawn's square: the pawn rises there and the bishop is destroyed.
    let mut pos = classic_vs_necrotic("4k3/4B3/8/8/4n3/8/8/4RK2 w - - 0 1");
    let before = pos.to_fen();
    play(&mut pos, "e1e4");
    assert_eq!(board(&pos), "4k3/4p3/8/8/4R3/8/8/5K2");
    pos.unmake_move();
    assert_eq!(pos.to_fen(), before, "unmake restores the crushed piece");
}

#[test]
fn rising_pawn_crushes_the_capturer_itself() {
    // The Necrotic knight stands on its own second rank (e7); capturing it there means
    // the pawn rises under the capturer.
    let mut pos = classic_vs_necrotic("4k3/4n3/8/8/8/8/8/4RK2 w - - 0 1");
    let before = pos.to_fen();
    play(&mut pos, "e1e7");
    assert_eq!(board(&pos), "4k3/4p3/8/8/8/8/8/5K2");
    pos.unmake_move();
    assert_eq!(pos.to_fen(), before);
}

#[test]
fn a_capture_that_would_crush_your_own_king_is_illegal() {
    // White king on e7, the pawn's square for the e-file: White can't take the
    // Necrotic knight on e5 (the rising pawn would destroy the king), but can take a pawn.
    let mut pos = classic_vs_necrotic("k7/4K3/8/3pn3/8/8/8/4R3 w - - 0 1");
    assert!(pos.parse_uci("e1e5").is_none(), "would crush the king");
    assert!(pos.parse_uci("e7d6").is_some() && pos.parse_uci("e1e2").is_some());
    let mut pos = classic_vs_necrotic("k7/4K3/8/3p4/8/8/8/3R4 w - - 0 1");
    assert!(pos.parse_uci("d1d5").is_some(), "pawns don't respawn, so taking one is fine");
}

#[test]
fn a_capture_whose_risen_pawn_would_check_you_is_illegal() {
    // White king d6; the pawn rising on e7 would attack d6, so Rxe4 is illegal.
    let mut pos = classic_vs_necrotic("k7/8/3K4/8/4n3/8/8/4R3 w - - 0 1");
    assert!(pos.parse_uci("e1e4").is_none());
}

#[test]
fn rising_pawn_only_cracks_armour_and_does_not_rise() {
    // Necrotic (White) knight e4, taken by the Geologic rook from e6; a Geologic rook stands
    // on e2, where the pawn would rise: it cracks into a pawn and nothing rises.
    let mut pos = necrotic_vs("Geologic", "4k3/8/4r3/8/4N3/8/4r3/K7 b - - 0 1");
    let before = pos.to_fen();
    play(&mut pos, "e6e4");
    assert_eq!(board(&pos), "4k3/8/8/8/4r3/8/4p3/K7");
    pos.unmake_move();
    assert_eq!(pos.to_fen(), before);
    // Captured on the grave square itself: the Geologic capturer cracks where it stands.
    let mut pos = necrotic_vs("Geologic", "4k3/8/8/8/4r3/8/4N3/K7 b - - 0 1");
    play(&mut pos, "e4e2");
    assert_eq!(board(&pos), "4k3/8/8/8/8/8/4p3/K7");
}
