//! Concrete armies ("classes") and the rulesets built from them.
//!
//! Every army is plain data. A game is a [`matchup`] of any two armies plus a [`Setup`].

use std::sync::Arc;

use crate::rules::*;

pub const STANDARD_FEN: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

/// Every selectable army, in menu order.
pub const ARMY_NAMES: [&str; 6] = ["Classic", "Angelic", "Robotic", "Geologic", "Demonic", "Undead"];

pub fn army(name: &str) -> Option<Army> {
    match name {
        "Classic" => Some(classic_army()),
        "Angelic" => Some(angelic_army()),
        "Robotic" => Some(robotic_army()),
        "Geologic" => Some(geologic_army()),
        "Undead" => Some(undead_army()),
        "Demonic" => Some(demonic_army()),
        _ => None,
    }
}

/// Armies whose special rules are not built yet (they play as [`placeholder_army`]).
pub fn is_placeholder(_name: &str) -> bool {
    false
}

/// Stand-in for an army whose rules are not built yet, so its art can be previewed
/// in play: standard pieces, but no castling or en passant (those are Traditional's).
pub fn placeholder_army(name: &str) -> Army {
    Army {
        name: name.into(),
        pieces: vec![
            king(),
            PieceDef::new("Queen", 'Q', 900).rider(all_directions(), Both),
            PieceDef::new("Rook", 'R', 500).rider(orthogonal(), Both),
            PieceDef::new("Bishop", 'B', 330).rider(diagonal(), Both),
            knight(),
            pawn(&['Q', 'R', 'B', 'N']),
        ],
        win_conditions: vec![WinCondition::Checkmate],
        setup_swaps: Vec::new(),
        double_move: false,
    }
}

pub fn all_armies() -> Vec<Army> {
    ARMY_NAMES.iter().filter_map(|n| army(n)).collect()
}

// ---------------------------------------------------------------------------
// Shared piece building blocks
// ---------------------------------------------------------------------------

use MoveMode::*;

fn king() -> PieceDef {
    PieceDef::new("King", 'K', 0).leaper(all_directions(), Both).royal()
}

fn knight() -> PieceDef {
    PieceDef::new("Knight", 'N', 320).leaper(symmetric(1, 2), Both)
}

/// Pawn: one step, double step from its starting rank, diagonal captures, promotion
/// to the given symbols. Add `.captures_en_passant()` for armies that have it.
fn pawn(promotions: &[char]) -> PieceDef {
    PieceDef::new("Pawn", 'P', 100)
        .leaper(vec![(0, 1)], MoveOnly)
        .rule(MoveRule {
            movement: Movement::Ride { dirs: vec![(0, 1)], min: 2, max: Some(2), hop: Hop::No, wrap: false, wrap_ranks: false },
            mode: MoveOnly,
            condition: Condition::OnRank(1),
            creates_ep: true,
        })
        .leaper(vec![(-1, 1), (1, 1)], CaptureOnly)
        .promotes(None, promotions)
        .resets_move_clock()
}

// ---------------------------------------------------------------------------
// Armies
// ---------------------------------------------------------------------------

/// Traditional chess. Specials (exclusive to this army): castling and en passant.
pub fn classic_army() -> Army {
    Army {
        name: "Classic".into(),
        pieces: vec![
            king().castle_role(CastleRole::King),
            PieceDef::new("Queen", 'Q', 900).rider(all_directions(), Both),
            PieceDef::new("Rook", 'R', 500).rider(orthogonal(), Both).castle_role(CastleRole::Rook),
            PieceDef::new("Bishop", 'B', 330).rider(diagonal(), Both),
            knight(),
            pawn(&['Q', 'R', 'B', 'N']).captures_en_passant(),
        ],
        win_conditions: vec![WinCondition::Checkmate],
        setup_swaps: Vec::new(),
        double_move: false,
    }
}

/// How far Angelic sliders reach, including hops.
pub const ANGELIC_RANGE: u8 = 4;

/// Angelic: queen, rook and bishop may pass over one of their own pieces per
/// move if the square directly behind it is empty, then keep sliding and may capture.
/// Drawback: those pieces reach at most [`ANGELIC_RANGE`] squares, and pawns have no
/// double step. No castling and no
/// en passant (those are Traditional's).
pub fn angelic_army() -> Army {
    Army {
        name: "Angelic".into(),
        pieces: vec![
            king(),
            PieceDef::new("Queen", 'Q', 900).hopping_rider(all_directions(), ANGELIC_RANGE, Hop::Own, Both),
            PieceDef::new("Rook", 'R', 500)
                .hopping_rider(orthogonal(), ANGELIC_RANGE, Hop::Own, Both),
            PieceDef::new("Bishop", 'B', 330).hopping_rider(diagonal(), ANGELIC_RANGE, Hop::Own, Both),
            knight(),
            // No double step.
            PieceDef::new("Pawn", 'P', 100)
                .leaper(vec![(0, 1)], MoveOnly)
                .leaper(vec![(-1, 1), (1, 1)], CaptureOnly)
                .promotes(None, &['Q', 'R', 'B', 'N'])
                .resets_move_clock(),
        ],
        win_conditions: vec![WinCondition::Checkmate],
        setup_swaps: Vec::new(),
        double_move: false,
    }
}

