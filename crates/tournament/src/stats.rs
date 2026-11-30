//! `--stats`: what actually happens in the games (who captures what, edge wraps,
//! respawns, material over time), to explain lopsided matchups.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use engine::{Color, Move, Position, Sq};

/// One move, seen from the mover's side.
pub struct Ev {
    pub ply: usize,
    pub side: Color,
    pub mover: char,
    pub victim: Option<char>,
    /// Victim stood on its own second rank (where respawns rise).
    pub victim_on_home2: bool,
    /// A sideways capture whose direct path was blocked: it went round the edge.
    pub wrap_capture: bool,
    pub risen: usize,
    pub crushed: Vec<char>,
    /// Material (sum of piece values, kings excluded) after the move: [white, black].
    pub material: [i32; 2],
    pub san: String,
}

fn snapshot(pos: &Position) -> Vec<Option<(Color, char)>> {
    let r = pos.rules();
    (0..r.num_squares() as Sq).map(|sq| pos.piece_at(sq).map(|p| (p.color, r.piece(p.kind).def.symbol))).collect()
}

fn material(pos: &Position) -> [i32; 2] {
    let mut m = [0, 0];
    for (_, p) in pos.pieces() {
        let d = &pos.rules().piece(p.kind).def;
        if !d.royal {
            m[p.color.index()] += d.value;
        }
    }
    m
}

pub fn record(pos: &mut Position, m: Move, ply: usize) -> Ev {
    let r = std::sync::Arc::clone(pos.rules());
    let side = pos.side_to_move();
    let before = snapshot(pos);
    let san = pos.move_name(m);
    let mover = before[m.from as usize].map(|p| p.1).unwrap_or('?');
    let victim_sq = before[m.to as usize].filter(|p| p.0 != side).map(|_| m.to);
    let victim = victim_sq.and_then(|sq| before[sq as usize]).map(|p| p.1);
    let victim_on_home2 = victim_sq.is_some_and(|sq| r.relative_rank(sq, side.opposite()) == 1);
    let wrap_capture = victim.is_some() && r.rank(m.from) == r.rank(m.to) && {
        let (a, b) = (r.file(m.from).min(r.file(m.to)), r.file(m.from).max(r.file(m.to)));
        (a + 1..b).any(|f| before[r.square(f, r.rank(m.from)) as usize].is_some())
    };
    pos.make_move(m);
    let after = snapshot(pos);
    let mut risen = 0;
    let mut crushed = Vec::new();
    for sq in 0..before.len() {
        if sq == m.from as usize || sq == m.to as usize {
            continue;
        }
        match (before[sq], after[sq]) {
            (None, Some(_)) => risen += 1,
            (Some(b), Some(a)) if b.0 != a.0 => {
                risen += 1;
                crushed.push(b.1);
            }
            _ => {}
        }
    }
    // The capturer itself crushed by a pawn rising under it.
    if let (Some(b), Some(a)) = (before[m.from as usize], after[m.to as usize])
        && a.0 != b.0
        && victim.is_some()
    {
        risen += 1;
        crushed.push(b.1);
    }
    Ev { ply, side, mover, victim, victim_on_home2, wrap_capture, risen, crushed, material: material(pos), san }
}

pub struct GameLog {
    pub white: String,
    pub black: String,
    pub white_points: f32,
    pub events: Vec<Ev>,
}

#[derive(Default)]
struct Side {
    games: usize,
    points: f32,
    captures_by: BTreeMap<char, usize>,
    lost: BTreeMap<char, usize>,
    wrap_captures: usize,
    home2_pawn_kills: usize,
    respawns_caused: usize,
    crushed_lost: BTreeMap<char, usize>,
    win_plies: Vec<usize>,
    loss_plies: Vec<usize>,
    /// Material lead (ours minus theirs) at ply checkpoints.
    lead_at: BTreeMap<usize, (i64, usize)>,
}

