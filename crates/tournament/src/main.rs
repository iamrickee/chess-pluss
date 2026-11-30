//! CPU-vs-CPU round robin between armies, for balancing.
//!
//! ```text
//! cargo run -p tournament --release -- [--games N] [--ms MS] [--depth D] [--threads T]
//!                                      [--armies Classic,Necrotic,...] [--max-plies P]
//!                                      [--stats FILE]
//! ```
//!
//! Every pair of different armies plays `--games` games (colours alternate), each
//! move searched for `--ms` milliseconds. A little root noise in the first moves keeps
//! the games from repeating. Prints a score table (row army's points vs column army,
//! win = 1, draw = 0.5) and an overall ranking.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

mod stats;

use engine::search::{self, SearchLimits};
use engine::variants::{self, Setup};
use engine::{Color, DrawReason, GameOutcome};

struct Config {
    games: usize,
    ms: u64,
    depth: u8,
    threads: usize,
    armies: Vec<String>,
    max_plies: usize,
    /// Write per-matchup game statistics (and a few move lists) to this file.
    stats: Option<String>,
}

fn parse_args() -> Config {
    let mut c = Config {
        games: 20,
        ms: 50,
        depth: 6,
        threads: std::thread::available_parallelism().map_or(4, |n| n.get().saturating_sub(1).max(1)),
        armies: variants::ARMY_NAMES.iter().map(|s| s.to_string()).collect(),
        max_plies: 300,
        stats: None,
    };
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < args.len() {
        let val = args.get(i + 1).cloned().unwrap_or_default();
        match args[i].as_str() {
            "--games" => c.games = val.parse().expect("--games N"),
            "--ms" => c.ms = val.parse().expect("--ms MS"),
            "--depth" => c.depth = val.parse().expect("--depth D"),
            "--threads" => c.threads = val.parse().expect("--threads T"),
            "--max-plies" => c.max_plies = val.parse().expect("--max-plies P"),
            "--stats" => c.stats = Some(val.clone()),
            "--armies" => c.armies = val.split(',').map(|s| s.trim().to_string()).collect(),
            "-h" | "--help" => {
                println!("see crates/tournament/src/main.rs for options");
                std::process::exit(0);
            }
            other => panic!("unknown option {other}"),
        }
        i += 2;
    }
    for a in &c.armies {
        assert!(variants::army(a).is_some(), "unknown army {a}");
    }
    c
}

#[derive(Clone, Copy, Debug)]
enum End {
    Mate,
    Stalemate,
    Fifty,
    Repetition,
    Bare,
    PlyCap,
}

struct GameResult {
    white: String,
    black: String,
    /// Points for White: 1, 0.5 or 0.
    white_points: f32,
    end: End,
    plies: usize,
    doubles_used: usize,
    log: Option<stats::GameLog>,
}

fn play_game(white: &str, black: &str, seed: u64, cfg: &Config) -> GameResult {
    let rules = variants::matchup_by_name(white, black, Setup::Standard).unwrap();
    let mut pos = rules.start_position();
    let stop = AtomicBool::new(false);
    let mut doubles_used = 0;
    let mut events = cfg.stats.is_some().then(Vec::new);
    let mut plies = 0;
    let (white_points, end) = loop {
        if let Some(o) = pos.outcome() {
            break match o {
                GameOutcome::Win { winner, .. } => (if winner == Color::White { 1.0 } else { 0.0 }, End::Mate),
                GameOutcome::Draw(r) => (
                    0.5,
                    match r {
                        DrawReason::Stalemate => End::Stalemate,
                        DrawReason::FiftyMove => End::Fifty,
                        DrawReason::Repetition => End::Repetition,
                        DrawReason::BareRoyals => End::Bare,
                    },
                ),
            };
        }
        if plies >= cfg.max_plies {
            break (0.5, End::PlyCap);
        }
        let limits = SearchLimits {
            max_depth: cfg.depth,
            time_limit: Some(Duration::from_millis(cfg.ms)),
            // Variety: noisy root choices for the first few moves only.
            root_noise: if plies < 8 { 30 } else { 0 },
            seed: seed.wrapping_add(plies as u64 * 0x9E37_79B9),
        };
        let res = search::search(&pos, &limits, &stop);
        let m = res.best_move.expect("legal moves exist");
        doubles_used += m.double as usize;
        if let Some(events) = events.as_mut() {
            events.push(stats::record(&mut pos, m, plies + 1));
        } else {
            pos.make_move(m);
        }
        plies += 1;
    };
    let log = events.map(|events| stats::GameLog { white: white.into(), black: black.into(), white_points, events });
    GameResult { white: white.into(), black: black.into(), white_points, end, plies, doubles_used, log }
}

