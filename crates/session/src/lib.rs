//! Frontend-agnostic game controller.
//!
//! Any frontend (2D, 3D, mobile via FFI, network server) drives a game the same way:
//!
//! 1. Render from [`Game::view`] (a plain snapshot of the board).
//! 2. Ask for [`Game::legal_moves_from`] / [`Game::moves_between`] to handle input.
//! 3. Submit human moves with [`Game::play`].
//! 4. Call [`Game::update`] regularly (every frame or tick); it runs CPU players through a
//!    pluggable [`cpu::CpuBackend`] (thread, Web Worker, ...) and returns [`GameEvent`]s describing what happened.

pub mod cpu;
pub mod net;

use std::sync::Arc;
use std::time::Duration;

use cpu::{CpuBackend, CpuPoll, CpuTask, SearchRequest};
use engine::search::SearchLimits;
use engine::{Color, GameOutcome, Move, MoveFlag, PieceKind, Position, Ruleset, Sq};

pub use engine;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum PlayerKind {
    Human,
    /// Difficulty 1 (random-ish) ..= [`MAX_LEVEL`] (strongest).
    Cpu { level: u8 },
    /// A player on another device; their moves arrive through [`Game::play_remote`].
    Remote,
}

pub const MAX_LEVEL: u8 = 6;

/// Search settings for each difficulty level.
pub fn cpu_limits(level: u8, seed: u64) -> SearchLimits {
    let (max_depth, time_ms, root_noise) = match level {
        0 | 1 => (1, None, 200),
        2 => (2, None, 80),
        3 => (3, Some(1000), 30),
        4 => (4, Some(1500), 10),
        5 => (6, Some(2500), 0),
        _ => (64, Some(4000), 0),
    };
    SearchLimits { max_depth, time_limit: time_ms.map(Duration::from_millis), root_noise, seed }
}

#[derive(Clone, Debug, Default)]
pub struct CpuInfo {
    /// The move came from the opening book (no search; the other fields are zero).
    pub from_book: bool,
    pub depth: u8,
    pub score: i32,
    pub nodes: u64,
    pub elapsed: Duration,
}

#[derive(Clone, Debug)]
pub struct MoveRecord {
    pub mv: Move,
    pub color: Color,
    /// Human-readable notation, e.g. `Ng1-f3`.
    pub notation: String,
    /// UCI-style coordinates, e.g. `g1f3` (good for networking / logs).
    pub uci: String,
    /// Present when the move was chosen by a CPU player.
    pub cpu: Option<CpuInfo>,
}

#[derive(Clone, Debug)]
pub enum GameEvent {
    MovePlayed(MoveRecord),
    CpuThinking(Color),
    /// The CPU backend failed; CPU play is paused until resumed.
    CpuError(String),
    GameOver(GameOutcome),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MoveError {
    GameOver,
    NotYourTurn,
    Illegal,
}

/// Everything a renderer needs to draw the board. Square index = `rank * width + file`,
/// rank 0 being White's back rank.
#[derive(Clone, Debug)]
pub struct BoardView {
    pub width: u8,
    pub height: u8,
    pub squares: Vec<Option<PieceView>>,
    pub side_to_move: Color,
    pub last_move: Option<Move>,
    /// Royal pieces currently in check.
    pub checked: Vec<Sq>,
    pub outcome: Option<GameOutcome>,
}

#[derive(Clone, Debug)]
pub struct PieceView {
    pub kind: PieceKind,
    pub color: Color,
    pub symbol: char,
    pub name: String,
    pub royal: bool,
    /// Name of the army this piece belongs to (frontends use it to pick an art set).
    pub army: String,
    /// Draw this piece upside down: a Demonic king that has been turned over (double
    /// move used, or about to be).
    pub upside_down: bool,
}

struct CpuJob {
    task: Box<dyn CpuTask>,
    /// Position ply when the job started; stale results are discarded.
    ply: usize,
}

pub struct Game {
    pos: Position,
    players: [PlayerKind; 2],
    log: Vec<MoveRecord>,
    legal: Vec<Move>,
    outcome: Option<GameOutcome>,
    cpu: Option<CpuJob>,
    paused: bool,
    seed: u64,
    start_fen: String,
    backend: Box<dyn CpuBackend>,
    next_job_id: u64,
    use_book: bool,
    /// The human has turned the king over: the next move starts a double move.
    double_armed: bool,
}

impl Game {
    pub fn new(rules: &Arc<Ruleset>, players: [PlayerKind; 2]) -> Self {
        Self::from_position(rules.start_position(), players)
    }

