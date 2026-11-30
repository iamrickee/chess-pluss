//! Demonic army rules: a standard roster that may, once per game, move twice in a row
//! (the king is turned upside down to announce it). Sliders reach at most 3 squares. Not while in check; the first of
//! the two moves may not give check. Pawns never promote. No castling, no en passant.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use engine::perft::perft;
use engine::search::{self, SearchLimits};
use engine::variants::{self, Setup};
use engine::{Color, MoveFlag, Position};

/// White = Demonic, Black = Classic.
fn demonic_vs_classic(fen: &str) -> Position {
    let rules = variants::matchup_by_name("Demonic", "Classic", Setup::Standard).unwrap();
    Position::from_fen(Arc::clone(&rules), fen).unwrap()
}

fn play(pos: &mut Position, uci: &str) {
    let m = pos.parse_uci(uci).unwrap_or_else(|| panic!("{uci} is not legal in {}", pos.to_fen()));
    pos.make_move(m);
    assert!(pos.hash_is_consistent());
}

fn has_move(pos: &mut Position, uci: &str) -> bool {
    let moves = pos.legal_moves();
    moves.iter().any(|&m| pos.move_uci(m) == uci)
}

fn doubles(pos: &mut Position) -> usize {
    pos.legal_moves().iter().filter(|m| m.double).count()
}

#[test]
fn opening_offers_every_move_as_a_double() {
    let rules = variants::matchup_by_name("Demonic", "Classic", Setup::Standard).unwrap();
    let mut pos = rules.start_position();
    assert!(pos.to_fen().ends_with("RNBQKBNR w kq - 0 1"), "no castling for Demonic");
    assert_eq!(perft(&mut pos, 1), 40, "20 moves, each also as the start of a double move");
    let before = pos.to_fen();
    assert!(perft(&mut pos, 3) > 0);
    assert_eq!(pos.to_fen(), before);
}

#[test]
fn double_move_keeps_the_turn_and_turns_the_king() {
    let rules = variants::matchup_by_name("Demonic", "Classic", Setup::Standard).unwrap();
    let mut pos = rules.start_position();
    let start = pos.to_fen();
    play(&mut pos, "e2e4*");
    assert_eq!(pos.side_to_move(), Color::White, "still White's turn");
    assert!(pos.king_turned(Color::White));
    assert!(pos.to_fen().ends_with(" 0 1 w"), "FEN records the turned king: {}", pos.to_fen());
    assert_eq!(doubles(&mut pos), 0, "only once per game");
    play(&mut pos, "d2d4");
    assert_eq!(pos.side_to_move(), Color::Black);
    assert_eq!(pos.fullmove_number(), 1);
    play(&mut pos, "e7e5");
    assert_eq!(pos.fullmove_number(), 2);
    assert_eq!(doubles(&mut pos), 0, "the king stays turned for the rest of the game");
    pos.unmake_move();
    pos.unmake_move();
    pos.unmake_move();
    assert_eq!(pos.to_fen(), start, "unmake restores the untouched king");
}

#[test]
fn fen_round_trip_with_a_turned_king() {
    let fen = "4k3/8/8/8/8/8/8/R3K3 w - - 0 1 w";
    let mut pos = demonic_vs_classic(fen);
    assert!(pos.king_turned(Color::White));
    assert_eq!(pos.to_fen(), fen);
    assert!(pos.hash_is_consistent());
    assert_eq!(doubles(&mut pos), 0);
}

#[test]
fn not_allowed_while_in_check() {
    let mut pos = demonic_vs_classic("4r1k1/8/8/8/8/8/8/R3K3 w - - 0 1");
    assert!(pos.in_check(Color::White));
    assert_eq!(doubles(&mut pos), 0);
}

#[test]
fn first_move_may_not_give_check_but_the_second_may() {
    let mut pos = demonic_vs_classic("3k4/8/8/R7/8/8/8/4K3 w - - 0 1");
    assert!(has_move(&mut pos, "a5a8"), "a normal check is fine");
    assert!(!has_move(&mut pos, "a5a8*"), "a double move can't start with a check");
    play(&mut pos, "a5a7*");
    play(&mut pos, "a7a8"); // the second move gives check
    assert!(pos.in_check(Color::Black));
}