/// How far Robotic diagonal moves (bishop, queen) reach.
pub const ROBOTIC_DIAGONAL_RANGE: u8 = 3;

/// Robotic: mobile machines on a horizontal conveyor belt. Rooks and the queen's
/// sideways moves wrap around the side edges (file A <-> H) and may capture straight
/// across the edge. Nothing wraps vertically or diagonally. Straight moves have
/// unlimited range; diagonal moves (bishop, queen) reach at most
/// [`ROBOTIC_DIAGONAL_RANGE`] squares. Knights jump 1 or 2 squares diagonally.
/// Pawns self-destruct when they capture (both pieces leave the board).
/// No castling, no en passant.
pub fn robotic_army() -> Army {
    Army {
        name: "Robotic".into(),
        pieces: vec![
            king(),
            PieceDef::new("Queen", 'Q', 880)
                .wrapping_rider(vec![(1, 0), (-1, 0)], None, true, false, Both)
                .rider(vec![(0, 1), (0, -1)], Both)
                .limited_rider(diagonal(), ROBOTIC_DIAGONAL_RANGE, Both),
            PieceDef::new("Rook", 'R', 520).wrapping_rider(orthogonal(), None, true, false, Both),
            PieceDef::new("Bishop", 'B', 290).limited_rider(diagonal(), ROBOTIC_DIAGONAL_RANGE, Both),
            PieceDef::new("Knight", 'N', 270).leaper([diagonal(), symmetric(2, 2)].concat(), Both),
            // A Robotic pawn that captures self-destructs along with its victim.
            pawn(&['Q', 'R', 'B', 'N']).self_destructs(),
        ],
        win_conditions: vec![WinCondition::Checkmate],
        setup_swaps: Vec::new(),
        double_move: false,
    }
}

/// Geologic: slow, armoured golems. Queen, rook and bishop reach at most 2 squares;
/// the knight jumps exactly 2 squares diagonally (over anything in between); pawns have no
/// double step but capture straight ahead as well as diagonally forward. Armour: when an
/// enemy captures a geologic queen, rook, bishop or knight, it is demoted to a
/// geologic pawn instead of removed, and the attacker bounces back to the last square
/// before contact (leapers stay where they were). Demoted pawns can promote again.
/// The king and pawns are unarmoured. No castling, no en passant.
pub fn geologic_army() -> Army {
    // Geologic pawns step forward, and capture forward: straight ahead or diagonally.
    let pawn = PieceDef::new("Pawn", 'P', 100)
        .leaper(vec![(0, 1)], MoveOnly)
        .leaper(vec![(-1, 1), (0, 1), (1, 1)], CaptureOnly)
        .promotes(None, &['Q', 'R', 'B', 'N'])
        .resets_move_clock();
    Army {
        name: "Geologic".into(),
        pieces: vec![
            king(),
            PieceDef::new("Queen", 'Q', 500).limited_rider(all_directions(), 2, Both).armoured('P'),
            PieceDef::new("Rook", 'R', 330).limited_rider(orthogonal(), 2, Both).armoured('P'),
            PieceDef::new("Bishop", 'B', 260).limited_rider(diagonal(), 2, Both).armoured('P'),
            PieceDef::new("Knight", 'N', 220).leaper(symmetric(2, 2), Both).armoured('P'),
            pawn,
        ],
        win_conditions: vec![WinCondition::Checkmate],
        // Knights and bishops trade places (R B N Q K N B R), so each knight has two
        // opening jumps (c1-a3, c1-e3) instead of one.
        setup_swaps: vec![('N', 'B'), ('B', 'N')],
        double_move: false,
    }
}


/// How far Undead sliders reach (separate so they can be tuned independently).
pub const UNDEAD_QUEEN_RANGE: u8 = 5;
pub const UNDEAD_ROOK_RANGE: u8 = 5;
pub const UNDEAD_BISHOP_RANGE: u8 = 5;

/// Undead: the restless dead. Queen, rook and bishop reach at most 5 squares; the
/// knight, king and pawns are normal (pawns promote, no en passant). Respawn: when any
/// undead piece other than the king or a pawn is captured, an undead pawn rises on that file's
/// second rank (the undead side's), if the square is empty; otherwise it stays dead.
/// No castling, no en passant.
pub fn undead_army() -> Army {
    Army {
        name: "Undead".into(),
        pieces: vec![
            king(),
            PieceDef::new("Queen", 'Q', 820).limited_rider(all_directions(), UNDEAD_QUEEN_RANGE, Both).respawns('P'),
            PieceDef::new("Rook", 'R', 450).limited_rider(orthogonal(), UNDEAD_ROOK_RANGE, Both).respawns('P'),
            PieceDef::new("Bishop", 'B', 310).limited_rider(diagonal(), UNDEAD_BISHOP_RANGE, Both).respawns('P'),
            PieceDef::new("Knight", 'N', 300).leaper(symmetric(1, 2), Both).respawns('P'),
            pawn(&['Q', 'R', 'B', 'N']),
        ],
        win_conditions: vec![WinCondition::Checkmate],
        setup_swaps: Vec::new(),
        double_move: false,
    }
}

