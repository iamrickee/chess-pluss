//! Move generation, driven entirely by `PieceDef` data.

use crate::position::Position;
use crate::rules::*;
use crate::types::*;

impl Position {
    /// All legal moves for the side to move.
    pub fn legal_moves(&mut self) -> Vec<Move> {
        let mut moves = Vec::with_capacity(64);
        self.pseudo_moves(&mut moves);
        if !self.rules.spec.royal_check {
            self.add_double_moves(&mut moves);
            return moves;
        }
        let us = self.side;
        moves.retain(|&m| {
            self.make_move(m);
            let ok = !self.left_royal_unsafe(us);
            self.unmake_move();
            ok
        });
        self.add_double_moves(&mut moves);
        moves
    }

    /// Demonic double move: once per game, not while in check, and the first move
    /// may not give check. Each eligible legal move gets a `double` twin.
    fn add_double_moves(&mut self, moves: &mut Vec<Move>) {
        let us = self.side;
        if !self.double_move_available(us) || self.in_check(us) {
            return;
        }
        let n = moves.len();
        for i in 0..n {
            let m = Move { double: true, ..moves[i] };
            self.make_move(m);
            let gives_check = self.in_check(us.opposite());
            self.unmake_move();
            if !gives_check {
                moves.push(m);
            }
        }
    }

    /// Moves that obey piece movement rules but may leave a royal piece attacked.
    /// (Castling path safety *is* checked here.)
    pub fn pseudo_moves(&self, out: &mut Vec<Move>) {
        let us = self.side;
        let fwd = us.forward();
        let r = &*self.rules;
        for from in 0..r.num_squares() as Sq {
            let Some(p) = self.board[from as usize] else { continue };
            if p.color != us {
                continue;
            }
            let info = r.piece(p.kind);
            let first = out.len();
            for rule in &info.def.moves {
                if !self.condition_ok(rule.condition, from, us) {
                    continue;
                }
                match &rule.movement {
                    Movement::Leap(offsets) => {
                        for &(dx, dy) in offsets {
                            if let Some(to) = r.step(from, dx, dy * fwd) {
                                self.add_target(from, to, from, rule.mode, info, None, out);
                            }
                        }
                    }
                    Movement::Ride { dirs, min, max, hop, wrap, wrap_ranks } => {
                        for &(dx, dy) in dirs {
                            let mut cur = from;
                            let mut n = 0u8;
                            let mut hopped = false;
                            loop {
                                n += 1;
                                if max.is_some_and(|m| n > m) {
                                    break;
                                }
                                let Some(to) = r.step_wrapping(cur, dx, dy * fwd, *wrap, *wrap_ranks) else { break };
                                // A wrapping slide that comes back round to its own square stops.
                                if to == from {
                                    break;
                                }
                                // Crossing the top/bottom edge needs an empty landing square on
                                // the other side (otherwise back ranks would capture straight
                                // across). Side-edge wraps may capture right across the edge.
                                if *wrap_ranks
                                    && r.crosses_rank_edge(cur, dy * fwd)
                                    && self.board[to as usize].is_some()
                                {
                                    break;
                                }
                                let occupied = self.board[to as usize].is_some();
                                if n >= *min {
                                    let passed = (rule.creates_ep && n >= 2 && !hopped).then_some(cur);
                                    self.add_target(from, to, cur, rule.mode, info, passed, out);
                                }
                                if !occupied {
                                    cur = to;
                                    continue;
                                }
                                // Blocked. A hopping piece may pass this one piece (if `hop`
                                // allows its colour) when the square directly behind it is
                                // empty to land on, then keep sliding.
                                let blocker_is_ours = self.board[to as usize].is_some_and(|p| p.color == us);
                                let may_hop = match hop {
                                    Hop::No => false,
                                    Hop::Any => true,
                                    Hop::Own => blocker_is_ours,
                                };
                                if !may_hop || hopped {
                                    break;
                                }
                                hopped = true;
                                n += 1;
                                if max.is_some_and(|m| n > m) {
                                    break;
                                }
                                let Some(land) = r.step_wrapping(to, dx, dy * fwd, *wrap, *wrap_ranks) else { break };
                                if self.board[land as usize].is_some() {
                                    break;
                                }
                                if n >= *min {
                                    self.add_target(from, land, to, rule.mode, info, None, out);
                                }
                                cur = land;
                            }
                        }
                    }
                }
            }
            // Wrapping slides can reach the same square both ways round; keep one copy.
            if info.def.moves.iter().any(|m| matches!(m.movement, Movement::Ride { wrap: true, .. } | Movement::Ride { wrap_ranks: true, .. })) {
                let mut seen = Vec::new();
                let mut i = first;
                while i < out.len() {
                    if seen.contains(&out[i]) {
                        out.remove(i);
                    } else {
                        seen.push(out[i]);
                        i += 1;
                    }
                }
            }
        }
        self.gen_castles(out);
    }

