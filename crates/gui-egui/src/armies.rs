//! Player-facing descriptions of each army and CPU level.

pub struct ArmyInfo {
    pub tagline: &'static str,
    pub rules: &'static [&'static str],
}

pub fn info(army: &str) -> ArmyInfo {
    match army {
        "Classic" => ArmyInfo {
            tagline: "Standard chess.",
            rules: &[
                "Normal chess pieces and moves.",
                "The only army that can castle and capture en passant.",
            ],
        },
        "Angelic" => ArmyInfo {
            tagline: "Fliers that soar over their own ranks.",
            rules: &[
                "Queen, rooks and bishops may fly over one of their own pieces in their path (the square right behind it must be empty), then keep going, and can capture.",
                "Those pieces reach at most 4 squares. Enemy pieces block as usual.",
                "Pawns have no double first step.",
            ],
        },
        "Robotic" => ArmyInfo {
            tagline: "Machines on a conveyor belt.",
            rules: &[
                "Rooks wrap around the side edge (a \u{2194} h), and can capture right across it.",
                "Everything else moves as in ordinary chess.",
                "Pawns self-destruct when they capture: both pieces leave the board (so a capture never promotes).",
            ],
        },
        "Geologic" => ArmyInfo {
            tagline: "Slow, armoured golems.",
            rules: &[
                "Capturing a Geologic queen, rook, bishop or knight only cracks it into a pawn, and the attacker bounces back to the square before it.",
                "Queen, rook and bishop move up to 2 squares; knights jump exactly 2 squares diagonally.",
                "Pawns step one square and capture straight ahead as well as diagonally.",
                "Knights and bishops start in each other's places.",
            ],
        },
        "Demonic" => ArmyInfo {
            tagline: "One stolen turn.",
            rules: &[
                "Once per game, turn your king over to make two moves in a row (not while in check, and the first move can't give check).",
                "Queen, rook and bishop reach at most 3 squares.",
                "Pawns never promote.",
            ],
        },
        "Necrotic" => ArmyInfo {
            tagline: "The dead rise again.",
            rules: &[
                "When a Necrotic queen, rook, bishop or knight is captured, a Necrotic pawn rises on that file's second rank.",
                "An enemy piece on that square is destroyed (you can't make a capture that would destroy your own king). If a Necrotic piece is there, nothing rises.",
                "Geologic armour holds: a Geologic piece on that square cracks into a pawn instead, and nothing rises.",
                "Queen, rook and bishop reach at most 4 squares.",
            ],
        },
        _ => ArmyInfo { tagline: "", rules: &[] },
    }
}

pub fn level_name(level: u8) -> &'static str {
    match level {
        0 | 1 => "Novice",
        2 => "Beginner",
        3 => "Casual",
        4 => "Intermediate",
        5 => "Advanced",
        _ => "Expert",
    }
}