#[test]
fn same_piece_can_capture_twice() {
    // Queen takes the knight on a4, then the one on d4. Black's king is on g8, out of
    // the queen's lines from a4, so the first capture is not a check.
    let mut pos = demonic_vs_classic("6k1/8/8/8/n2n4/8/8/3QK3 w - - 0 1");
    play(&mut pos, "d1a4*");
    play(&mut pos, "a4d4");
    assert_eq!(pos.to_fen().split(' ').next().unwrap(), "6k1/8/8/8/3Q4/8/8/4K3");
}

#[test]
fn cpu_uses_the_double_move_to_mate() {
    // Knight steps off the e-file (no check), then Re8 is back-rank mate.
    let mut pos = demonic_vs_classic("7k/4N1pp/4R3/8/8/8/8/6K1 w - - 0 1");
    let stop = AtomicBool::new(false);
    let res = search::search(&pos, &SearchLimits { max_depth: 4, ..Default::default() }, &stop);
    let m = res.best_move.unwrap();
    assert!(m.double, "should spend the double move here, got {m:?}");
    assert!(search::is_mate_score(res.score) && res.score > 0, "{}", res.score);
    pos.make_move(m);
    let second = search::search(&pos, &SearchLimits { max_depth: 3, ..Default::default() }, &stop);
    pos.make_move(second.best_move.unwrap());
    assert!(pos.legal_moves().is_empty() && pos.in_check(Color::Black), "mate: {}", pos.to_fen());
}

#[test]
fn pawns_never_promote() {
    let mut pos = demonic_vs_classic("4k3/1P6/8/8/8/8/8/4K3 w - - 0 1");
    let b7: Vec<_> = pos.legal_moves().into_iter().filter(|m| pos.move_uci(*m).starts_with("b7") && !m.double).collect();
    assert_eq!(b7.len(), 1);
    assert_eq!(b7[0].flag, MoveFlag::Normal);
}

/// Random games: hashing stays consistent, unmake restores exactly, and attack
/// detection agrees with move generation, for Demonic against every army.
#[test]
fn random_games_are_consistent_against_every_army() {
    for opponent in variants::ARMY_NAMES {
        for demonic_white in [true, false] {
            let (w, b) = if demonic_white { ("Demonic", opponent) } else { (opponent, "Demonic") };
            let rules = variants::matchup_by_name(w, b, Setup::Standard).unwrap();
            let mut pos = rules.start_position();
            let mut seed = 3u64;
            let mut used = 0;
            for _ in 0..400 {
                let moves = pos.legal_moves();
                if moves.is_empty() {
                    break;
                }
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                let pick = moves
                    .iter()
                    .copied()
                    .find(|m| m.double && seed.is_multiple_of(7))
                    .unwrap_or(moves[(seed >> 33) as usize % moves.len()]);
                used += pick.double as u32;
                let before = pos.to_fen();
                pos.make_move(pick);
                assert!(pos.hash_is_consistent(), "{w} vs {b}: hash drift");
                pos.unmake_move();
                assert_eq!(pos.to_fen(), before, "{w} vs {b}: unmake mismatch");
                pos.make_move(pick);
                if pick.double {
                    let us = pos.side_to_move();
                    assert!(!pos.in_check(us.opposite()), "{w} vs {b}: double move started with a check");
                }

                let us = pos.side_to_move();
                let king = pos.royal_squares(us)[0];
                let attacked = pos.is_attacked(king, us.opposite());
                let mut flipped = pos.clone();
                flipped.set_side_to_move_for_testing(us.opposite());
                let mut pseudo = Vec::new();
                flipped.pseudo_moves(&mut pseudo);
                assert_eq!(attacked, pseudo.iter().any(|m| m.to == king), "{w} vs {b}: {}", pos.to_fen());
            }
            let expected = if opponent == "Demonic" { 1..=2 } else { 1..=1 };
            assert!(expected.contains(&used), "{w} vs {b}: double moves used {used}");
        }
    }
}