/// How far Demonic sliders reach (test nerf).
pub const DEMONIC_RANGE: u8 = 3;

/// Demonic: a standard roster that can, once per game, move twice in a row (the
/// player turns the king upside down to announce it; it stays that way). Not allowed
/// while in check, and the first of the two moves may not give check; either move may
/// capture and the same piece may move both times. Drawback: pawns never promote.
/// Queen, rook and bishop reach at most [`DEMONIC_RANGE`] squares. No castling, no en passant.
pub fn demonic_army() -> Army {
    let demonic_pawn = PieceDef::new("Pawn", 'P', 100)
        .leaper(vec![(0, 1)], MoveOnly)
        .rule(MoveRule {
            movement: Movement::Ride { dirs: vec![(0, 1)], min: 2, max: Some(2), hop: Hop::No, wrap: false, wrap_ranks: false },
            mode: MoveOnly,
            condition: Condition::OnRank(1),
            creates_ep: true,
        })
        .leaper(vec![(-1, 1), (1, 1)], CaptureOnly)
        .resets_move_clock();
    Army {
        name: "Demonic".into(),
        pieces: vec![
            king(),
            // Test nerf: sliders reach at most DEMONIC_RANGE squares.
            PieceDef::new("Queen", 'Q', 750).limited_rider(all_directions(), DEMONIC_RANGE, Both),
            PieceDef::new("Rook", 'R', 420).limited_rider(orthogonal(), DEMONIC_RANGE, Both),
            PieceDef::new("Bishop", 'B', 280).limited_rider(diagonal(), DEMONIC_RANGE, Both),
            knight(),
            demonic_pawn,
        ],
        win_conditions: vec![WinCondition::Checkmate],
        setup_swaps: Vec::new(),
        double_move: true,
    }
}

// ---------------------------------------------------------------------------
// Rulesets
// ---------------------------------------------------------------------------

/// Starting arrangement.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Setup {
    Standard,
    /// Chess960 back rank by index (0..960, 518 = standard).
    Chess960(u16),
}

impl Setup {
    pub fn fen(self) -> String {
        match self {
            Setup::Standard => STANDARD_FEN.to_string(),
            Setup::Chess960(i) => chess960_fen(i),
        }
    }
}

/// Builds a game between two armies. All current armies share the classic layout
/// (same letters on the same squares), so any [`Setup`] works for any pairing.
pub fn matchup(white: Army, black: Army, setup: Setup) -> Result<Arc<Ruleset>, String> {
    let name = match setup {
        Setup::Standard => format!("{} vs {}", white.name, black.name),
        Setup::Chess960(i) => format!("{} vs {} (960 #{i})", white.name, black.name),
    };
    // Only armies that can castle get castling rights in the starting position.
    let castles = |a: &Army| a.pieces.iter().any(|p| p.castle_role == CastleRole::King);
    let mut rights = String::new();
    if castles(&white) {
        rights.push_str("KQ");
    }
    if castles(&black) {
        rights.push_str("kq");
    }
    let mut fields: Vec<String> = setup.fen().split(' ').map(String::from).collect();
    fields[2] = if rights.is_empty() { "-".into() } else { rights };
    // Each army's own layout changes (White = uppercase letters, Black = lowercase).
    fields[0] = fields[0]
        .chars()
        .map(|c| {
            let army = if c.is_ascii_uppercase() { &white } else { &black };
            match army.setup_swaps.iter().find(|(from, _)| *from == c.to_ascii_uppercase()) {
                Some((_, to)) if c.is_ascii_uppercase() => *to,
                Some((_, to)) => to.to_ascii_lowercase(),
                None => c,
            }
        })
        .collect();
    Ruleset::new(RulesetSpec {
        name,
        width: 8,
        height: 8,
        armies: [white, black],
        start_fen: fields.join(" "),
        royal_check: true,
        draw_rules: DrawRules::standard(),
    })
}

/// Builds a matchup by army names (see [`ARMY_NAMES`]).
pub fn matchup_by_name(white: &str, black: &str, setup: Setup) -> Result<Arc<Ruleset>, String> {
    let get = |n: &str| army(n).ok_or_else(|| format!("unknown army '{n}'"));
    matchup(get(white)?, get(black)?, setup)
}

pub fn standard() -> Arc<Ruleset> {
    matchup(classic_army(), classic_army(), Setup::Standard).expect("standard ruleset is valid")
}

/// Chess960 start position `index` (0..960, Scharnagl numbering; 518 = standard).
pub fn chess960(index: u16) -> Arc<Ruleset> {
    matchup(classic_army(), classic_army(), Setup::Chess960(index % 960)).expect("960 ruleset is valid")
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
