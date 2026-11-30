use std::sync::Arc;

use crate::rules::*;
use crate::types::*;

/// Up to 256 squares.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct SqSet([u64; 4]);

impl SqSet {
    #[inline]
    pub fn contains(&self, sq: Sq) -> bool {
        (self.0[(sq >> 6) as usize] >> (sq & 63)) & 1 != 0
    }
    #[inline]
    pub fn insert(&mut self, sq: Sq) {
        self.0[(sq >> 6) as usize] |= 1 << (sq & 63);
    }
    #[inline]
    pub fn remove(&mut self, sq: Sq) {
        self.0[(sq >> 6) as usize] &= !(1 << (sq & 63));
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct EpInfo {
    /// Square a capturing piece lands on.
    pub target: Sq,
    /// Square of the piece that gets captured.
    pub victim: Sq,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum WinReason {
    Checkmate,
    /// The loser gave up. Never produced by `Position::outcome`; front ends set it.
    Resignation,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum DrawReason {
    Stalemate,
    FiftyMove,
    Repetition,
    BareRoyals,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum GameOutcome {
    Win { winner: Color, reason: WinReason },
    Draw(DrawReason),
}

#[derive(Clone, Debug)]
pub(crate) struct Undo {
    mv: Move,
    moved: Piece,
    captured: Option<(Piece, Sq)>,
    /// Square where a captured piece's respawn rose, if any.
    respawned: Option<Sq>,
    /// Enemy piece destroyed by a rising respawn (see `PieceDef::respawn_crushes`).
    crushed: Option<(Piece, Sq)>,
    ep: Option<EpInfo>,
    halfmove: u32,
    unmoved: SqSet,
    turned: [bool; 2],
    hash: u64,
}

#[derive(Clone)]
pub struct Position {
    pub(crate) rules: Arc<Ruleset>,
    pub(crate) board: Vec<Option<Piece>>,
    pub(crate) side: Color,
    pub(crate) ep: Option<EpInfo>,
    pub(crate) halfmove: u32,
    pub(crate) fullmove: u32,
    /// Pieces that have not moved yet (drives castling rights).
    pub(crate) unmoved: SqSet,
    /// Per colour: the king has been turned over (the once-per-game double move is used).
    pub(crate) turned: [bool; 2],
    pub(crate) hash: u64,
    pub(crate) undo: Vec<Undo>,
}

impl std::fmt::Debug for Position {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.to_fen())
    }
}

impl Position {
    // ------------------------------------------------------------------
    // Accessors
    // ------------------------------------------------------------------

    pub fn rules(&self) -> &Arc<Ruleset> {
        &self.rules
    }
    #[inline]
    pub fn piece_at(&self, sq: Sq) -> Option<Piece> {
        self.board[sq as usize]
    }
    #[inline]
    pub fn side_to_move(&self) -> Color {
        self.side
    }
    pub fn ep(&self) -> Option<EpInfo> {
        self.ep
    }
    pub fn halfmove_clock(&self) -> u32 {
        self.halfmove
    }
    pub fn fullmove_number(&self) -> u32 {
        self.fullmove
    }
    #[inline]
    pub fn hash(&self) -> u64 {
        self.hash
    }
    /// Number of moves made since this position was created from FEN.
    pub fn ply(&self) -> usize {
        self.undo.len()
    }
    pub fn last_move(&self) -> Option<Move> {
        self.undo.last().map(|u| u.mv)
    }
    /// Has `color` turned its king over (used its double move)?
    pub fn king_turned(&self, color: Color) -> bool {
        self.turned[color.index()]
    }
    /// Can `color` still use a double move (army has one and it is unused)?
    pub fn double_move_available(&self, color: Color) -> bool {
        self.rules.army(color).double_move && !self.turned[color.index()]
    }
    pub fn is_unmoved(&self, sq: Sq) -> bool {
        self.unmoved.contains(sq)
    }
    pub fn pieces(&self) -> impl Iterator<Item = (Sq, Piece)> + '_ {
        self.board.iter().enumerate().filter_map(|(i, p)| p.map(|p| (i as Sq, p)))
    }

    // ------------------------------------------------------------------
    // FEN
    // ------------------------------------------------------------------

    pub fn from_fen(rules: Arc<Ruleset>, fen: &str) -> Result<Position, String> {
        let parts: Vec<&str> = fen.split_whitespace().collect();
        if parts.is_empty() {
            return Err("empty FEN".into());
        }
        let (w, h) = (rules.width(), rules.height());
        let mut board = vec![None; rules.num_squares()];

        let rows: Vec<&str> = parts[0].split('/').collect();
        if rows.len() != h as usize {
            return Err(format!("expected {h} ranks, found {}", rows.len()));
        }
        for (i, row) in rows.iter().enumerate() {
            let rank = h - 1 - i as u8;
            let mut file: u32 = 0;
            let mut chars = row.chars().peekable();
            while let Some(c) = chars.next() {
                if let Some(d) = c.to_digit(10) {
                    let mut n = d;
                    while let Some(d2) = chars.peek().and_then(|c| c.to_digit(10)) {
                        n = n * 10 + d2;
                        chars.next();
                    }
                    file += n;
                } else {
                    let color = if c.is_ascii_uppercase() { Color::White } else { Color::Black };
                    let kind = rules
                        .kind_by_symbol(color, c)
                        .ok_or_else(|| format!("unknown piece '{c}' for {}", color.name()))?;
                    if file >= w as u32 {
                        return Err(format!("rank {} too long", rank + 1));
                    }
                    board[rules.square(file as u8, rank) as usize] = Some(Piece { kind, color });
                    file += 1;
                }
            }
            if file != w as u32 {
                return Err(format!("rank {} has {file} files, expected {w}", rank + 1));
            }
        }

        let side = match parts.get(1).copied().unwrap_or("w") {
            "w" => Color::White,
            "b" => Color::Black,
            s => return Err(format!("bad side to move '{s}'")),
        };

        let mut pos = Position {
            rules: Arc::clone(&rules),
            board,
            side,
            ep: None,
            halfmove: 0,
            fullmove: 1,
            unmoved: SqSet::default(),
            turned: [false; 2],
            hash: 0,
            undo: Vec::new(),
        };

        // Castling: K/Q = outermost rook on that side, or a file letter (Shredder/X-FEN).
        let castling = parts.get(2).copied().unwrap_or("-");
        if castling != "-" {
            for c in castling.chars() {
                let color = if c.is_ascii_uppercase() { Color::White } else { Color::Black };
                let back = if color == Color::White { 0 } else { h - 1 };
                let king = (0..w).map(|f| rules.square(f, back)).find(|&sq| {
                    pos.board[sq as usize].is_some_and(|p| {
                        p.color == color && rules.piece(p.kind).def.castle_role == CastleRole::King
                    })
                });
                let Some(king) = king else {
                    return Err(format!("castling right '{c}' but no castling king"));
                };
                let is_rook = |sq: Sq| {
                    pos.board[sq as usize].is_some_and(|p| {
                        p.color == color && rules.piece(p.kind).def.castle_role == CastleRole::Rook
                    })
                };
                let kf = rules.file(king);
                let rook = match c.to_ascii_uppercase() {
                    'K' => (kf + 1..w).rev().map(|f| rules.square(f, back)).find(|&s| is_rook(s)),
                    'Q' => (0..kf).map(|f| rules.square(f, back)).find(|&s| is_rook(s)),
                    l if l.is_ascii_uppercase() => {
                        let f = l as u8 - b'A';
                        (f < w).then(|| rules.square(f, back)).filter(|&s| is_rook(s))
                    }
                    _ => None,
                };
                let Some(rook) = rook else {
                    return Err(format!("castling right '{c}' has no matching rook"));
                };
                pos.unmoved.insert(king);
                pos.unmoved.insert(rook);
            }
        }

        if let Some(&ep) = parts.get(3)
            && ep != "-"
        {
            let target = rules.parse_square(ep).ok_or_else(|| format!("bad ep square '{ep}'"))?;
            let mover = side.opposite();
            let victim = rules
                .step(target, 0, mover.forward())
                .ok_or_else(|| "ep square on edge".to_string())?;
            pos.ep = Some(EpInfo { target, victim });
        }
        if let Some(hm) = parts.get(4) {
            pos.halfmove = hm.parse().map_err(|_| "bad halfmove clock")?;
        }
        if let Some(fm) = parts.get(5) {
            pos.fullmove = fm.parse().map_err(|_| "bad fullmove number")?;
        }
        // Optional 7th field: colours whose king is turned over ("w", "b", "wb").
        if let Some(t) = parts.get(6) {
            for c in t.chars() {
                match c {
                    'w' => pos.turned[0] = true,
                    'b' => pos.turned[1] = true,
                    '-' => {}
                    _ => return Err(format!("bad turned-king field '{t}'")),
                }
            }
        }
        pos.hash = pos.compute_hash();
        Ok(pos)
    }

    pub fn to_fen(&self) -> String {
        let r = &self.rules;
        let (w, h) = (r.width(), r.height());
        let mut s = String::new();
        for rank in (0..h).rev() {
            let mut empty = 0;
            for file in 0..w {
                match self.board[r.square(file, rank) as usize] {
                    None => empty += 1,
                    Some(p) => {
                        if empty > 0 {
                            s += &empty.to_string();
                            empty = 0;
                        }
                        let sym = r.piece(p.kind).def.symbol;
                        s.push(if p.color == Color::White { sym } else { sym.to_ascii_lowercase() });
                    }
                }
            }
            if empty > 0 {
                s += &empty.to_string();
            }
            if rank > 0 {
                s.push('/');
            }
        }
        s.push_str(if self.side == Color::White { " w " } else { " b " });

        let mut castling = String::new();
        for color in Color::ALL {
            let back = if color == Color::White { 0 } else { h - 1 };
            let role_at = |f: u8| {
                let sq = r.square(f, back);
                self.board[sq as usize]
                    .filter(|p| p.color == color && self.unmoved.contains(sq))
                    .map(|p| r.piece(p.kind).def.castle_role)
            };
            let Some(kf) = (0..w).find(|&f| role_at(f) == Some(CastleRole::King)) else { continue };
            let is_rook = |f: u8| role_at(f) == Some(CastleRole::Rook);
            let mut marks = Vec::new();
            for f in (kf + 1..w).rev() {
                if is_rook(f) {
                    let outermost = !(f + 1..w).any(|g| {
                        self.board[r.square(g, back) as usize].is_some_and(|p| {
                            p.color == color && r.piece(p.kind).def.castle_role == CastleRole::Rook
                        })
                    });
                    marks.push(if outermost { 'K' } else { (b'A' + f) as char });
                }
            }
            for f in 0..kf {
                if is_rook(f) {
                    let outermost = !(0..f).any(|g| {
                        self.board[r.square(g, back) as usize].is_some_and(|p| {
                            p.color == color && r.piece(p.kind).def.castle_role == CastleRole::Rook
                        })
                    });
                    marks.push(if outermost { 'Q' } else { (b'A' + f) as char });
                }
            }
            for m in marks {
                castling.push(if color == Color::White { m } else { m.to_ascii_lowercase() });
            }
        }
        s += if castling.is_empty() { "-" } else { &castling };
        s.push(' ');
        s += &self.ep.map_or("-".to_string(), |e| r.square_name(e.target));
        s += &format!(" {} {}", self.halfmove, self.fullmove);
        if self.turned.iter().any(|&t| t) {
            s.push(' ');
            if self.turned[0] {
                s.push('w');
            }
            if self.turned[1] {
                s.push('b');
            }
        }
        s
    }

    pub(crate) fn compute_hash(&self) -> u64 {
        let z = &self.rules.zobrist;
        let mut h = 0;
        for (sq, p) in self.pieces() {
            h ^= z.piece(p, sq);
            if self.unmoved.contains(sq) {
                h ^= z.unmoved[sq as usize];
            }
        }
        if self.side == Color::Black {
            h ^= z.side;
        }
        if let Some(e) = self.ep {
            h ^= z.ep[e.target as usize];
        }
        for c in Color::ALL {
            if self.turned[c.index()] {
                h ^= z.turned[c.index()];
            }
        }
        h
    }

    /// Where the piece on `sq` could move if it were its side's turn: its legal
    /// moves now if it is, otherwise as if the other side passed. Used to show an
    /// opponent's range. Double-move starts (Demonic) are left out.
    pub fn reach(&self, sq: Sq) -> Vec<Move> {
        let Some(p) = self.piece_at(sq) else { return Vec::new() };
        let mut pos = self.clone();
        if pos.side != p.color {
            pos.side = p.color;
            pos.ep = None;
            pos.hash = pos.compute_hash();
        }
        pos.legal_moves().into_iter().filter(|m| m.from == sq && !m.double).collect()
    }

    /// For testing: hands the move to `color` without making a move.
    #[doc(hidden)]
    pub fn set_side_to_move_for_testing(&mut self, color: Color) {
        self.side = color;
        self.ep = None;
        self.hash = self.compute_hash();
    }

    /// For testing: incremental hash matches a from-scratch recomputation.
    pub fn hash_is_consistent(&self) -> bool {
        self.hash == self.compute_hash()
    }

    // ------------------------------------------------------------------
    // Make / unmake
    // ------------------------------------------------------------------

    /// Applies a move without legality checks. Use moves from `legal_moves()`.
    pub fn make_move(&mut self, m: Move) {
        let z = &self.rules.zobrist;
        let us = self.side;
        let moved = self.board[m.from as usize].expect("make_move: no piece on from-square");
        let mut undo = Undo {
            mv: m,
            moved,
            captured: None,
            respawned: None,
            crushed: None,
            ep: self.ep,
            halfmove: self.halfmove,
            unmoved: self.unmoved,
            turned: self.turned,
            hash: self.hash,
        };
        let mut h = self.hash ^ z.side;
        if let Some(e) = self.ep.take() {
            h ^= z.ep[e.target as usize];
        }
        let mut reset_clock = self.rules.piece(moved.kind).def.resets_move_clock;

        match m.flag {
            MoveFlag::Castle { rook_from } => {
                let (_, rook_to) = self.rules.castle_targets(m.from, rook_from);
                let king = self.board[m.from as usize].take().unwrap();
                let rook = self.board[rook_from as usize].take().unwrap();
                h ^= z.piece(king, m.from) ^ z.piece(rook, rook_from);
                self.board[m.to as usize] = Some(king);
                self.board[rook_to as usize] = Some(rook);
                h ^= z.piece(king, m.to) ^ z.piece(rook, rook_to);
                if self.unmoved.contains(rook_from) {
                    self.unmoved.remove(rook_from);
                    h ^= z.unmoved[rook_from as usize];
                }
            }
            MoveFlag::Strike { bounce } => {
                // Armour: the target is demoted in place, the attacker stops short.
                let target = self.board[m.to as usize].expect("strike without a target");
                let demoted = Piece {
                    kind: self.rules.piece(target.kind).demote_to.expect("strike target is armoured"),
                    color: target.color,
                };
                undo.captured = Some((target, m.to));
                self.board[m.to as usize] = Some(demoted);
                h ^= z.piece(target, m.to) ^ z.piece(demoted, m.to);
                if bounce != m.from {
                    self.board[m.from as usize] = None;
                    self.board[bounce as usize] = Some(moved);
                    h ^= z.piece(moved, m.from) ^ z.piece(moved, bounce);
                }
                if self.rules.piece(moved.kind).def.self_destructs {
                    self.board[bounce as usize] = None;
                    h ^= z.piece(moved, bounce);
                }
                reset_clock = true;
            }
            MoveFlag::Convert => {
                // The target changes sides in place; the converter stays or vanishes.
                let target = self.board[m.to as usize].expect("convert without a target");
                let converted = Piece {
                    kind: self.rules.piece(target.kind).counterpart.expect("convert target has a counterpart"),
                    color: us,
                };
                undo.captured = Some((target, m.to));
                self.board[m.to as usize] = Some(converted);
                h ^= z.piece(target, m.to) ^ z.piece(converted, m.to);
                if self.rules.piece(moved.kind).def.converts == Some(Conversion::Transform) {
                    self.board[m.from as usize] = None;
                    h ^= z.piece(moved, m.from);
                }
                reset_clock = true;
            }
            _ => {
                self.board[m.from as usize] = None;
                h ^= z.piece(moved, m.from);
                let cap_sq = match m.flag {
                    MoveFlag::EnPassant => undo.ep.expect("en passant without ep square").victim,
                    _ => m.to,
                };
                if let Some(c) = self.board[cap_sq as usize].take() {
                    h ^= z.piece(c, cap_sq);
                    undo.captured = Some((c, cap_sq));
                    reset_clock = true;
                }
                let placed = match m.flag {
                    MoveFlag::Promotion(kind) => Piece { kind, color: us },
                    _ => moved,
                };
                self.board[m.to as usize] = Some(placed);
                h ^= z.piece(placed, m.to);
                // Self-destruct: a capturing piece that blows up with its victim.
                if undo.captured.is_some() && self.rules.piece(moved.kind).def.self_destructs {
                    self.board[m.to as usize] = None;
                    h ^= z.piece(placed, m.to);
                }
                // Respawn: the captured piece rises again on its owner's second rank,
                // same file, if that square is empty (or, for crushing respawns, holds
                // an enemy piece, which is destroyed: even a king, which makes the
                // capture illegal, see `left_royal_unsafe`).
                if let Some((c, cap_sq)) = undo.captured
                    && let Some(kind) = self.rules.piece(c.kind).respawn_as
                {
                    let rank = match c.color {
                        Color::White => 1,
                        Color::Black => self.rules.spec.height - 2,
                    };
                    let grave = self.rules.square(self.rules.file(cap_sq), rank);
                    let occupant = self.board[grave as usize];
                    let can_rise = match occupant {
                        None => true,
                        Some(o) => {
                            self.rules.piece(c.kind).def.respawn_crushes
                                && o.color != c.color
                            }
                    };
                    // Armour holds: an armoured enemy piece is cracked (demoted) instead of
                    // destroyed, and no pawn rises.
                    let armoured = occupant
                        .filter(|o| can_rise && o.color != c.color)
                        .and_then(|o| self.rules.piece(o.kind).demote_to.map(|d| (o, d)));
                    if let Some((o, demote)) = armoured {
                        let cracked = Piece { kind: demote, color: o.color };
                        self.board[grave as usize] = Some(cracked);
                        h ^= z.piece(o, grave) ^ z.piece(cracked, grave);
                        undo.crushed = Some((o, grave));
                    } else if can_rise {
                        if let Some(o) = occupant {
                            h ^= z.piece(o, grave);
                            undo.crushed = Some((o, grave));
                            if self.unmoved.contains(grave) {
                                self.unmoved.remove(grave);
                                h ^= z.unmoved[grave as usize];
                            }
                        }
                        let risen = Piece { kind, color: c.color };
                        self.board[grave as usize] = Some(risen);
                        h ^= z.piece(risen, grave);
                        undo.respawned = Some(grave);
                    }
                }
                if let MoveFlag::DoubleStep { passed } = m.flag {
                    self.ep = Some(EpInfo { target: passed, victim: m.to });
                    h ^= z.ep[passed as usize];
                }
            }
        }
        // Moving a piece (or capturing one) ends its "unmoved" status, e.g. castling rights.
        for sq in [m.from, m.to] {
            if self.unmoved.contains(sq) {
                self.unmoved.remove(sq);
                h ^= z.unmoved[sq as usize];
            }
        }

        self.halfmove = if reset_clock { 0 } else { self.halfmove + 1 };
        if m.double {
            // Turn the king over and keep the move.
            self.turned[us.index()] = true;
            h ^= z.turned[us.index()] ^ z.side;
        } else {
            if us == Color::Black {
                self.fullmove += 1;
            }
            self.side = us.opposite();
        }
        self.hash = h;
        self.undo.push(undo);
    }

    pub fn unmake_move(&mut self) {
        let u = self.undo.pop().expect("unmake_move: nothing to undo");
        let m = u.mv;
        if !m.double {
            self.side = self.side.opposite();
            if self.side == Color::Black {
                self.fullmove -= 1;
            }
        }
        match m.flag {
            MoveFlag::Castle { rook_from } => {
                let (_, rook_to) = self.rules.castle_targets(m.from, rook_from);
                let king = self.board[m.to as usize].take();
                let rook = self.board[rook_to as usize].take();
                self.board[m.from as usize] = king;
                self.board[rook_from as usize] = rook;
            }
            MoveFlag::Strike { bounce } => {
                if bounce != m.from {
                    self.board[bounce as usize] = None;
                }
                self.board[m.from as usize] = Some(u.moved);
                if let Some((c, sq)) = u.captured {
                    self.board[sq as usize] = Some(c);
                }
            }
            MoveFlag::Convert => {
                self.board[m.from as usize] = Some(u.moved);
                if let Some((c, sq)) = u.captured {
                    self.board[sq as usize] = Some(c);
                }
            }
            _ => {
                if let Some(grave) = u.respawned {
                    self.board[grave as usize] = None;
                }
                if let Some((p, sq)) = u.crushed {
                    self.board[sq as usize] = Some(p);
                }
                self.board[m.to as usize] = None;
                self.board[m.from as usize] = Some(u.moved);
                if let Some((c, sq)) = u.captured {
                    self.board[sq as usize] = Some(c);
                }
            }
        }
        self.ep = u.ep;
        self.halfmove = u.halfmove;
        self.unmoved = u.unmoved;
        self.turned = u.turned;
        self.hash = u.hash;
    }

    // ------------------------------------------------------------------
    // Attacks
    // ------------------------------------------------------------------

    #[inline]
    pub(crate) fn condition_ok(&self, cond: Condition, sq: Sq, color: Color) -> bool {
        match cond {
            Condition::Always => true,
            Condition::OnRank(r) => self.rules.relative_rank(sq, color) == r,
        }
    }

    /// Is `sq` attacked by any piece of `by`? Works by reversing each capture rule.
    pub fn is_attacked(&self, sq: Sq, by: Color) -> bool {
        let r = &*self.rules;
        let fwd = by.forward();
        let occupant = self.board[sq as usize].map(|p| r.piece(p.kind).def.symbol);
        for &kind in r.kinds_of(by) {
            let target = Some(Piece { kind, color: by });
            let def = &r.piece(kind).def;
            if occupant.is_some_and(|s| def.cannot_capture.contains(&s)) {
                continue;
            }
            for rule in &def.moves {
                if rule.mode == MoveMode::MoveOnly {
                    continue;
                }
                match &rule.movement {
                    Movement::Leap(offsets) => {
                        for &(dx, dy) in offsets {
                            if let Some(from) = r.step(sq, -dx, -dy * fwd)
                                && self.board[from as usize] == target
                                && self.condition_ok(rule.condition, from, by)
                            {
                                return true;
                            }
                        }
                    }
                    Movement::Ride { dirs, min, max, hop, wrap, wrap_ranks } => {
                        // Walk backwards from the target towards a potential attacker.
                        for &(dx, dy) in dirs {
                            let mut cur = sq;
                            let mut n = 0u8;
                            let mut hopped = false;
                            let mut empty_run = 0u8; // empty squares since the last piece
                            loop {
                                n += 1;
                                if max.is_some_and(|m| n > m) {
                                    break;
                                }
                                let Some(next) = r.step_wrapping(cur, -dx, -dy * fwd, *wrap, *wrap_ranks) else { break };
                                if next == sq {
                                    break; // wrapped all the way round
                                }
                                // Seen forwards, this step crosses the top/bottom edge into `cur`,
                                // which must be an empty landing square (so not the target itself).
                                if *wrap_ranks && r.crosses_rank_edge(cur, -dy * fwd) && cur == sq {
                                    break;
                                }
                                cur = next;
                                let Some(p) = self.board[cur as usize] else {
                                    empty_run += 1;
                                    continue;
                                };
                                if n >= *min && Some(p) == target && self.condition_ok(rule.condition, cur, by) {
                                    return true;
                                }
                                // A hopper can pass this piece only if it lands on an empty
                                // square right behind it (i.e. we walked over one to get here).
                                let may_hop = match hop {
                                    Hop::No => false,
                                    Hop::Any => true,
                                    Hop::Own => p.color == by,
                                };
                                if may_hop && !hopped && empty_run >= 1 {
                                    hopped = true;
                                    empty_run = 0;
                                    continue;
                                }
                                break;
                            }
                        }
                    }
                }
            }
        }
        false
    }

    pub fn royal_squares(&self, color: Color) -> Vec<Sq> {
        self.pieces()
            .filter(|(_, p)| p.color == color && self.rules.piece(p.kind).def.royal)
            .map(|(sq, _)| sq)
            .collect()
    }

    /// Is any royal piece of `color` attacked?
    /// After making a move for `color`: is that move illegal because it leaves a
    /// royal piece of `color` attacked, or destroyed one (a crushing respawn)?
    pub fn left_royal_unsafe(&self, color: Color) -> bool {
        let crushed_own_royal = self.undo.last().and_then(|u| u.crushed).is_some_and(|(p, _)| {
            p.color == color && self.rules.piece(p.kind).def.royal
        });
        crushed_own_royal || self.in_check(color)
    }

    pub fn in_check(&self, color: Color) -> bool {
        let them = color.opposite();
        self.board.iter().enumerate().any(|(i, p)| {
            p.is_some_and(|p| p.color == color && self.rules.piece(p.kind).def.royal)
                && self.is_attacked(i as Sq, them)
        })
    }

    // ------------------------------------------------------------------
    // Game state
    // ------------------------------------------------------------------

    /// How many times the current position occurred before (since the last irreversible move).
    pub fn repetition_count(&self) -> usize {
        let lim = (self.halfmove as usize).min(self.undo.len());
        self.undo.iter().rev().take(lim).filter(|u| u.hash == self.hash).count()
    }

    pub fn only_royals_left(&self) -> bool {
        self.pieces().all(|(_, p)| self.rules.piece(p.kind).def.royal)
    }

    /// Result of the game if it is over in this position.
    pub fn outcome(&mut self) -> Option<GameOutcome> {
        let us = self.side;
        let them = us.opposite();
        if self.legal_moves().is_empty() {
            if self.in_check(us)
                && self.rules.army(them).win_conditions.contains(&WinCondition::Checkmate)
            {
                return Some(GameOutcome::Win { winner: them, reason: WinReason::Checkmate });
            }
            return Some(GameOutcome::Draw(DrawReason::Stalemate));
        }
        let d = &self.rules.spec.draw_rules;
        if d.fifty_move && self.halfmove >= 100 {
            return Some(GameOutcome::Draw(DrawReason::FiftyMove));
        }
        if d.repetition && self.repetition_count() >= 2 {
            return Some(GameOutcome::Draw(DrawReason::Repetition));
        }
        if d.bare_royals && self.only_royals_left() {
            return Some(GameOutcome::Draw(DrawReason::BareRoyals));
        }
        None
    }

    // ------------------------------------------------------------------
    // Notation
    // ------------------------------------------------------------------

    pub fn is_capture(&self, m: Move) -> bool {
        match m.flag {
            MoveFlag::EnPassant | MoveFlag::Strike { .. } | MoveFlag::Convert => true,
            MoveFlag::Castle { .. } => false,
            _ => self.board[m.to as usize].is_some(),
        }
    }

    /// Human-readable long algebraic, e.g. `Ng1-f3`, `e4xd5`, `e7-e8=Q`, `O-O`.
    /// Must be called *before* the move is made.
    pub fn move_name(&self, m: Move) -> String {
        let r = &self.rules;
        if let MoveFlag::Castle { rook_from } = m.flag {
            return if r.file(rook_from) > r.file(m.from) { "O-O".into() } else { "O-O-O".into() };
        }
        let Some(p) = self.board[m.from as usize] else { return "??".into() };
        let def = &r.piece(p.kind).def;
        let mut s = String::new();
        if def.promotion.is_none() && def.symbol != 'P' {
            s.push(def.symbol);
        }
        s += &r.square_name(m.from);
        s.push(if self.is_capture(m) { 'x' } else { '-' });
        s += &r.square_name(m.to);
        if let MoveFlag::Promotion(k) = m.flag {
            s.push('=');
            s.push(r.piece(k).def.symbol);
        }
        if let MoveFlag::Strike { bounce } = m.flag {
            // Armour hit: show where the attacker ends up.
            s += &format!(" (armour; to {})", r.square_name(bounce));
        }
        if m.double {
            s.insert_str(0, "(turns king) ");
        }
        if m.flag == MoveFlag::Convert {
            s += match def.converts {
                Some(Conversion::Transform) => " (transforms)",
                _ => " (converts)",
            };
        }
        s
    }

    /// UCI-style coordinates (`e2e4`, `e7e8q`). Castling is encoded king-takes-rook (`e1h1`),
    /// which is unambiguous in Chess960.
    pub fn move_uci(&self, m: Move) -> String {
        let r = &self.rules;
        let to = match m.flag {
            MoveFlag::Castle { rook_from } => rook_from,
            _ => m.to,
        };
        let mut s = r.square_name(m.from) + &r.square_name(to);
        if let MoveFlag::Promotion(k) = m.flag {
            s.push(r.piece(k).def.symbol.to_ascii_lowercase());
        }
        if m.double {
            s.push('*');
        }
        s
    }

    /// Finds the legal move with the given UCI string (also accepts king-to-destination castling).
    pub fn parse_uci(&mut self, s: &str) -> Option<Move> {
        let moves = self.legal_moves();
        if let Some(m) = moves.iter().copied().find(|&m| self.move_uci(m) == s) {
            return Some(m);
        }
        let r = Arc::clone(&self.rules);
        moves.into_iter().find(|m| {
            !m.double
                && matches!(m.flag, MoveFlag::Castle { .. })
                && r.square_name(m.from) + &r.square_name(m.to) == s
        })
    }
}
