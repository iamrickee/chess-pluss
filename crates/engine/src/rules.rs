//! Data-driven rules: pieces are described by movement primitives, grouped into
//! armies; a ruleset pairs two armies on a board with global rule options.

use std::collections::HashSet;
use std::sync::Arc;

use crate::position::Position;
use crate::rng::Rng;
use crate::types::*;

// ---------------------------------------------------------------------------
// Movement primitives
// ---------------------------------------------------------------------------

/// Offsets are `(dx, dy)` from the owner's point of view: positive `dy` is
/// "forward" (towards the enemy). They are flipped automatically for Black.
#[derive(Clone, Debug)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Movement {
    /// Jump directly to each offset (king, knight, pawn step).
    Leap(Vec<(i8, i8)>),
    /// Slide along each direction until blocked. Only steps `min..=max` may be
    /// landed on; intermediate squares must be empty (pawn double step = min 2, max 2).
    Ride {
        dirs: Vec<(i8, i8)>,
        min: u8,
        max: Option<u8>,
        /// May pass over one blocking piece per move (see [`Hop`]), provided the square
        /// directly behind it is empty to land on; it then keeps sliding and may capture.
        /// Everything counts towards `max`.
        #[cfg_attr(feature = "serde", serde(default))]
        hop: Hop,
        /// Moves wrap around the side edges (file A <-> last file), like a conveyor belt,
        /// and may capture straight across the edge.
        #[cfg_attr(feature = "serde", serde(default))]
        wrap: bool,
        /// Moves wrap around the top/bottom edges (rank 1 <-> last rank). Crossing this
        /// edge needs an empty landing square on the far side (which stops back-rank
        /// pieces capturing straight across); the slide then continues normally.
        #[cfg_attr(feature = "serde", serde(default))]
        wrap_ranks: bool,
    },
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum MoveMode {
    Both,
    MoveOnly,
    CaptureOnly,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Condition {
    Always,
    /// Only when the piece stands on this rank, counted from its owner's back rank (0).
    OnRank(u8),
}

#[derive(Clone, Debug)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct MoveRule {
    pub movement: Movement,
    pub mode: MoveMode,
    pub condition: Condition,
    /// Multi-step non-capturing moves by this rule leave an en-passant target.
    pub creates_ep: bool,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum CastleRole {
    None,
    King,
    Rook,
}

#[derive(Clone, Debug)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Promotion {
    /// Rank (relative to owner) that triggers promotion; `None` = last rank.
    pub rank: Option<u8>,
    /// Symbols of pieces in the same army this piece may promote to.
    pub options: Vec<char>,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum WinCondition {
    /// Win by leaving the opponent's royal piece(s) attacked with no legal move.
    Checkmate,
}

// ---------------------------------------------------------------------------
// Piece definition (with builder helpers)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PieceDef {
    pub name: String,
    /// Uppercase letter used in FEN / notation (unique within its army).
    pub symbol: char,
    /// Material value in centipawns (royal pieces: ignored).
    pub value: i32,
    pub moves: Vec<MoveRule>,
    pub royal: bool,
    pub castle_role: CastleRole,
    pub captures_ep: bool,
    pub promotion: Option<Promotion>,
    /// Moving this piece resets the fifty-move clock (pawns).
    pub resets_move_clock: bool,
    /// Armour: when an enemy captures this piece it is demoted to the piece with this
    /// symbol (same army) instead of being removed, and the attacker bounces back to
    /// the last square before contact.
    #[cfg_attr(feature = "serde", serde(default))]
    pub armour: Option<char>,
    /// Respawn: when this piece is captured, a piece of this symbol (same army) rises
    /// on the capture square's file, on the owner's second rank, if that square is
    /// empty after the capture. Otherwise the piece is simply gone.
    #[cfg_attr(feature = "serde", serde(default))]
    pub respawn: Option<char>,
    /// With `respawn`: the risen piece destroys an enemy piece standing on its square
    /// (never a king) instead of failing to rise.
    #[cfg_attr(feature = "serde", serde(default))]
    pub respawn_crushes: bool,
    /// Conversion: enemy pieces this piece captures change sides instead of being
    /// removed (they become this army's piece with the same symbol, if it has one).
    #[cfg_attr(feature = "serde", serde(default))]
    pub converts: Option<Conversion>,
    /// Symbols of enemy pieces this piece may not capture (unused by the built-in
    /// armies; kept as a design lever).
    #[cfg_attr(feature = "serde", serde(default))]
    pub cannot_capture: Vec<char>,
    /// Self-destruct: when this piece captures (or strikes armour), it is destroyed
    /// too. A capture onto the last rank therefore never promotes.
    #[cfg_attr(feature = "serde", serde(default))]
    pub self_destructs: bool,
}

