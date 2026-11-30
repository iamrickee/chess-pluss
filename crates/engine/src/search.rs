//! Generic alpha-beta search: iterative deepening, transposition table,
//! quiescence, check extension, killer moves. Nothing here is chess-specific.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

// `web_time::Instant` is `std::time::Instant` on native and `performance.now()` in browsers.
use web_time::Instant;

use crate::eval::evaluate;
use crate::position::Position;
use crate::rng::Rng;
use crate::rules::WinCondition;
use crate::types::*;

pub const MATE: i32 = 1_000_000;
const INF: i32 = 2_000_000;
const MATE_BOUND: i32 = MATE - 1000;
const MAX_PLY: usize = 64;
const TT_SIZE: usize = 1 << 18;

#[derive(Clone, Debug)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SearchLimits {
    pub max_depth: u8,
    pub time_limit: Option<Duration>,
    /// Random +/- centipawns added to each root move (weaker, more varied play).
    pub root_noise: i32,
    pub seed: u64,
}

impl Default for SearchLimits {
    fn default() -> Self {
        SearchLimits { max_depth: 4, time_limit: None, root_noise: 0, seed: 0 }
    }
}

#[derive(Clone, Debug)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SearchResult {
    pub best_move: Option<Move>,
    /// Centipawns from the side to move's view; |score| > MATE - 1000 means forced mate.
    pub score: i32,
    pub depth: u8,
    pub nodes: u64,
    pub elapsed: Duration,
}

pub fn is_mate_score(score: i32) -> bool {
    score.abs() > MATE_BOUND
}

/// Searches `pos` (which is cloned) until a limit is hit or `stop` is set.
pub fn search(pos: &Position, limits: &SearchLimits, stop: &AtomicBool) -> SearchResult {
    let mut pos = pos.clone();
    let mut s = Searcher {
        limits,
        stop,
        start: Instant::now(),
        nodes: 0,
        aborted: false,
        tt: vec![None; TT_SIZE],
        killers: [[None; 2]; MAX_PLY],
        rng: Rng::new(limits.seed),
    };
    s.run(&mut pos)
}

#[derive(Copy, Clone)]
enum Bound {
    Exact,
    Lower,
    Upper,
}

#[derive(Copy, Clone)]
struct TtEntry {
    key: u64,
    mv: Option<Move>,
    score: i32,
    depth: i8,
    bound: Bound,
}

struct Searcher<'a> {
    limits: &'a SearchLimits,
    stop: &'a AtomicBool,
    start: Instant,
    nodes: u64,
    aborted: bool,
    tt: Vec<Option<TtEntry>>,
    killers: [[Option<Move>; 2]; MAX_PLY],
    rng: Rng,
}

fn score_to_tt(s: i32, ply: usize) -> i32 {
    if s > MATE_BOUND {
        s + ply as i32
    } else if s < -MATE_BOUND {
        s - ply as i32
    } else {
        s
    }
}

fn score_from_tt(s: i32, ply: usize) -> i32 {
    if s > MATE_BOUND {
        s - ply as i32
    } else if s < -MATE_BOUND {
        s + ply as i32
    } else {
        s
    }
}