    pub fn from_fen(rules: &Arc<Ruleset>, fen: &str, players: [PlayerKind; 2]) -> Result<Self, String> {
        Ok(Self::from_position(Position::from_fen(Arc::clone(rules), fen)?, players))
    }

    pub fn from_position(pos: Position, players: [PlayerKind; 2]) -> Self {
        let seed = web_time::SystemTime::now()
            .duration_since(web_time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos() as u64);
        let pos_fen = pos.to_fen();
        let mut g = Game {
            pos,
            players,
            log: Vec::new(),
            legal: Vec::new(),
            outcome: None,
            cpu: None,
            paused: false,
            seed,
            start_fen: pos_fen,
            backend: cpu::default_backend(),
            next_job_id: 0,
            use_book: true,
            double_armed: false,
        };
        g.refresh();
        g
    }

    // ---------------------------------------------------------------- queries

    pub fn position(&self) -> &Position {
        &self.pos
    }
    pub fn rules(&self) -> &Arc<Ruleset> {
        self.pos.rules()
    }
    pub fn fen(&self) -> String {
        self.pos.to_fen()
    }
    pub fn players(&self) -> [PlayerKind; 2] {
        self.players
    }
    pub fn outcome(&self) -> Option<GameOutcome> {
        self.outcome
    }
    pub fn log(&self) -> &[MoveRecord] {
        &self.log
    }
    pub fn side_to_move(&self) -> Color {
        self.pos.side_to_move()
    }
    pub fn is_human_turn(&self) -> bool {
        self.outcome.is_none() && self.players[self.side_to_move().index()] == PlayerKind::Human
    }
    pub fn cpu_thinking(&self) -> bool {
        self.cpu.is_some()
    }
    pub fn paused(&self) -> bool {
        self.paused
    }
    pub fn legal_moves(&self) -> &[Move] {
        &self.legal
    }

    /// Legal moves from `from`: double-move starts only while the king is turned over
    /// (see [`Game::turn_king`]), ordinary moves otherwise.
    pub fn legal_moves_from(&self, from: Sq) -> Vec<Move> {
        self.legal.iter().copied().filter(|m| m.from == from && m.double == self.double_armed).collect()
    }

    /// Where the piece on `sq` could go on its own side's turn (any piece, either
    /// colour), for showing an opponent's range. Not playable moves.
    pub fn reach(&self, sq: Sq) -> Vec<Move> {
        self.pos.reach(sq)
    }

    /// Can the human to move turn their king over to start a double move (Demonic)?
    pub fn can_turn_king(&self) -> bool {
        self.is_human_turn() && self.legal.iter().any(|m| m.double)
    }

    /// Is the king turned over, waiting for the first move of a double move?
    pub fn king_armed(&self) -> bool {
        self.double_armed
    }

    /// Turn the king over (`true`) so the next move starts a double move, or back
    /// (`false`) to change your mind before moving.
    pub fn turn_king(&mut self, over: bool) {
        self.double_armed = over && self.can_turn_king();
    }

    /// Is this the second move of a double move?
    pub fn in_double_move(&self) -> bool {
        self.pos.last_move().is_some_and(|m| m.double)
    }