/// Which blocking pieces a hopping slider may pass over (one per move).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Hop {
    /// No hopping: an ordinary slider.
    #[default]
    No,
    /// May pass over a piece of either colour.
    Any,
    /// May pass over its own pieces only.
    Own,
}

/// What happens to a converting piece after it converts its victim.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Conversion {
    /// It stays on its own square.
    StayPut,
    /// It takes the victim and becomes it: the board shows the victim on its square as this army's piece and the converter gone.
    Transform,
}

impl PieceDef {
    pub fn new(name: &str, symbol: char, value: i32) -> Self {
        PieceDef {
            name: name.to_string(),
            symbol: symbol.to_ascii_uppercase(),
            value,
            moves: Vec::new(),
            royal: false,
            castle_role: CastleRole::None,
            captures_ep: false,
            promotion: None,
            resets_move_clock: false,
            armour: None,
            respawn: None,
            respawn_crushes: false,
            self_destructs: false,
            converts: None,
            cannot_capture: Vec::new(),
        }
    }

    pub fn rule(mut self, rule: MoveRule) -> Self {
        self.moves.push(rule);
        self
    }

    pub fn leaper(self, offsets: Vec<(i8, i8)>, mode: MoveMode) -> Self {
        self.rule(MoveRule {
            movement: Movement::Leap(offsets),
            mode,
            condition: Condition::Always,
            creates_ep: false,
        })
    }

    pub fn rider(self, dirs: Vec<(i8, i8)>, mode: MoveMode) -> Self {
        self.rule(MoveRule {
            movement: Movement::Ride { dirs, min: 1, max: None, hop: Hop::No, wrap: false, wrap_ranks: false },
            mode,
            condition: Condition::Always,
            creates_ep: false,
        })
    }

    pub fn limited_rider(self, dirs: Vec<(i8, i8)>, max: u8, mode: MoveMode) -> Self {
        self.rule(MoveRule {
            movement: Movement::Ride { dirs, min: 1, max: Some(max), hop: Hop::No, wrap: false, wrap_ranks: false },
            mode,
            condition: Condition::Always,
            creates_ep: false,
        })
    }

    /// Range-limited slider that can hop over a single blocking piece of the kind `hop`
    /// allows (see [`Movement::Ride`]).
    pub fn hopping_rider(self, dirs: Vec<(i8, i8)>, max: u8, hop: Hop, mode: MoveMode) -> Self {
        self.rule(MoveRule {
            movement: Movement::Ride { dirs, min: 1, max: Some(max), hop, wrap: false, wrap_ranks: false },
            mode,
            condition: Condition::Always,
            creates_ep: false,
        })
    }

    /// Slider (range `max`, or unlimited) that wraps around the side edges (`files`)
    /// and/or the top and bottom edges (`ranks`). See [`Movement::Ride`] for the
    /// landing rule.
    pub fn wrapping_rider(self, dirs: Vec<(i8, i8)>, max: Option<u8>, files: bool, ranks: bool, mode: MoveMode) -> Self {
        self.rule(MoveRule {
            movement: Movement::Ride { dirs, min: 1, max, hop: Hop::No, wrap: files, wrap_ranks: ranks },
            mode,
            condition: Condition::Always,
            creates_ep: false,
        })
    }

    pub fn royal(mut self) -> Self {
        self.royal = true;
        self
    }

    pub fn castle_role(mut self, role: CastleRole) -> Self {
        self.castle_role = role;
        self
    }

    pub fn captures_en_passant(mut self) -> Self {
        self.captures_ep = true;
        self
    }

    pub fn promotes(mut self, rank: Option<u8>, options: &[char]) -> Self {
        self.promotion = Some(Promotion { rank, options: options.to_vec() });
        self
    }

    pub fn resets_move_clock(mut self) -> Self {
        self.resets_move_clock = true;
        self
    }

    /// See [`PieceDef::respawn`].
    pub fn respawns(mut self, as_symbol: char) -> Self {
        self.respawn = Some(as_symbol.to_ascii_uppercase());
        self
    }

    /// See [`PieceDef::respawn_crushes`].
    pub fn respawn_crushes(mut self) -> Self {
        self.respawn_crushes = true;
        self
    }