fn main() {
    let cfg = Arc::new(parse_args());
    let mut jobs = Vec::new();
    for (i, a) in cfg.armies.iter().enumerate() {
        for b in &cfg.armies[i + 1..] {
            for g in 0..cfg.games {
                let (w, bl) = if g % 2 == 0 { (a.clone(), b.clone()) } else { (b.clone(), a.clone()) };
                jobs.push((w, bl, 0xC0DE_0000 + jobs.len() as u64 * 7919));
            }
        }
    }
    let total = jobs.len();
    println!(
        "{} armies, {} pairings x {} games = {} games; {} ms/move (depth <= {}), {} threads",
        cfg.armies.len(),
        total / cfg.games.max(1),
        cfg.games,
        total,
        cfg.ms,
        cfg.depth,
        cfg.threads
    );
    let start = Instant::now();
    let queue = Arc::new(Mutex::new(jobs));
    let done = Arc::new(AtomicUsize::new(0));
    let (tx, rx) = mpsc::channel();
    for _ in 0..cfg.threads {
        let (queue, tx, cfg, done) = (Arc::clone(&queue), tx.clone(), Arc::clone(&cfg), Arc::clone(&done));
        std::thread::spawn(move || {
            loop {
                let Some((w, b, seed)) = queue.lock().unwrap().pop() else { break };
                let r = play_game(&w, &b, seed, &cfg);
                let n = done.fetch_add(1, Ordering::Relaxed) + 1;
                eprint!("\r{n}/{total} games");
                if tx.send(r).is_err() {
                    break;
                }
            }
        });
    }
    drop(tx);
    let results: Vec<GameResult> = rx.into_iter().collect();
    eprintln!("\rdone in {:.0?}            ", start.elapsed());
    report(&cfg, &results);
    if let Some(path) = &cfg.stats {
        let logs: Vec<stats::GameLog> = results.into_iter().filter_map(|r| r.log).collect();
        std::fs::write(path, stats::report(&logs, 6)).expect("write stats file");
        println!("Stats written to {path}");
    }
}

fn report(cfg: &Config, results: &[GameResult]) {
    // points[(a, b)] = points army a scored against army b; games[(a, b)] = games played.
    let mut points: HashMap<(&str, &str), f32> = HashMap::new();
    let mut games: HashMap<(&str, &str), usize> = HashMap::new();
    let mut white_points = 0.0;
    let mut ends: HashMap<String, usize> = HashMap::new();
    let mut plies = 0;
    for r in results {
        let (w, b) = (r.white.as_str(), r.black.as_str());
        *points.entry((w, b)).or_default() += r.white_points;
        *points.entry((b, w)).or_default() += 1.0 - r.white_points;
        *games.entry((w, b)).or_default() += 1;
        *games.entry((b, w)).or_default() += 1;
        white_points += r.white_points;
        *ends.entry(format!("{:?}", r.end)).or_default() += 1;
        plies += r.plies;
    }

    let names: Vec<&str> = cfg.armies.iter().map(|s| s.as_str()).collect();
    println!("\nScore % (row army vs column army)\n");
    print!("{:<10}", "");
    for n in &names {
        print!("{n:>10}");
    }
    println!("{:>10}", "Overall");
    let mut overall: Vec<(&str, f32, f32)> = Vec::new();
    for &a in &names {
        print!("{a:<10}");
        let (mut p, mut g) = (0.0, 0usize);
        for &b in &names {
            if a == b {
                print!("{:>10}", "-");
                continue;
            }
            let pts = points.get(&(a, b)).copied().unwrap_or(0.0);
            let n = games.get(&(a, b)).copied().unwrap_or(0);
            p += pts;
            g += n;
            print!("{:>9.0}%", if n > 0 { 100.0 * pts / n as f32 } else { 0.0 });
        }
        let pct = if g > 0 { 100.0 * p / g as f32 } else { 0.0 };
        println!("{pct:>9.0}%");
        overall.push((a, pct, p));
    }
    overall.sort_by(|x, y| y.1.total_cmp(&x.1));
    println!("\nRanking");
    for (i, (a, pct, p)) in overall.iter().enumerate() {
        println!("  {}. {a:<10} {pct:>4.0}%  ({p} pts)", i + 1);
    }

    // Win / draw / loss detail per army.
    println!("\nWins / draws / losses");
    for &a in &names {
        let (mut w, mut d, mut l) = (0, 0, 0);
        for r in results {
            let pts = if r.white == a {
                r.white_points
            } else if r.black == a {
                1.0 - r.white_points
            } else {
                continue;
            };
            match pts {
                x if x > 0.9 => w += 1,
                x if x < 0.1 => l += 1,
                _ => d += 1,
            }
        }
        println!("  {a:<10} {w:>4} W {d:>4} D {l:>4} L");
    }

    let n = results.len().max(1) as f32;
    let mut ends: Vec<_> = ends.into_iter().collect();
    ends.sort_by_key(|e| std::cmp::Reverse(e.1));
    println!(
        "\nWhite scored {:.0}%, average game {:.0} plies",
        100.0 * white_points / n,
        plies as f32 / n
    );
    println!(
        "Endings: {}",
        ends.iter().map(|(e, c)| format!("{e} {c}")).collect::<Vec<_>>().join(", ")
    );
    let demonic: Vec<&GameResult> =
        results.iter().filter(|r| r.white == "Demonic" || r.black == "Demonic").collect();
    if !demonic.is_empty() {
        let used: usize = demonic.iter().map(|r| r.doubles_used).sum();
        println!("Demonic double moves used: {used} in {} games", demonic.len());
    }
}
