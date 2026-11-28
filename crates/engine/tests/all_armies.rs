//! Cross-army safety net: random full games for every pairing of armies, checking
//! hashing, notation and game-over detection along the way. Catches bad interactions
//! between mechanics (hops, wraps, armour, ...) that single-army tests can miss.

use engine::variants::{self, Setup};

#[test]
fn random_games_for_every_pairing() {
    let mut seed = 2024u64;
    for white in variants::ARMY_NAMES {
        for black in variants::ARMY_NAMES {
            for setup in [Setup::Standard, Setup::Chess960(123)] {
                let rules = variants::matchup_by_name(white, black, setup).unwrap();
                let mut pos = rules.start_position();
                for _ in 0..250 {
                    if pos.outcome().is_some() {
                        break;
                    }
                    let moves = pos.legal_moves();
                    seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                    let m = moves[(seed >> 33) as usize % moves.len()];
                    let _ = pos.move_name(m);
                    let _ = pos.move_uci(m);
                    pos.make_move(m);
                    assert!(pos.hash_is_consistent(), "{white} vs {black}: {}", pos.to_fen());
                }
            }
        }
    }
}