    /// See [`PieceDef::armour`].
    pub fn armoured(mut self, demote_to: char) -> Self {
        self.armour = Some(demote_to.to_ascii_uppercase());
        self
    }

    /// See [`PieceDef::converts`].
    pub fn converts(mut self, mode: Conversion) -> Self {
        self.converts = Some(mode);
        self
    }

    /// See [`PieceDef::self_destructs`].
    pub fn self_destructs(mut self) -> Self {
        self.self_destructs = true;
        self
    }

    /// See [`PieceDef::cannot_capture`].
    pub fn cannot_capture(mut self, symbols: &[char]) -> Self {
        self.cannot_capture = symbols.iter().map(|c| c.to_ascii_uppercase()).collect();
        self
    }
}

/// All 8 (or 4) reflections/rotations of `(dx, dy)`, deduplicated.
pub fn symmetric(dx: i8, dy: i8) -> Vec<(i8, i8)> {
    let mut v = Vec::new();
    for (a, b) in [(dx, dy), (dy, dx)] {
        for sa in [1, -1] {
            for sb in [1, -1] {
                let o = (a * sa, b * sb);
                if !v.contains(&o) {
                    v.push(o);
                }
            }
        }
    }
    v
}

pub fn orthogonal() -> Vec<(i8, i8)> {
    symmetric(1, 0)
}

pub fn diagonal() -> Vec<(i8, i8)> {
    symmetric(1, 1)
}

pub fn all_directions() -> Vec<(i8, i8)> {
    let mut v = orthogonal();
    v.extend(diagonal());
    v
}

// ---------------------------------------------------------------------------
// Armies and rulesets
// ---------------------------------------------------------------------------

/// A "class": a self-contained set of piece types plus how it wins.
#[derive(Clone, Debug)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Army {
    pub name: String,
    pub pieces: Vec<PieceDef>,
    pub win_conditions: Vec<WinCondition>,
    /// Changes to the standard starting layout for this side, as `(from, to)` piece
    /// symbols (e.g. `('B', 'R')` puts rooks where bishops would stand).
    #[cfg_attr(feature = "serde", serde(default))]
    pub setup_swaps: Vec<(char, char)>,
    /// Once per game this army may move twice in a row (Demonic): not while in check,
    /// and the first of the two moves may not give check.
    #[cfg_attr(feature = "serde", serde(default))]
    pub double_move: bool,
}

#[derive(Clone, Debug)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct DrawRules {
    pub fifty_move: bool,
    pub repetition: bool,
    /// Draw when only royal pieces remain.
    pub bare_royals: bool,
}

impl DrawRules {
    pub fn standard() -> Self {
        DrawRules { fifty_move: true, repetition: true, bare_royals: true }
    }
}

/// Plain-data description of a game. Turn it into a [`Ruleset`] with [`Ruleset::new`].
#[derive(Clone, Debug)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct RulesetSpec {
    pub name: String,
    pub width: u8,
    pub height: u8,
    /// `[white_army, black_army]`. They may be identical or completely different.
    pub armies: [Army; 2],
    /// Starting position. Uppercase letters resolve in White's army, lowercase in Black's.
    pub start_fen: String,
    /// Moves that leave one of your royal pieces attacked are illegal.
    pub royal_check: bool,
    pub draw_rules: DrawRules,
}

/// Resolved information about one piece kind.
#[derive(Clone, Debug)]
pub struct KindInfo {
    pub def: PieceDef,
    pub color: Color,
    /// Resolved promotion targets (kinds of the same army).
    pub promotions: Vec<PieceKind>,
    /// Absolute relative-rank at which promotion happens (if any).
    pub promo_rank: Option<u8>,
    /// Resolved armour: what this piece is demoted to when captured.
    pub demote_to: Option<PieceKind>,
    /// Resolved respawn: what rises on the owner's second rank when this is captured.
    pub respawn_as: Option<PieceKind>,
    /// The piece with the same symbol in the other army (what a converting enemy
    /// turns this piece into).
    pub counterpart: Option<PieceKind>,
}

pub(crate) struct Zobrist {
    pieces: Vec<u64>,
    pub side: u64,
    pub ep: Vec<u64>,
    pub unmoved: Vec<u64>,
    /// "King turned over" (double move used) per colour.
    pub turned: [u64; 2],
    nsq: usize,
}

impl Zobrist {
    #[inline]
    pub fn piece(&self, p: Piece, sq: Sq) -> u64 {
        self.pieces[p.kind as usize * self.nsq + sq as usize]
    }
}

