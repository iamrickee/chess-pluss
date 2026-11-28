/// Square index: `rank * width + file`, where rank 0 is White's back rank.
pub type Sq = u16;

/// Index into a ruleset's piece-kind table. Kinds are per-army, so the two
/// sides of an asymmetric game have disjoint kinds.
pub type PieceKind = u8;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Color {
    White,
    Black,
}

impl Color {
    pub const ALL: [Color; 2] = [Color::White, Color::Black];

    #[inline]
    pub fn opposite(self) -> Color {
        match self {
            Color::White => Color::Black,
            Color::Black => Color::White,
        }
    }

    #[inline]
    pub fn index(self) -> usize {
        self as usize
    }

    /// Rank direction this side moves "forward" in.
    #[inline]
    pub fn forward(self) -> i8 {
        match self {
            Color::White => 1,
            Color::Black => -1,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Color::White => "White",
            Color::Black => "Black",
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Piece {
    pub kind: PieceKind,
    pub color: Color,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum MoveFlag {
    Normal,
    /// Multi-step move that leaves an en-passant target on `passed`.
    DoubleStep { passed: Sq },
    EnPassant,
    Promotion(PieceKind),
    /// King moves `from -> to`; the rook on `rook_from` moves to its castling square.
    Castle { rook_from: Sq },
    /// Attack on an armoured piece on `to`: it is demoted (not captured) and the
    /// attacker ends on `bounce`, the last square before contact (may equal `from`).
    Strike { bounce: Sq },
    /// Capture by a converting piece: the target on `to` changes sides (becoming the
    /// mover's piece with the same symbol). The mover either stays on `from` or transforms into it (leaving `from`)
    /// (see [`crate::rules::Conversion`]).
    Convert,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Move {
    pub from: Sq,
    pub to: Sq,
    pub flag: MoveFlag,
    /// Demonic double move: the mover turns its king over and moves again after this
    /// move (the side to move does not change). Once per game.
    #[cfg_attr(feature = "serde", serde(default))]
    pub double: bool,
}

impl Move {
    pub fn new(from: Sq, to: Sq, flag: MoveFlag) -> Self {
        Move { from, to, flag, double: false }
    }
}