impl Searcher<'_> {
    fn run(&mut self, pos: &mut Position) -> SearchResult {
        let legal = pos.legal_moves();
        let mut result = SearchResult {
            best_move: legal.first().copied(),
            score: 0,
            depth: 0,
            nodes: 0,
            elapsed: Duration::ZERO,
        };
        if legal.len() <= 1 {
            return result;
        }
        let noise = self.limits.root_noise;
        let mut root: Vec<(Move, i32)> = legal
            .into_iter()
            .map(|m| (m, if noise > 0 { self.rng.range(-noise, noise) } else { 0 }))
            .collect();
        self.order_root(pos, &mut root);

        for depth in 1..=self.limits.max_depth.max(1) {
            let mut alpha = -INF;
            let mut best: Option<(usize, i32)> = None;
            for (i, &(m, nz)) in root.iter().enumerate() {
                pos.make_move(m);
                // With noise, every root move needs an exact score, so use a full window.
                let a = if noise > 0 { -INF } else { alpha };
                let mut score = if m.double {
                    self.negamax(pos, depth as i32 - 1, a, INF, 1)
                } else {
                    -self.negamax(pos, depth as i32 - 1, -INF, -a, 1)
                };
                pos.unmake_move();
                if self.aborted {
                    break;
                }
                if !is_mate_score(score) {
                    score += nz;
                }
                if best.is_none_or(|(_, b)| score > b) {
                    best = Some((i, score));
                }
                alpha = alpha.max(score);
            }
            // Partial iterations are still usable: the previous best is searched first,
            // so anything that beat it is at least as good.
            if let Some((i, score)) = best {
                result.best_move = Some(root[i].0);
                result.score = score;
                if !self.aborted {
                    result.depth = depth;
                }
                let entry = root.remove(i);
                root.insert(0, entry);
            }
            if self.aborted || is_mate_score(result.score) {
                break;
            }
            if let Some(t) = self.limits.time_limit
                && self.start.elapsed() > t / 2
            {
                break;
            }
        }
        result.nodes = self.nodes;
        result.elapsed = self.start.elapsed();
        result
    }

    fn should_stop(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
            || self.limits.time_limit.is_some_and(|t| self.start.elapsed() >= t)
    }

    fn tick(&mut self) {
        self.nodes += 1;
        if self.nodes & 2047 == 0 && self.should_stop() {
            self.aborted = true;
        }
    }

    fn negamax(&mut self, pos: &mut Position, mut depth: i32, mut alpha: i32, beta: i32, ply: usize) -> i32 {
        self.tick();
        if self.aborted {
            return 0;
        }
        if ply >= MAX_PLY {
            return evaluate(pos);
        }
        let draws = &pos.rules().spec.draw_rules;
        if (draws.fifty_move && pos.halfmove_clock() >= 100)
            || (draws.repetition && pos.repetition_count() >= 1)
        {
            return 0;
        }

        let us = pos.side_to_move();
        let in_check = pos.in_check(us);
        if in_check {
            depth += 1;
        }
        if depth <= 0 {
            return self.quiesce(pos, alpha, beta, ply);
        }

        let key = pos.hash();
        let slot = (key as usize) & (TT_SIZE - 1);
        let mut tt_move = None;
        if let Some(e) = self.tt[slot]
            && e.key == key
        {
            tt_move = e.mv;
            if e.depth as i32 >= depth {
                let s = score_from_tt(e.score, ply);
                match e.bound {
                    Bound::Exact => return s,
                    Bound::Lower if s >= beta => return s,
                    Bound::Upper if s <= alpha => return s,
                    _ => {}
                }
            }
        }

        let mut moves = pos.legal_moves();
        if moves.is_empty() {
            let mated = in_check
                && pos.rules().army(us.opposite()).win_conditions.contains(&WinCondition::Checkmate);
            return if mated { -MATE + ply as i32 } else { 0 };
        }
        self.order(pos, &mut moves, tt_move, ply);

        let orig_alpha = alpha;
        let mut best = -INF;
        let mut best_move = None;
        for m in moves {
            let quiet = !pos.is_capture(m) && !matches!(m.flag, MoveFlag::Promotion(_));
            pos.make_move(m);
            // A double move keeps the turn: same side, so no negation.
            let score = if m.double {
                self.negamax(pos, depth - 1, alpha, beta, ply + 1)
            } else {
                -self.negamax(pos, depth - 1, -beta, -alpha, ply + 1)
            };
            pos.unmake_move();
            if self.aborted {
                return 0;
            }
            if score > best {
                best = score;
                best_move = Some(m);
            }
            alpha = alpha.max(score);
            if alpha >= beta {
                if quiet && self.killers[ply][0] != Some(m) {
                    self.killers[ply][1] = self.killers[ply][0];
                    self.killers[ply][0] = Some(m);
                }
                break;
            }
        }

        let bound = if best <= orig_alpha {
            Bound::Upper
        } else if best >= beta {
            Bound::Lower
        } else {
            Bound::Exact
        };
        self.tt[slot] = Some(TtEntry {
            key,
            mv: best_move,
            score: score_to_tt(best, ply),
            depth: depth.min(i8::MAX as i32) as i8,
            bound,
        });
        best
    }

    fn quiesce(&mut self, pos: &mut Position, mut alpha: i32, beta: i32, ply: usize) -> i32 {
        self.tick();
        if self.aborted {
            return 0;
        }
        let stand = evaluate(pos);
        if ply >= MAX_PLY || stand >= beta {
            return stand;
        }
        alpha = alpha.max(stand);

        let mut moves = Vec::new();
        pos.pseudo_moves(&mut moves);
        moves.retain(|&m| pos.is_capture(m) || matches!(m.flag, MoveFlag::Promotion(_)));
        self.order(pos, &mut moves, None, ply);

        let us = pos.side_to_move();
        let check_legal = pos.rules().spec.royal_check;
        let mut best = stand;
        for m in moves {
            pos.make_move(m);
            if check_legal && pos.left_royal_unsafe(us) {
                pos.unmake_move();
                continue;
            }
            let score = -self.quiesce(pos, -beta, -alpha, ply + 1);
            pos.unmake_move();
            if self.aborted {
                return 0;
            }
            best = best.max(score);
            alpha = alpha.max(score);
            if alpha >= beta {
                break;
            }
        }
        best
    }

    fn move_score(&self, pos: &Position, m: Move, tt_move: Option<Move>, ply: usize) -> i32 {
        if Some(m) == tt_move {
            return 10_000_000;
        }
        let r = pos.rules();
        let value = |sq: Sq| pos.piece_at(sq).map_or(0, |p| r.piece(p.kind).def.value);
        let mut s = 0;
        if pos.is_capture(m) {
            let victim = match m.flag {
                MoveFlag::EnPassant => pos.ep().map_or(0, |e| value(e.victim)),
                _ => value(m.to),
            };
            s += 1_000_000 + victim * 16 - value(m.from) / 16;
        }
        if let MoveFlag::Promotion(k) = m.flag {
            s += 900_000 + r.piece(k).def.value;
        }
        if s == 0 && ply < MAX_PLY {
            if self.killers[ply][0] == Some(m) {
                s = 800_000;
            } else if self.killers[ply][1] == Some(m) {
                s = 700_000;
            }
        }
        s
    }

    fn order(&self, pos: &Position, moves: &mut [Move], tt_move: Option<Move>, ply: usize) {
        moves.sort_by_cached_key(|&m| -self.move_score(pos, m, tt_move, ply));
    }

    fn order_root(&self, pos: &Position, moves: &mut [(Move, i32)]) {
        moves.sort_by_cached_key(|&(m, _)| -self.move_score(pos, m, None, 0));
    }
}