pub struct Ruleset {
    pub spec: RulesetSpec,
    kinds: Vec<KindInfo>,
    army_kinds: [Vec<PieceKind>; 2],
    pub(crate) zobrist: Zobrist,
}

impl std::fmt::Debug for Ruleset {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ruleset").field("name", &self.spec.name).finish()
    }
}

impl Ruleset {
    pub fn new(spec: RulesetSpec) -> Result<Arc<Ruleset>, String> {
        if spec.width == 0 || spec.height == 0 || spec.width > 16 || spec.height > 16 {
            return Err("board must be between 1x1 and 16x16".into());
        }
        let mut kinds = Vec::new();
        let mut army_kinds: [Vec<PieceKind>; 2] = [Vec::new(), Vec::new()];
        for color in Color::ALL {
            let army = &spec.armies[color.index()];
            let mut seen = HashSet::new();
            for def in &army.pieces {
                if !seen.insert(def.symbol) {
                    return Err(format!("army '{}' has duplicate symbol {}", army.name, def.symbol));
                }
                if kinds.len() >= 255 {
                    return Err("too many piece kinds".into());
                }
                army_kinds[color.index()].push(kinds.len() as PieceKind);
                kinds.push(KindInfo {
                    def: def.clone(),
                    color,
                    promotions: Vec::new(),
                    promo_rank: None,
                    demote_to: None,
                    respawn_as: None,
                    counterpart: None,
                });
            }
        }
        // Resolve promotions within each army.
        for i in 0..kinds.len() {
            let color = kinds[i].color;
            let Some(promo) = kinds[i].def.promotion.clone() else { continue };
            let mut targets = Vec::new();
            for sym in &promo.options {
                let k = army_kinds[color.index()]
                    .iter()
                    .copied()
                    .find(|&k| kinds[k as usize].def.symbol == sym.to_ascii_uppercase())
                    .ok_or_else(|| format!("promotion target {sym} not in army"))?;
                targets.push(k);
            }
            kinds[i].promotions = targets;
            kinds[i].promo_rank = Some(promo.rank.unwrap_or(spec.height - 1));
        }
        // Resolve armour (demotion target) within each army.
        for i in 0..kinds.len() {
            let color = kinds[i].color;
            let Some(sym) = kinds[i].def.armour else { continue };
            let k = army_kinds[color.index()]
                .iter()
                .copied()
                .find(|&k| kinds[k as usize].def.symbol == sym)
                .ok_or_else(|| format!("armour demotion target {sym} not in army"))?;
            if kinds[k as usize].def.armour.is_some() {
                return Err(format!("armour demotion target {sym} must not itself be armoured"));
            }
            kinds[i].demote_to = Some(k);
        }
        // Resolve respawn targets within each army.
        for i in 0..kinds.len() {
            let color = kinds[i].color;
            let Some(sym) = kinds[i].def.respawn else { continue };
            let k = army_kinds[color.index()]
                .iter()
                .copied()
                .find(|&k| kinds[k as usize].def.symbol == sym)
                .ok_or_else(|| format!("respawn target {sym} not in army"))?;
            kinds[i].respawn_as = Some(k);
        }
        // Counterparts across armies (for conversion).
        for i in 0..kinds.len() {
            let other = kinds[i].color.opposite();
            let sym = kinds[i].def.symbol;
            kinds[i].counterpart =
                army_kinds[other.index()].iter().copied().find(|&k| kinds[k as usize].def.symbol == sym);
        }

        let nsq = spec.width as usize * spec.height as usize;
        let mut rng = Rng::new(0xC0FF_EE15_BADD_CAFE);
        let zobrist = Zobrist {
            pieces: (0..kinds.len() * nsq).map(|_| rng.next_u64()).collect(),
            side: rng.next_u64(),
            ep: (0..nsq).map(|_| rng.next_u64()).collect(),
            unmoved: (0..nsq).map(|_| rng.next_u64()).collect(),
            turned: [rng.next_u64(), rng.next_u64()],
            nsq,
        };

        let rules = Arc::new(Ruleset { spec, kinds, army_kinds, zobrist });
        // Validate the starting position.
        Position::from_fen(Arc::clone(&rules), &rules.spec.start_fen.clone())
            .map_err(|e| format!("invalid start FEN: {e}"))?;
        Ok(rules)
    }

    #[inline]
    pub fn width(&self) -> u8 {
        self.spec.width
    }

    #[inline]
    pub fn height(&self) -> u8 {
        self.spec.height
    }