    /// `before` is the last square the piece passes before reaching `to` (`from` for
    /// leapers); an armoured target bounces the attacker back there.
    #[allow(clippy::too_many_arguments)]
    fn add_target(
        &self,
        from: Sq,
        to: Sq,
        before: Sq,
        mode: MoveMode,
        info: &KindInfo,
        ep_passed: Option<Sq>,
        out: &mut Vec<Move>,
    ) {
        let us = self.side;
        match self.board[to as usize] {
            None => {
                if mode != MoveMode::CaptureOnly {
                    match ep_passed {
                        Some(passed) => out.push(Move::new(from, to, MoveFlag::DoubleStep { passed })),
                        None => self.push_with_promotions(from, to, info, out),
                    }
                } else if info.def.captures_ep
                    && let Some(ep) = self.ep
                    && ep.target == to
                    && self.board[ep.victim as usize].is_some_and(|v| {
                        v.color != us && !info.def.cannot_capture.contains(&self.rules.piece(v.kind).def.symbol)
                    })
                {
                    out.push(Move::new(from, to, MoveFlag::EnPassant));
                }
            }
            Some(target) => {
                if target.color != us && mode != MoveMode::MoveOnly {
                    let tinfo = self.rules.piece(target.kind);
                    if info.def.cannot_capture.contains(&tinfo.def.symbol) {
                        return;
                    }
                    if info.def.converts.is_some()
                        && tinfo.counterpart.is_some()
                        && !tinfo.def.royal
                        && tinfo.def.symbol != info.def.symbol
                    {
                        // Conversion takes the whole piece, armour or not. (Taking its
                        // own kind, e.g. pawn takes pawn, is a plain capture.)
                        out.push(Move::new(from, to, MoveFlag::Convert));
                    } else if tinfo.demote_to.is_some() {
                        // Armour: the target is demoted instead of captured and the
                        // attacker stops on the square before contact.
                        out.push(Move::new(from, to, MoveFlag::Strike { bounce: before }));
                    } else if info.def.self_destructs {
                        // It blows up with its victim, so there is nothing to promote.
                        out.push(Move::new(from, to, MoveFlag::Normal));
                    } else {
                        self.push_with_promotions(from, to, info, out);
                    }
                }
            }
        }
    }

    fn push_with_promotions(&self, from: Sq, to: Sq, info: &KindInfo, out: &mut Vec<Move>) {
        if let Some(rank) = info.promo_rank
            && self.rules.relative_rank(to, self.side) == rank
            && !info.promotions.is_empty()
        {
            for &k in &info.promotions {
                out.push(Move::new(from, to, MoveFlag::Promotion(k)));
            }
        } else {
            out.push(Move::new(from, to, MoveFlag::Normal));
        }
    }

    /// Chess960-style castling, generalised: any unmoved castling king with any
    /// unmoved castling rook on the same back rank.
    fn gen_castles(&self, out: &mut Vec<Move>) {
        let r = &*self.rules;
        let us = self.side;
        let back = if us == Color::White { 0 } else { r.height() - 1 };
        let role = |sq: Sq| {
            self.board[sq as usize]
                .filter(|p| p.color == us && self.unmoved.contains(sq))
                .map(|p| r.piece(p.kind).def.castle_role)
        };
        let Some(king) =
            (0..r.width()).map(|f| r.square(f, back)).find(|&sq| role(sq) == Some(CastleRole::King))
        else {
            return;
        };
        let check_safety = r.spec.royal_check && r.piece(self.board[king as usize].unwrap().kind).def.royal;
        if check_safety && self.is_attacked(king, us.opposite()) {
            return;
        }
        let kf = r.file(king);
        for rf in 0..r.width() {
            let rook = r.square(rf, back);
            if role(rook) != Some(CastleRole::Rook) {
                continue;
            }
            let (king_to, rook_to) = r.castle_targets(king, rook);
            let (ktf, rtf) = (r.file(king_to), r.file(rook_to));
            // Every square either piece crosses or lands on must be empty (except the two pieces).
            let lo = kf.min(ktf).min(rf).min(rtf);
            let hi = kf.max(ktf).max(rf).max(rtf);
            let blocked = (lo..=hi).any(|f| {
                let sq = r.square(f, back);
                let crosses = (f >= kf.min(ktf) && f <= kf.max(ktf)) || (f >= rf.min(rtf) && f <= rf.max(rtf));
                crosses && sq != king && sq != rook && self.board[sq as usize].is_some()
            });
            if blocked {
                continue;
            }
            // The king may not pass through an attacked square. (Destination is
            // also verified by the normal legality check after the move.)
            if check_safety {
                let attacked = (kf.min(ktf)..=kf.max(ktf))
                    .any(|f| self.is_attacked(r.square(f, back), us.opposite()));
                if attacked {
                    continue;
                }
            }
            out.push(Move::new(king, king_to, MoveFlag::Castle { rook_from: rook }));
        }
    }
}
