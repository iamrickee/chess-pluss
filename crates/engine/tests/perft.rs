//! Move-generator correctness against published perft numbers.
//! Fast depths run by default; deeper ones: `cargo test --release -p engine -- --ignored`.

use std::sync::Arc;

use engine::perft::perft;
use engine::rules::Ruleset;
use engine::variants;
use engine::Position;

fn check(rules: &Arc<Ruleset>, fen: &str, expected: &[u64]) {
    let mut pos = Position::from_fen(Arc::clone(rules), fen).unwrap();
    for (i, &want) in expected.iter().enumerate() {
        let depth = i as u32 + 1;
        let got = perft(&mut pos, depth);
        assert_eq!(got, want, "perft({depth}) of {fen}");
    }
    assert_eq!(pos.to_fen().split(' ').next(), fen.split(' ').next(), "board restored after perft");
}

const START: &str = variants::STANDARD_FEN;
const KIWIPETE: &str = "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1";
const POS3: &str = "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1";
const POS4: &str = "r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1";
const POS5: &str = "rnbq1k1r/pp1Pbppp/2p5/8/2B5/8/PPP1NnPP/RNBQK2R w KQ - 1 8";
const POS6: &str = "r4rk1/1pp1qppp/p1np1n2/2b1p1B1/2B1P1b1/P1NP1N2/1PP1QPPP/R4RK1 w - - 0 10";

#[test]
fn standard_suite() {
    let r = variants::standard();
    check(&r, START, &[20, 400, 8902, 197_281]);
    check(&r, KIWIPETE, &[48, 2039, 97_862]);
    check(&r, POS3, &[14, 191, 2812, 43_238]);
    check(&r, POS4, &[6, 264, 9467]);
    check(&r, POS5, &[44, 1486, 62_379]);
    check(&r, POS6, &[46, 2079, 89_890]);
}

#[test]
#[ignore]
fn standard_suite_deep() {
    let r = variants::standard();
    check(&r, START, &[20, 400, 8902, 197_281, 4_865_609]);
    check(&r, KIWIPETE, &[48, 2039, 97_862, 4_085_603]);
    check(&r, POS3, &[14, 191, 2812, 43_238, 674_624]);
    check(&r, POS4, &[6, 264, 9467, 422_333]);
    check(&r, POS5, &[44, 1486, 62_379, 2_103_487]);
    check(&r, POS6, &[46, 2079, 89_890, 3_894_594]);
}

#[test]
fn chess960_suite() {
    let r = variants::standard(); // 960 is the same rules, different setup
    check(&r, "bqnb1rkr/pp3ppp/3ppn2/2p5/5P2/P2P4/NPP1P1PP/BQ1BNRKR w HFhf - 2 9", &[21, 528, 12_189, 326_672]);
    check(&r, "2nnrbkr/p1qppppp/8/1ppb4/6PP/3PP3/PPP2P2/BQNNRBKR w HEhe - 1 9", &[21, 807, 18_002, 667_366]);
    check(&r, "b1q1rrkb/pppppppp/3nn3/8/P7/1PPP4/4PPPP/BQNNRKRB w GE - 1 9", &[20, 479, 10_471, 273_318]);
}

#[test]
fn chess960_numbering() {
    assert_eq!(variants::chess960_fen(518), START);
    for i in 0..960 {
        let r = variants::chess960(i); // builds + validates every start position
        let mut pos = r.start_position();
        let n = perft(&mut pos, 1);
        assert!((18..=21).contains(&n), "#{i} has {n} moves");
        assert_eq!(pos.to_fen(), variants::chess960_fen(i), "FEN roundtrip #{i}");
    }
}

#[test]
fn fen_roundtrip_and_hash_consistency() {
    let r = variants::standard();
    for fen in [START, KIWIPETE, POS3, POS4, POS5, POS6] {
        let mut pos = Position::from_fen(Arc::clone(&r), fen).unwrap();
        assert_eq!(pos.to_fen(), fen);
        // Walk a deterministic pseudo-random line, checking the incremental hash.
        let mut seed = 12345u64;
        for _ in 0..60 {
            let moves = pos.legal_moves();
            if moves.is_empty() {
                break;
            }
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let m = moves[(seed >> 33) as usize % moves.len()];
            pos.make_move(m);
            assert!(pos.hash_is_consistent(), "hash drift after {m:?} in {}", pos.to_fen());
        }
    }
}