    /// Resolves a "pick up on `from`, drop on `to`" gesture to candidate moves.
    /// Several results means a choice is needed (promotion). Castling can be entered
    /// by dropping the king on the castling rook, or on its destination square.
    pub fn moves_between(&self, from: Sq, to: Sq) -> Vec<Move> {
        let from_moves = self.legal_moves_from(from);
        let castle_onto_rook: Vec<Move> = from_moves
            .iter()
            .copied()
            .filter(|m| matches!(m.flag, MoveFlag::Castle { rook_from } if rook_from == to))
            .collect();
        if !castle_onto_rook.is_empty() {
            return castle_onto_rook;
        }
        let direct: Vec<Move> = from_moves
            .iter()
            .copied()
            .filter(|m| m.to == to && !matches!(m.flag, MoveFlag::Castle { .. }))
            .collect();
        if !direct.is_empty() {
            return direct;
        }
        from_moves.into_iter().filter(|m| m.to == to).collect()
    }

    pub fn move_name(&self, m: Move) -> String {
        self.pos.move_name(m)
    }

    pub fn view(&self) -> BoardView {
        let r = self.pos.rules();
        let squares = (0..r.num_squares() as Sq)
            .map(|sq| {
                self.pos.piece_at(sq).map(|p| {
                    let def = &r.piece(p.kind).def;
                    PieceView {
                        kind: p.kind,
                        color: p.color,
                        symbol: def.symbol,
                        name: def.name.clone(),
                        royal: def.royal,
                        army: r.army(p.color).name.clone(),
                        upside_down: def.royal
                            && (self.pos.king_turned(p.color)
                                || (self.double_armed && p.color == self.pos.side_to_move())),
                    }
                })
            })
            .collect();
        let us = self.pos.side_to_move();
        let checked = if self.pos.in_check(us) { self.pos.royal_squares(us) } else { Vec::new() };
        BoardView {
            width: r.width(),
            height: r.height(),
            squares,
            side_to_move: us,
            last_move: self.pos.last_move(),
            checked,
            outcome: self.outcome,
        }
    }

    // ---------------------------------------------------------------- commands

    /// Submit a move for a human player.
    pub fn play(&mut self, m: Move) -> Result<Vec<GameEvent>, MoveError> {
        if self.outcome.is_some() {
            return Err(MoveError::GameOver);
        }
        if !self.is_human_turn() {
            return Err(MoveError::NotYourTurn);
        }
        if !self.legal.contains(&m) {
            return Err(MoveError::Illegal);
        }
        Ok(self.apply(m, None))
    }

    /// Submit a move made by a [`PlayerKind::Remote`] player (e.g. received from a server).
    pub fn play_remote(&mut self, m: Move) -> Result<Vec<GameEvent>, MoveError> {
        if self.outcome.is_some() {
            return Err(MoveError::GameOver);
        }
        if self.players[self.side_to_move().index()] != PlayerKind::Remote {
            return Err(MoveError::NotYourTurn);
        }
        if !self.legal.contains(&m) {
            return Err(MoveError::Illegal);
        }
        Ok(self.apply(m, None))
    }

    /// The legal move with this UCI string (as in [`MoveRecord::uci`]), if any.
    pub fn find_uci(&self, uci: &str) -> Option<Move> {
        self.legal.iter().copied().find(|&m| self.pos.move_uci(m) == uci)
    }

    /// Replays a list of UCI moves from the current position (any player kind).
    /// Stops at the first move that isn't legal and reports it.
    pub fn replay_uci(&mut self, moves: &[String]) -> Result<(), String> {
        self.cancel_cpu();
        for uci in moves {
            let m = self.find_uci(uci).ok_or_else(|| format!("illegal move in history: {uci}"))?;
            self.apply(m, None);
        }
        Ok(())
    }

    pub fn set_player(&mut self, color: Color, kind: PlayerKind) {
        self.players[color.index()] = kind;
        self.cancel_cpu();
    }

    /// Replaces where CPU searches run (e.g. a Web Worker backend in the browser).
    pub fn set_cpu_backend(&mut self, backend: Box<dyn CpuBackend>) {
        self.cancel_cpu();
        self.backend = backend;
    }

    /// Pauses CPU players (useful for CPU-vs-CPU or setting up positions).
    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
        if paused {
            self.cancel_cpu();
        }
    }