    #[inline]
    pub fn num_squares(&self) -> usize {
        self.spec.width as usize * self.spec.height as usize
    }

    #[inline]
    pub fn piece(&self, kind: PieceKind) -> &KindInfo {
        &self.kinds[kind as usize]
    }

    pub fn num_kinds(&self) -> usize {
        self.kinds.len()
    }

    pub fn kinds_of(&self, color: Color) -> &[PieceKind] {
        &self.army_kinds[color.index()]
    }

    pub fn army(&self, color: Color) -> &Army {
        &self.spec.armies[color.index()]
    }

    pub fn kind_by_symbol(&self, color: Color, symbol: char) -> Option<PieceKind> {
        let s = symbol.to_ascii_uppercase();
        self.army_kinds[color.index()]
            .iter()
            .copied()
            .find(|&k| self.kinds[k as usize].def.symbol == s)
    }

    pub fn start_position(self: &Arc<Self>) -> Position {
        Position::from_fen(Arc::clone(self), &self.spec.start_fen).expect("validated in Ruleset::new")
    }

    // --- geometry ---

    #[inline]
    pub fn file(&self, sq: Sq) -> u8 {
        (sq % self.spec.width as Sq) as u8
    }

    #[inline]
    pub fn rank(&self, sq: Sq) -> u8 {
        (sq / self.spec.width as Sq) as u8
    }

    #[inline]
    pub fn square(&self, file: u8, rank: u8) -> Sq {
        rank as Sq * self.spec.width as Sq + file as Sq
    }

    /// Rank counted from `color`'s back rank.
    #[inline]
    pub fn relative_rank(&self, sq: Sq, color: Color) -> u8 {
        let r = self.rank(sq);
        match color {
            Color::White => r,
            Color::Black => self.spec.height - 1 - r,
        }
    }

    /// Would a step of `dy` ranks from `sq` leave the board over the top or bottom edge?
    #[inline]
    pub fn crosses_rank_edge(&self, sq: Sq, dy: i8) -> bool {
        let r = self.rank(sq) as i32 + dy as i32;
        r < 0 || r >= self.spec.height as i32
    }

    /// Like [`Self::step`], optionally wrapping around the side edges (`files`) and/or the
    /// top/bottom edges (`ranks`).
    #[inline]
    pub fn step_wrapping(&self, sq: Sq, dx: i8, dy: i8, files: bool, ranks: bool) -> Option<Sq> {
        if !files && !ranks {
            return self.step(sq, dx, dy);
        }
        let (w, h) = (self.spec.width as i32, self.spec.height as i32);
        let mut f = self.file(sq) as i32 + dx as i32;
        let mut r = self.rank(sq) as i32 + dy as i32;
        if files {
            f = f.rem_euclid(w);
        }
        if ranks {
            r = r.rem_euclid(h);
        }
        if f < 0 || r < 0 || f >= w || r >= h {
            return None;
        }
        Some(self.square(f as u8, r as u8))
    }

    #[inline]
    pub fn step(&self, sq: Sq, dx: i8, dy: i8) -> Option<Sq> {
        let f = self.file(sq) as i32 + dx as i32;
        let r = self.rank(sq) as i32 + dy as i32;
        if f < 0 || r < 0 || f >= self.spec.width as i32 || r >= self.spec.height as i32 {
            None
        } else {
            Some(self.square(f as u8, r as u8))
        }
    }

    pub fn square_name(&self, sq: Sq) -> String {
        format!("{}{}", (b'a' + self.file(sq)) as char, self.rank(sq) as u32 + 1)
    }

    pub fn parse_square(&self, s: &str) -> Option<Sq> {
        let mut chars = s.chars();
        let f = chars.next()?;
        if !f.is_ascii_lowercase() {
            return None;
        }
        let file = f as u8 - b'a';
        let rank: u8 = chars.as_str().parse().ok()?;
        if file >= self.spec.width || rank == 0 || rank > self.spec.height {
            return None;
        }
        Some(self.square(file, rank - 1))
    }

    /// Where king and rook end up when castling (Chess960 rules, generalised to any width):
    /// towards the rook's side, king on the second-from-edge file, rook just inside it.
    pub fn castle_targets(&self, king: Sq, rook: Sq) -> (Sq, Sq) {
        let w = self.spec.width;
        let rank = self.rank(king);
        let (kf, rf) = if self.file(rook) > self.file(king) { (w - 2, w - 3) } else { (2, 3) };
        (self.square(kf, rank), self.square(rf, rank))
    }
}
