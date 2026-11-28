//! Concrete rulesets. New armies ("classes") go here (or eventually load from files).

use std::sync::Arc;

use crate::rules::*;

pub const STANDARD_FEN: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

/// The classic chess army, defined purely as data.
pub fn classic_army() -> Army {
    use MoveMode::*;
    let pawn = PieceDef::new("Pawn", 'P', 100)
        .leaper(vec![(0, 1)], MoveOnly)
        .rule(MoveRule {
            movement: Movement::Ride { dirs: vec![(0, 1)], min: 2, max: Some(2) },
            mode: MoveOnly,
            condition: Condition::OnRank(1),
            creates_ep: true,
        })
        .leaper(vec![(-1, 1), (1, 1)], CaptureOnly)
        .captures_en_passant()
        .promotes(None, &['Q', 'R', 'B', 'N'])
        .resets_move_clock();

    Army {
        name: "Classic".into(),
        pieces: vec![
            PieceDef::new("King", 'K', 0)
                .leaper(all_directions(), Both)
                .royal()
                .castle_role(CastleRole::King),
            PieceDef::new("Queen", 'Q', 900).rider(all_directions(), Both),
            PieceDef::new("Rook", 'R', 500).rider(orthogonal(), Both).castle_role(CastleRole::Rook),
            PieceDef::new("Bishop", 'B', 330).rider(diagonal(), Both),
            PieceDef::new("Knight", 'N', 320).leaper(symmetric(1, 2), Both),
            pawn,
        ],
        win_conditions: vec![WinCondition::Checkmate],
    }
}

fn classic_spec(name: String, start_fen: String) -> RulesetSpec {
    RulesetSpec {
        name,
        width: 8,
        height: 8,
        armies: [classic_army(), classic_army()],
        start_fen,
        royal_check: true,
        draw_rules: DrawRules::standard(),
    }
}

pub fn standard() -> Arc<Ruleset> {
    Ruleset::new(classic_spec("Standard Chess".into(), STANDARD_FEN.into())).expect("standard ruleset is valid")
}

/// Chess960 start position `index` (0..960, Scharnagl numbering; 518 = standard).
pub fn chess960(index: u16) -> Arc<Ruleset> {
    let index = index % 960;
    Ruleset::new(classic_spec(format!("Chess960 #{index}"), chess960_fen(index))).expect("960 ruleset is valid")
}

pub fn chess960_fen(index: u16) -> String {
    let mut n = (index % 960) as usize;
    let mut rank: [Option<char>; 8] = [None; 8];
    rank[(n % 4) * 2 + 1] = Some('B');
    n /= 4;
    rank[(n % 4) * 2] = Some('B');
    n /= 4;
    let place_nth_empty = |rank: &mut [Option<char>; 8], k: usize, c: char| {
        let sq = (0..8).filter(|&i| rank[i].is_none()).nth(k).unwrap();
        rank[sq] = Some(c);
    };
    place_nth_empty(&mut rank, n % 6, 'Q');
    n /= 6;
    const KNIGHTS: [(usize, usize); 10] =
        [(0, 1), (0, 2), (0, 3), (0, 4), (1, 2), (1, 3), (1, 4), (2, 3), (2, 4), (3, 4)];
    let (a, b) = KNIGHTS[n];
    place_nth_empty(&mut rank, b, 'N'); // place the later one first so indices stay valid
    place_nth_empty(&mut rank, a, 'N');
    for c in ['R', 'K', 'R'] {
        place_nth_empty(&mut rank, 0, c);
    }
    let white: String = rank.iter().map(|c| c.unwrap()).collect();
    let black = white.to_ascii_lowercase();
    format!("{black}/pppppppp/8/8/8/8/PPPPPPPP/{white} w KQkq - 0 1")
}