    /// `color` gives up: the game ends as a win for the other side. Undo takes it back.
    pub fn resign(&mut self, color: Color) {
        if self.outcome.is_some() {
            return;
        }
        self.cancel_cpu();
        self.double_armed = false;
        self.outcome = Some(GameOutcome::Win { winner: color.opposite(), reason: engine::WinReason::Resignation });
    }

    /// Takes back moves until it is a human's turn again (or one move if nobody is human).
    pub fn undo(&mut self) {
        self.cancel_cpu();
        if self.log.is_empty() {
            return;
        }
        self.pop();
        let any_human = self.players.contains(&PlayerKind::Human);
        // Keep going back past CPU turns and half-finished double moves.
        while !self.log.is_empty()
            && ((any_human && self.players[self.side_to_move().index()] != PlayerKind::Human)
                || self.in_double_move())
        {
            self.pop();
        }
        self.refresh();
    }

    /// Drive the game. Call regularly; never blocks.
    pub fn update(&mut self) -> Vec<GameEvent> {
        let mut events = Vec::new();
        if let Some(job) = &mut self.cpu {
            match job.task.poll() {
                CpuPoll::Pending => {}
                CpuPoll::Done(res) => {
                    let job = self.cpu.take().unwrap();
                    if job.ply == self.pos.ply()
                        && let Some(m) = res.best_move
                        && self.legal.contains(&m)
                    {
                        let info = CpuInfo { from_book: false, depth: res.depth, score: res.score, nodes: res.nodes, elapsed: res.elapsed };
                        events.extend(self.apply(m, Some(info)));
                    }
                }
                CpuPoll::Failed(err) => {
                    self.cpu = None;
                    self.paused = true; // don't retry in a tight loop
                    events.push(GameEvent::CpuError(err));
                }
            }
        }
        if self.cpu.is_none()
            && self.outcome.is_none()
            && !self.paused
            && let PlayerKind::Cpu { level } = self.players[self.side_to_move().index()]
        {
            if let Some(m) = self.book_move() {
                let info = CpuInfo { from_book: true, ..CpuInfo::default() };
                events.extend(self.apply(m, Some(info)));
            } else {
                self.start_cpu(level);
                events.push(GameEvent::CpuThinking(self.side_to_move()));
            }
        }
        events
    }

    /// Whether CPU players use an opening book when one exists for this matchup.
    pub fn use_book(&self) -> bool {
        self.use_book
    }

    pub fn set_use_book(&mut self, on: bool) {
        self.use_book = on;
    }

    fn book_move(&mut self) -> Option<Move> {
        if !self.use_book {
            return None;
        }
        let book = engine::book::book_for(self.pos.rules())?;
        self.seed = self.seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
        book.pick(&mut self.pos, &mut engine::rng::Rng::new(self.seed))
    }

    // ---------------------------------------------------------------- internals

    fn apply(&mut self, m: Move, cpu: Option<CpuInfo>) -> Vec<GameEvent> {
        let record = MoveRecord {
            mv: m,
            color: self.pos.side_to_move(),
            notation: self.pos.move_name(m),
            uci: self.pos.move_uci(m),
            cpu,
        };
        self.pos.make_move(m);
        self.log.push(record.clone());
        self.refresh();
        let mut events = vec![GameEvent::MovePlayed(record)];
        if let Some(o) = self.outcome {
            events.push(GameEvent::GameOver(o));
        }
        events
    }

    fn pop(&mut self) {
        self.pos.unmake_move();
        self.log.pop();
    }

    fn refresh(&mut self) {
        self.double_armed = false;
        self.legal = self.pos.legal_moves();
        self.outcome = self.pos.outcome();
    }

    fn start_cpu(&mut self, level: u8) {
        self.seed = self.seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
        self.next_job_id += 1;
        let request = SearchRequest {
            id: self.next_job_id,
            spec: self.pos.rules().spec.clone(),
            start_fen: self.start_fen.clone(),
            moves: self.log.iter().map(|r| r.uci.clone()).collect(),
            limits: cpu_limits(level, self.seed),
        };
        let task = self.backend.start(&self.pos, request);
        self.cpu = Some(CpuJob { task, ply: self.pos.ply() });
    }

