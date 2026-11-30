//! Geologic army rules: short range (Q/R/B 2 squares, knight jumps exactly 2 diagonally), pawns with
//! no double step, and armour: capturing a geologic Q/R/B/N demotes it to a pawn and
//! the attacker bounces back to the last square before contact.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use engine::perft::perft;
use engine::search::{self, SearchLimits};
use engine::variants::{self, Setup};
use engine::{Color, MoveFlag, Position};

/// White = Classic, Black = Geologic.
fn classic_vs_geologic(fen: &str) -> Position {
    let rules = variants::matchup_by_name("Classic", "Geologic", Setup::Standard).unwrap();
    Position::from_fen(Arc::clone(&rules), fen).unwrap()
}

/// White = Geologic, Black = Classic.
fn geologic_vs_classic(fen: &str) -> Position {
    let rules = variants::matchup_by_name("Geologic", "Classic", Setup::Standard).unwrap();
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

#[test]
fn slider_hitting_armour_demotes_and_bounces_back() {
    // Classic rook a1 attacks the geologic rook on a5.
    let mut pos = classic_vs_geologic("4k3/8/8/r7/8/8/8/R3K3 w - - 0 1");
    let before = pos.to_fen();
    let m = pos.parse_uci("a1a5").unwrap();
    let a4 = pos.rules().parse_square("a4").unwrap();
    assert_eq!(m.flag, MoveFlag::Strike { bounce: a4 }, "bounces to a4");
    play(&mut pos, "a1a5");
    assert_eq!(board(&pos), "4k3/8/8/p7/R7/8/8/4K3", "rook stops on a4, a5 is now a pawn");
    pos.unmake_move();
    assert_eq!(pos.to_fen(), before, "unmake restores everything");
}

#[test]
fn adjacent_attacker_stays_put() {
    let mut pos = classic_vs_geologic("4k3/8/8/r7/R7/8/8/4K3 w - - 0 1");
    play(&mut pos, "a4a5");
    assert_eq!(board(&pos), "4k3/8/8/p7/R7/8/8/4K3");
}

#[test]
fn leapers_and_pawns_stay_on_their_square() {
    // Knight b3 hits the geologic bishop on a5: knight stays on b3.
    let mut pos = classic_vs_geologic("4k3/8/8/b7/8/1N6/8/4K3 w - - 0 1");
    play(&mut pos, "b3a5");
    assert_eq!(board(&pos), "4k3/8/8/p7/8/1N6/8/4K3");
    // Pawn b7 hits the geologic rook on a8: no promotion, the pawn stays on b7.
    let mut pos = classic_vs_geologic("r3k3/1P6/8/8/8/8/8/4K3 w - - 0 1");
    let hits: Vec<String> = moves_from(&mut pos, "b7").into_iter().filter(|m| m.starts_with("b7a8")).collect();
    assert_eq!(hits, ["b7a8"], "one strike move, no promotion choices");
    play(&mut pos, "b7a8");
    assert_eq!(board(&pos), "p3k3/1P6/8/8/8/8/8/4K3");
}

#[test]
fn second_hit_captures_the_demoted_pawn() {
    let mut pos = classic_vs_geologic("4k3/8/8/r7/8/8/8/R3K3 w - - 0 1");
    play(&mut pos, "a1a5"); // rook to a4, a5 demoted
    play(&mut pos, "e8d8");
    play(&mut pos, "a4a5"); // pawns have no armour
    assert_eq!(board(&pos), "3k4/8/8/R7/8/8/8/4K3");
}

#[test]
fn robotic_wrap_strikes_straight_across_the_edge() {
    let rules = variants::matchup_by_name("Robotic", "Geologic", Setup::Standard).unwrap();
    // Robot rook g4, own pawn f4 blocks the direct path; geologic rook sits on a4,
    // right across the edge: strike it and bounce back to h4.
    let mut pos = Position::from_fen(Arc::clone(&rules), "4k3/8/8/8/r4PR1/8/8/4K3 w - - 0 1").unwrap();
    let h4 = rules.parse_square("h4").unwrap();
    assert_eq!(pos.parse_uci("g4a4").unwrap().flag, MoveFlag::Strike { bounce: h4 });
    play(&mut pos, "g4a4");
    assert_eq!(board(&pos), "4k3/8/8/8/p4P1R/8/8/4K3");
    // With a4 empty and the geologic rook on b4: pass a4, strike b4, bounce to a4.
    let mut pos = Position::from_fen(Arc::clone(&rules), "4k3/8/8/8/1r3PR1/8/8/4K3 w - - 0 1").unwrap();
    let a4 = rules.parse_square("a4").unwrap();
    assert_eq!(pos.parse_uci("g4b4").unwrap().flag, MoveFlag::Strike { bounce: a4 });
    play(&mut pos, "g4b4");
    assert_eq!(board(&pos), "4k3/8/8/8/Rp3P2/8/8/4K3");
}

#[test]
fn kings_crack_armour_from_beside_or_behind_only() {
    // A king's strike leaves it where it is, and the cracked pawn captures forward:
    // the king can't crack the knight in front of it (e5, which would then check it),
    // but can crack the one behind it (e3).
    let mut pos = classic_vs_geologic("k7/8/8/4n3/4K3/4n3/8/8 w - - 0 1");
    assert!(pos.parse_uci("e4e5").is_none(), "the cracked pawn would give check");
    let e4 = pos.rules().parse_square("e4").unwrap();
    assert_eq!(pos.parse_uci("e4e3").unwrap().flag, MoveFlag::Strike { bounce: e4 });
    play(&mut pos, "e4e3");
    assert_eq!(board(&pos), "k7/8/8/4n3/4K3/4p3/8/8");
}

#[test]
fn king_is_not_armoured() {
    let pos = classic_vs_geologic("4k3/8/8/8/8/8/8/4R1K1 b - - 0 1");
    assert!(pos.in_check(Color::Black));
}

#[test]
fn short_range_movement() {
    let mut pos = geologic_vs_classic("4k3/8/8/8/3R4/8/8/4K3 w - - 0 1");
    assert_eq!(moves_from(&mut pos, "d4").len(), 8, "rook: 2 squares each way");
    let mut pos = geologic_vs_classic("4k3/8/8/8/3B4/8/8/4K3 w - - 0 1");
    assert_eq!(moves_from(&mut pos, "d4").len(), 8, "bishop: 2 squares each way");
    let mut pos = geologic_vs_classic("4k3/8/8/8/3Q4/8/8/4K3 w - - 0 1");
    assert_eq!(moves_from(&mut pos, "d4").len(), 16, "queen: 2 squares each way");
    // Knight: exactly 2 diagonally, jumping over blockers (own pawn on e5 doesn't stop d4-f6).
    let mut pos = geologic_vs_classic("4k3/8/8/4P3/3N4/8/8/4K3 w - - 0 1");
    assert_eq!(moves_from(&mut pos, "d4"), ["d4b2", "d4b6", "d4f2", "d4f6"], "knight jumps 2 diagonally, never 1");
    let mut pos = geologic_vs_classic("4k3/8/8/8/8/8/3P4/4K3 w - - 0 1");
    assert_eq!(moves_from(&mut pos, "d2"), ["d2d3"], "no double step, no step back");
}

#[test]
fn pawns_capture_straight_ahead_and_diagonally_forward() {
    // Pawn d4; black knights on c5, d5, e5 ahead and c3, e3 behind.
    let mut pos = geologic_vs_classic("4k3/8/8/2nnn3/3P4/2n1n3/8/4K3 w - - 0 1");
    assert_eq!(moves_from(&mut pos, "d4"), ["d4c5", "d4d5", "d4e5"], "captures forward three ways, never backwards");
    // With d5 empty it just steps.
    let mut pos = geologic_vs_classic("4k3/8/8/8/3P4/2n1n3/8/4K3 w - - 0 1");
    assert_eq!(moves_from(&mut pos, "d4"), ["d4d5"]);
}
#[test]
fn demoted_pawn_can_promote_again() {
    let mut pos = geologic_vs_classic("4k3/1P6/8/8/8/8/8/4K3 w - - 0 1");
    assert_eq!(moves_from(&mut pos, "b7").len(), 4, "promotes to Q, R, B or N");
}

#[test]
fn opening_position() {
    let rules = variants::matchup_by_name("Geologic", "Classic", Setup::Standard).unwrap();
    let mut pos = rules.start_position();
    assert!(pos.to_fen().ends_with("RBNQKNBR w kq - 0 1"), "knights and bishops swapped, no castling: {}", pos.to_fen());
    assert_eq!(perft(&mut pos, 1), 12, "8 single pawn steps + knights c1-a3, c1-e3, f1-d3, f1-h3");
    let before = pos.to_fen();
    assert!(perft(&mut pos, 3) > 0);
    assert_eq!(pos.to_fen(), before);
}

/// Random games: hashing stays consistent, unmake restores exactly, and attack
/// detection agrees with move generation, for Geologic against every movement style.
#[test]
fn random_games_are_consistent_against_every_army() {
    for opponent in ["Classic", "Angelic", "Robotic", "Geologic"] {
        let rules = variants::matchup_by_name(opponent, "Geologic", Setup::Standard).unwrap();
        let mut pos = rules.start_position();
        let mut seed = 5u64;
        let mut strikes = 0;
        for _ in 0..400 {
            let moves = pos.legal_moves();
            if moves.is_empty() {
                break;
            }
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            // Prefer strikes when available so armour gets exercised.
            let pick = moves
                .iter()
                .copied()
                .find(|m| matches!(m.flag, MoveFlag::Strike { .. }) && seed.is_multiple_of(3))
                .unwrap_or(moves[(seed >> 33) as usize % moves.len()]);
            if matches!(pick.flag, MoveFlag::Strike { .. }) {
                strikes += 1;
            }
            let before = pos.to_fen();
            pos.make_move(pick);
            assert!(pos.hash_is_consistent(), "{opponent}: hash drift");
            pos.unmake_move();
            assert_eq!(pos.to_fen(), before, "{opponent}: unmake mismatch");
            pos.make_move(pick);

            let us = pos.side_to_move();
            let king = pos.royal_squares(us)[0];
            let attacked = pos.is_attacked(king, us.opposite());
            let mut flipped = pos.clone();
            flipped.set_side_to_move_for_testing(us.opposite());
            let mut pseudo = Vec::new();
            flipped.pseudo_moves(&mut pseudo);
            assert_eq!(attacked, pseudo.iter().any(|m| m.to == king), "{opponent}: {}", pos.to_fen());
        }
        assert!(strikes > 0, "{opponent}: armour never came up");
    }
}

#[test]
fn cpu_can_search_geologic_positions() {
    let rules = variants::matchup_by_name("Classic", "Geologic", Setup::Standard).unwrap();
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
fn reach_shows_an_opponents_moves() {
    // White to move; the black geologic knight on d5 could jump to b3, f3, b7 or f7.
    let pos = classic_vs_geologic("4k3/8/8/3n4/8/8/8/4K3 w - - 0 1");
    let d5 = pos.rules().parse_square("d5").unwrap();
    let mut r: Vec<String> = pos.reach(d5).iter().map(|&m| pos.move_uci(m)).collect();
    r.sort();
    assert_eq!(r, ["d5b3", "d5b7", "d5f3", "d5f7"]);
    assert_eq!(pos.side_to_move(), Color::White, "reach doesn't change the position");
}