pub fn report(logs: &[GameLog], dump_games: usize) -> String {
    let mut out = String::new();
    let mut sides: BTreeMap<(String, String), Side> = BTreeMap::new();
    for g in logs {
        for (color, me, them) in [(Color::White, &g.white, &g.black), (Color::Black, &g.black, &g.white)] {
            let s = sides.entry((me.clone(), them.clone())).or_default();
            s.games += 1;
            let pts = if color == Color::White { g.white_points } else { 1.0 - g.white_points };
            s.points += pts;
            let plies = g.events.len();
            if pts > 0.9 {
                s.win_plies.push(plies);
            } else if pts < 0.1 {
                s.loss_plies.push(plies);
            }
            for e in &g.events {
                if e.side == color {
                    if let Some(v) = e.victim {
                        *s.captures_by.entry(e.mover).or_default() += 1;
                        s.wrap_captures += e.wrap_capture as usize;
                        s.home2_pawn_kills += (v == 'P' && e.victim_on_home2) as usize;
                    }
                    for c in &e.crushed {
                        *s.crushed_lost.entry(*c).or_default() += 1;
                    }
                    s.respawns_caused += e.risen;
                } else if let Some(v) = e.victim {
                    *s.lost.entry(v).or_default() += 1;
                }
                if [10, 20, 30, 40, 60, 80].contains(&e.ply) {
                    let lead = (e.material[color.index()] - e.material[color.opposite().index()]) as i64;
                    let slot = s.lead_at.entry(e.ply).or_default();
                    slot.0 += lead;
                    slot.1 += 1;
                }
            }
        }
    }
    let avg = |v: &Vec<usize>| if v.is_empty() { 0.0 } else { v.iter().sum::<usize>() as f32 / v.len() as f32 };
    let per = |n: usize, g: usize| n as f32 / g.max(1) as f32;
    for ((me, them), s) in &sides {
        let _ = writeln!(out, "\n== {me} vs {them}: {:.0}% over {} games", 100.0 * s.points / s.games as f32, s.games);
        let _ = writeln!(out, "  game length: wins {:.0} plies, losses {:.0} plies", avg(&s.win_plies), avg(&s.loss_plies));
        let caps: Vec<String> = s.captures_by.iter().map(|(k, n)| format!("{k} {:.1}", per(*n, s.games))).collect();
        let _ = writeln!(out, "  captures per game, by our piece: {}", caps.join(", "));
        let lost: Vec<String> = s.lost.iter().map(|(k, n)| format!("{k} {:.1}", per(*n, s.games))).collect();
        let _ = writeln!(out, "  our pieces captured per game:    {}", lost.join(", "));
        let _ = writeln!(
            out,
            "  wrap captures/game {:.2}; pawns killed on their 2nd rank/game {:.2}; respawns we caused/game {:.2}",
            per(s.wrap_captures, s.games),
            per(s.home2_pawn_kills, s.games),
            per(s.respawns_caused, s.games)
        );
        if !s.crushed_lost.is_empty() {
            let c: Vec<String> = s.crushed_lost.iter().map(|(k, n)| format!("{k} {:.2}", per(*n, s.games))).collect();
            let _ = writeln!(out, "  our pieces crushed by risen pawns/game: {}", c.join(", "));
        }
        let leads: Vec<String> =
            s.lead_at.iter().map(|(p, (sum, n))| format!("ply {p}: {:+.0}", *sum as f32 / *n as f32)).collect();
        let _ = writeln!(out, "  avg material lead (centipawns): {}", leads.join(", "));
    }
    // A few full games per matchup.
    let mut dumped: BTreeMap<(String, String), usize> = BTreeMap::new();
    for g in logs {
        let key = if g.white < g.black { (g.white.clone(), g.black.clone()) } else { (g.black.clone(), g.white.clone()) };
        let n = dumped.entry(key).or_default();
        if *n >= dump_games {
            continue;
        }
        *n += 1;
        let _ = writeln!(out, "\n--- {} (White) vs {} (Black): White scored {}", g.white, g.black, g.white_points);
        let mut line = String::new();
        for (i, e) in g.events.iter().enumerate() {
            if i % 2 == 0 {
                let _ = write!(line, "{}. ", i / 2 + 1);
            }
            let _ = write!(line, "{} ", e.san);
            if e.risen > 0 {
                line.push_str(if e.crushed.is_empty() { "{rise} " } else { "{rise+crush} " });
            }
        }
        let _ = writeln!(out, "{line}");
    }
    out
}