    fn cancel_cpu(&mut self) {
        if let Some(mut job) = self.cpu.take() {
            job.task.cancel();
        }
    }
}

impl Drop for Game {
    fn drop(&mut self) {
        self.cancel_cpu();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;

    use super::*;
    use engine::search;
    use engine::variants;

    #[test]
    fn cpu_vs_cpu_plays_moves() {
        let rules = variants::standard();
        let mut g = Game::new(&rules, [PlayerKind::Cpu { level: 2 }, PlayerKind::Cpu { level: 2 }]);
        let start = std::time::Instant::now();
        while g.log().len() < 6 && start.elapsed() < Duration::from_secs(30) {
            g.update();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(g.log().len() >= 6);
    }

    #[test]
    fn resigning_ends_the_game_and_stops_the_cpu() {
        let rules = variants::standard();
        let mut g = Game::new(&rules, [PlayerKind::Human, PlayerKind::Cpu { level: 2 }]);
        g.resign(Color::White);
        assert_eq!(g.outcome(), Some(GameOutcome::Win { winner: Color::Black, reason: engine::WinReason::Resignation }));
        assert!(!g.is_human_turn());
        g.update();
        assert!(!g.cpu_thinking() && g.log().is_empty());
    }

    #[test]
    fn finds_mate_in_one() {
        let rules = variants::standard();
        // Back-rank mate: Ra8#.
        let pos = Position::from_fen(Arc::clone(&rules), "6k1/5ppp/8/8/8/8/8/R5K1 w - - 0 1").unwrap();
        let stop = AtomicBool::new(false);
        let res = search::search(&pos, &cpu_limits(4, 1), &stop);
        assert_eq!(pos.move_uci(res.best_move.unwrap()), "a1a8");
        assert!(search::is_mate_score(res.score));
    }

    #[test]
    fn human_move_and_undo() {
        let rules = variants::standard();
        let mut g = Game::new(&rules, [PlayerKind::Human, PlayerKind::Human]);
        let r = g.rules().clone();
        let mv = g.moves_between(r.parse_square("e2").unwrap(), r.parse_square("e4").unwrap());
        assert_eq!(mv.len(), 1);
        g.play(mv[0]).unwrap();
        assert_eq!(g.side_to_move(), Color::Black);
        g.undo();
        assert_eq!(g.fen(), variants::STANDARD_FEN);
    }
}

#[cfg(test)]
mod backend_tests {
    use super::*;
    use crate::cpu::{InlineBackend, SearchReply};
    use engine::variants;

    #[test]
    fn request_roundtrips_through_json_and_runs() {
        let rules = variants::chess960(100);
        let mut g = Game::new(&rules, [PlayerKind::Human, PlayerKind::Human]);
        let first = g.legal_moves()[0];
        g.play(first).unwrap();
        let req = SearchRequest {
            id: 7,
            spec: rules.spec.clone(),
            start_fen: rules.spec.start_fen.clone(),
            moves: g.log().iter().map(|r| r.uci.clone()).collect(),
            limits: cpu_limits(2, 1),
        };
        let req = SearchRequest::from_json(&req.to_json()).unwrap();
        assert_eq!(req.position().unwrap().to_fen(), g.fen());
        let reply = SearchReply::from_json(&req.run().to_json()).unwrap();
        assert_eq!(reply.id, 7);
        let best = reply.result.unwrap().best_move.unwrap();
        assert!(g.legal_moves().contains(&best));
    }

    #[test]
    fn inline_backend_plays() {
        let rules = variants::standard();
        let mut g = Game::new(&rules, [PlayerKind::Cpu { level: 1 }, PlayerKind::Human]);
        g.set_cpu_backend(Box::new(InlineBackend));
        g.update(); // starts (and, inline, finishes) the search
        g.update(); // collects the result
        assert_eq!(g.log().len(), 1);
    }
}

#[cfg(test)]
mod book_tests {
    use super::*;
    use engine::variants;

    #[test]
    fn cpu_opens_from_the_book_instantly() {
        let rules = variants::standard();
        let mut g = Game::new(&rules, [PlayerKind::Cpu { level: 6 }, PlayerKind::Cpu { level: 6 }]);
        for _ in 0..4 {
            g.update(); // book moves are played immediately, no search started
        }
        assert_eq!(g.log().len(), 4);
        assert!(g.log().iter().all(|r| r.cpu.as_ref().is_some_and(|c| c.from_book)));
        assert!(!g.cpu_thinking());
    }

    #[test]
    fn book_can_be_disabled_and_skips_chess960() {
        let rules = variants::standard();
        let mut g = Game::new(&rules, [PlayerKind::Cpu { level: 1 }, PlayerKind::Human]);
        g.set_use_book(false);
        g.update();
        assert!(g.log().is_empty() && g.cpu_thinking(), "searched instead of booking");

        let rules = variants::chess960(7);
        let mut g = Game::new(&rules, [PlayerKind::Cpu { level: 1 }, PlayerKind::Human]);
        g.update();
        assert!(g.log().is_empty() && g.cpu_thinking(), "no book for this start position");
    }
}

#[cfg(test)]
mod army_tests {
    use super::*;
    use crate::cpu::InlineBackend;
    use engine::variants::{self, Setup};

    /// CPU vs CPU through the real session loop, for armies with special mechanics.
    #[test]
    fn cpu_games_with_special_armies_run_cleanly() {
        for (white, black) in [("Geologic", "Classic"), ("Classic", "Geologic"), ("Angelic", "Robotic"), ("Robotic", "Geologic"), ("Necrotic", "Classic"), ("Geologic", "Necrotic"), ("Demonic", "Classic"), ("Necrotic", "Demonic")] {
            let rules = variants::matchup_by_name(white, black, Setup::Standard).unwrap();
            let mut g = Game::new(&rules, [PlayerKind::Cpu { level: 2 }, PlayerKind::Cpu { level: 2 }]);
            g.set_cpu_backend(Box::new(InlineBackend));
            for _ in 0..120 {
                if g.outcome().is_some() {
                    break;
                }
                g.update();
            }
            assert!(g.log().len() >= 40 || g.outcome().is_some(), "{white} vs {black} stalled after {} moves", g.log().len());
        }
    }

    #[test]
    fn human_double_move_turn_king_and_undo() {
        let rules = variants::matchup_by_name("Demonic", "Classic", Setup::Standard).unwrap();
        let mut g = Game::new(&rules, [PlayerKind::Human, PlayerKind::Cpu { level: 1 }]);
        g.set_cpu_backend(Box::new(InlineBackend));
        g.set_use_book(false);
        let sq = |s: &str| rules.parse_square(s).unwrap();
        assert!(g.can_turn_king());
        // Without turning the king, a drop gives exactly the ordinary move.
        assert_eq!(g.moves_between(sq("e2"), sq("e4")).len(), 1);
        assert!(!g.moves_between(sq("e2"), sq("e4"))[0].double);
        g.turn_king(true);
        assert!(g.king_armed());
        assert!(g.view().squares[sq("e1") as usize].as_ref().unwrap().upside_down);
        let m = g.moves_between(sq("e2"), sq("e4"));
        assert_eq!(m.len(), 1);
        assert!(m[0].double);
        g.play(m[0]).unwrap();
        assert!(g.is_human_turn() && g.in_double_move() && !g.can_turn_king());
        assert!(g.view().squares[sq("e1") as usize].as_ref().unwrap().upside_down, "stays turned");
        let m2 = g.moves_between(sq("d2"), sq("d4"));
        g.play(m2[0]).unwrap();
        for _ in 0..50 {
            if g.is_human_turn() {
                break;
            }
            g.update();
        }
        assert_eq!(g.log().len(), 3, "CPU replied once");
        // Undo takes back the CPU reply and both halves of the double move.
        g.undo();
        assert!(g.log().is_empty(), "{:?}", g.log().iter().map(|r| &r.notation).collect::<Vec<_>>());
        assert!(g.can_turn_king());
        assert!(!g.view().squares[sq("e1") as usize].as_ref().unwrap().upside_down);
    }
}
