//! Chess Pluss frontend (egui). Everything it knows about the game comes from the
//! `session` crate's `Game` API, so other frontends (3D, mobile, web) work the same way.
//!
//! Screens: a start menu (army, opponent, settings) and the game screen, which lays out
//! side-by-side on wide screens and stacked on phones. Online rooms talk to the
//! `server` crate over a WebSocket (browser build only).

mod armies;
mod board;
mod net;
mod tutorial;
mod web;
#[cfg(target_arch = "wasm32")]
mod web_worker;

use std::sync::Arc;
use std::time::Duration;

use board::{BoardOptions, BoardUi, SpriteCache};
use eframe::egui::{self, Color32, CornerRadius, FontFamily, FontId, Id, Margin, RichText, Sense, Stroke, Vec2};
use engine::variants::{ARMY_NAMES, Setup};
use engine::{Color, Move, MoveFlag, Ruleset};
use net::{NetClient, NetEvent};
use session::net::{
    ClientMsg, ColorPref, MAX_CHAT_CHARS, NetResult, NetSetup, PROTOCOL_VERSION, RoomView, ServerMsg, TIME_CONTROLS, TimeControl,
};
use session::{Game, GameEvent, PieceView, PlayerKind, MAX_LEVEL};
use web_time::Instant;

const BG: Color32 = Color32::from_rgb(24, 24, 28);
const CARD: Color32 = Color32::from_rgb(36, 36, 42);
const ACCENT: Color32 = Color32::from_rgb(214, 170, 90);
const MUTED: Color32 = Color32::from_gray(160);
const DANGER: Color32 = Color32::from_rgb(230, 110, 100);
const GOOD: Color32 = Color32::from_rgb(120, 200, 130);

/// How long a resign button stays armed waiting for the confirming second tap.
const CONFIRM_WINDOW: Duration = Duration::from_secs(3);
const PING_EVERY: Duration = Duration::from_secs(25);
const RETRY_AFTER: Duration = Duration::from_secs(2);
/// localStorage key for the "show opponent ranges" setting.
const RANGES_KEY: &str = "chess-pluss-show-ranges";

#[cfg(not(target_arch = "wasm32"))]
fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_title("Chess Pluss").with_inner_size([1000.0, 720.0]),
        ..Default::default()
    };
    eframe::run_native("chess-pluss", options, Box::new(|cc| Ok(Box::new(App::new(&cc.egui_ctx)))))
}

/// Web entry point: attaches to the `<canvas id="board_canvas">` in index.html.
#[cfg(target_arch = "wasm32")]
fn main() {
    use wasm_bindgen::JsCast;

    let web_options = eframe::WebOptions { renderer: eframe::Renderer::Glow, ..Default::default() };
    wasm_bindgen_futures::spawn_local(async {
        let document = web_sys::window().and_then(|w| w.document()).expect("document");
        let canvas = document
            .get_element_by_id("board_canvas")
            .and_then(|e| e.dyn_into::<web_sys::HtmlCanvasElement>().ok())
            .expect("index.html must contain <canvas id=\"board_canvas\">");
        eframe::WebRunner::new()
            .start(canvas, web_options, Box::new(|cc| Ok(Box::new(App::new(&cc.egui_ctx)))))
            .await
            .expect("failed to start eframe");
        // The app is up: remove the "Loading…" message.
        if let Some(el) = document.get_element_by_id("loading") {
            el.remove();
        }
    });
}

// ---------------------------------------------------------------------------
// State
// ---------------------------------------------------------------------------

#[derive(Copy, Clone, PartialEq, Eq)]
enum Screen {
    Menu,
    Play,
    Tutorial,
}

#[derive(Copy, Clone, PartialEq, Eq)]
enum Opponent {
    Cpu,
    Online,
    SameDevice,
}

struct MenuState {
    /// Index into `ARMY_NAMES`.
    army: usize,
    /// `None` = random.
    opp_army: Option<usize>,
    color: ColorPref,
    opponent: Opponent,
    level: u8,
    chess960: bool,
    join_code: String,
    /// Clock for rooms we create (`None` = untimed).
    time_control: Option<TimeControl>,
}

/// What the last local game was, for "Play again".
#[derive(Clone)]
struct LocalConfig {
    armies: [&'static str; 2],
    players: [PlayerKind; 2],
    chess960: bool,
}

#[derive(Clone, PartialEq)]
enum NetStatus {
    Connecting,
    Live,
    Reconnecting,
}

struct Online {
    net: Option<NetClient>,
    /// Sent on every (re)connect: `Create` at first, then `Join` with our seat token.
    hello: ClientMsg,
    my_army: String,
    code: Option<String>,
    you: Option<Color>,
    view: Option<RoomView>,
    status: NetStatus,
    /// Our local game may have drifted from the server: rebuild on the next snapshot.
    resync: bool,
    last_ping: Instant,
    retry_at: Option<Instant>,
    /// When `view.clock` arrived (the running clock counts down from there).
    clock_at: Instant,
    chat_input: String,
    /// Opponent messages not seen yet (the chat panel was closed).
    chat_unread: usize,
    /// Hide the opponent's chat (on this device only).
    chat_muted: bool,
}

impl Online {
    /// Time left on `color`'s clock, counting down locally since the last update.
    fn clock_left(&self, color: Color) -> Option<Duration> {
        let v = self.view.as_ref()?;
        let c = v.clock.as_ref()?;
        let left = Duration::from_millis(c.remaining_ms[color.index()]);
        Some(if c.running == Some(color) && v.result.is_none() { left.saturating_sub(self.clock_at.elapsed()) } else { left })
    }

    fn clock_running(&self) -> bool {
        self.view.as_ref().is_some_and(|v| v.result.is_none() && v.clock.as_ref().is_some_and(|c| c.running.is_some()))
    }
}

enum Mode {
    Local(LocalConfig),
    Online(Box<Online>),
}

struct App {
    screen: Screen,
    menu: MenuState,
    mode: Mode,
    game: Game,
    board: BoardUi,
    promotion: Vec<Move>,
    /// Extra flip on top of "your side at the bottom".
    flip: bool,
    sprites: SpriteCache,
    use_sprites: bool,
    use_book: bool,
    /// Short-lived message on the game screen.
    notice: Option<(String, Instant)>,
    /// Shown on the menu (e.g. a room that couldn't be joined).
    error: Option<String>,
    dev_info: String,
    fen_input: String,
    resign_armed: Option<Instant>,
    /// Room code from an invite link (`?room=CODE`).
    invite: Option<String>,
    tutorial: Option<tutorial::Tutorial>,
    /// Tap or hover a piece you can't move to see its range.
    show_ranges: bool,
    /// The browser's Back button during a game asks before leaving.
    back: web::BackGuard,
    leave_prompt: bool,
    #[cfg(target_arch = "wasm32")]
    cpu_backend: web_worker::WorkerBackend,
}

impl App {
    fn new(ctx: &egui::Context) -> Self {
        setup_style(ctx);
        let config = LocalConfig { armies: ["Classic", "Classic"], players: [PlayerKind::Human, PlayerKind::Cpu { level: 3 }], chess960: false };
        let rules = engine::variants::standard();
        let mut app = App {
            screen: Screen::Menu,
            menu: MenuState {
                army: 0,
                opp_army: None,
                color: ColorPref::White,
                opponent: Opponent::Cpu,
                level: 3,
                chess960: false,
                join_code: String::new(),
                time_control: None,
            },
            mode: Mode::Local(config.clone()),
            game: Game::new(&rules, config.players),
            board: BoardUi::default(),
            promotion: Vec::new(),
            flip: false,
            sprites: SpriteCache::default(),
            use_sprites: true,
            use_book: true,
            notice: None,
            error: None,
            dev_info: String::new(),
            fen_input: String::new(),
            resign_armed: None,
            invite: web::url_room(),
            tutorial: None,
            show_ranges: web::load_flag(RANGES_KEY).unwrap_or(true),
            back: web::BackGuard::new(ctx),
            leave_prompt: false,
            #[cfg(target_arch = "wasm32")]
            cpu_backend: web_worker::WorkerBackend::default(),
        };
        // Coming back to a room this browser was already playing in (e.g. after a reload).
        if let Some(code) = app.invite.clone()
            && let Some(token) = web::saved_token(&code)
        {
            app.menu.opponent = Opponent::Online;
            let hello = ClientMsg::Join { version: PROTOCOL_VERSION.into(), code, army: app.my_army().into(), token: Some(token) };
            app.start_online(ctx, hello);
        }
        app
    }

    fn my_army(&self) -> &'static str {
        ARMY_NAMES[self.menu.army]
    }

    /// Platform setup for every new game (in the browser: run the CPU in a Web Worker).
    #[allow(unused_mut)]
    fn prepare(&self, mut game: Game) -> Game {
        game.set_use_book(self.use_book);
        #[cfg(target_arch = "wasm32")]
        game.set_cpu_backend(Box::new(self.cpu_backend.clone()));
        game
    }

    fn reset_board_ui(&mut self) {
        self.board.clear();
        self.promotion.clear();
        self.resign_armed = None;
        self.fen_input = self.game.fen();
    }

    fn notify(&mut self, msg: impl Into<String>) {
        self.notice = Some((msg.into(), Instant::now()));
    }

    /// The colour the local player controls (None when both sides are on this device).
    fn me(&self) -> Option<Color> {
        match &self.mode {
            Mode::Local(cfg) => match cfg.players {
                [PlayerKind::Human, PlayerKind::Human] => None,
                [PlayerKind::Human, _] => Some(Color::White),
                [_, PlayerKind::Human] => Some(Color::Black),
                _ => None,
            },
            Mode::Online(on) => on.you,
        }
    }

    fn online(&mut self) -> Option<&mut Online> {
        match &mut self.mode {
            Mode::Online(on) => Some(on),
            Mode::Local(_) => None,
        }
    }

    // ------------------------------------------------------------ local games

    fn start_local(&mut self, cfg: LocalConfig) {
        let setup = if cfg.chess960 { Setup::Chess960((random_u32() % 960) as u16) } else { Setup::Standard };
        let rules = engine::variants::matchup_by_name(cfg.armies[0], cfg.armies[1], setup).expect("armies from ARMY_NAMES always build");
        self.game = self.prepare(Game::new(&rules, cfg.players));
        self.mode = Mode::Local(cfg);
        self.screen = Screen::Play;
        self.flip = false;
        self.dev_info.clear();
        self.reset_board_ui();
    }

    fn start_from_menu(&mut self) {
        let m = &self.menu;
        let mine = ARMY_NAMES[m.army];
        let theirs = ARMY_NAMES[m.opp_army.unwrap_or_else(|| random_u32() as usize % ARMY_NAMES.len())];
        let me = resolve_color(m.color);
        let mut armies = [mine, mine];
        armies[me.opposite().index()] = theirs;
        let players = match m.opponent {
            Opponent::Cpu => {
                let mut p = [PlayerKind::Cpu { level: m.level }; 2];
                p[me.index()] = PlayerKind::Human;
                p
            }
            _ => [PlayerKind::Human; 2],
        };
        let cfg = LocalConfig { armies, players, chess960: m.chess960 };
        self.start_local(cfg);
    }

    fn load_fen(&mut self) {
        let rules = Arc::clone(self.game.rules());
        match Game::from_fen(&rules, self.fen_input.trim(), self.game.players()) {
            Ok(g) => {
                self.game = self.prepare(g);
                self.reset_board_ui();
            }
            Err(e) => self.notify(format!("FEN error: {e}")),
        }
    }

    fn handle_events(&mut self, events: Vec<GameEvent>) {
        for e in events {
            match e {
                GameEvent::MovePlayed(rec) => {
                    self.fen_input = self.game.fen();
                    if let Some(info) = rec.cpu {
                        self.dev_info = if info.from_book {
                            format!("CPU: {}  (opening book)", rec.notation)
                        } else {
                            format!(
                                "CPU: {}  (depth {}, eval {}, {} nodes, {:.2}s)",
                                rec.notation,
                                info.depth,
                                format_score(info.score),
                                info.nodes,
                                info.elapsed.as_secs_f32()
                            )
                        };
                    }
                }
                GameEvent::CpuError(e) => self.notify(format!("Computer error: {e}")),
                GameEvent::CpuThinking(_) | GameEvent::GameOver(_) => {}
            }
        }
    }

    /// A move made on this device (tap, drag or promotion pick).
    fn play_local(&mut self, m: Move) {
        self.board.clear();
        self.promotion.clear();
        match self.game.play(m) {
            Ok(events) => {
                let ply = self.game.log().len().saturating_sub(1) as u32;
                if let Some(GameEvent::MovePlayed(rec)) = events.first()
                    && let Some(on) = self.online()
                {
                    let uci = rec.uci.clone();
                    if let Some(v) = on.view.as_mut() {
                        v.moves.push(uci.clone());
                        v.draw_offer = None;
                        v.takeback_offer = None;
                    }
                    if let Some(n) = &on.net {
                        n.send(&ClientMsg::Move { ply, uci });
                    }
                }
                self.handle_events(events);
            }
            Err(e) => self.notify(format!("{e:?}")),
        }
    }

    // ------------------------------------------------------------ online games

    fn start_online(&mut self, ctx: &egui::Context, hello: ClientMsg) {
        let my_army = match &hello {
            ClientMsg::Create { army, .. } | ClientMsg::Join { army, .. } => army.clone(),
            _ => self.my_army().to_string(),
        };
        let net = match NetClient::connect(ctx) {
            Ok(n) => n,
            Err(e) => {
                self.error = Some(e);
                return;
            }
        };
        net.send(&hello);
        self.mode = Mode::Online(Box::new(Online {
            net: Some(net),
            hello,
            my_army,
            code: None,
            you: None,
            view: None,
            status: NetStatus::Connecting,
            resync: false,
            last_ping: Instant::now(),
            retry_at: None,
            clock_at: Instant::now(),
            chat_input: String::new(),
            chat_unread: 0,
            chat_muted: false,
        }));
        self.error = None;
        self.screen = Screen::Play;
        self.flip = false;
        self.reset_board_ui();
    }

    fn create_room(&mut self, ctx: &egui::Context) {
        let setup = if self.menu.chess960 { NetSetup::Chess960 { index: (random_u32() % 960) as u16 } } else { NetSetup::Standard };
        let hello = ClientMsg::Create {
            version: PROTOCOL_VERSION.into(),
            army: self.my_army().into(),
            color: self.menu.color,
            setup,
            time_control: self.menu.time_control,
        };
        self.start_online(ctx, hello);
    }

    fn join_room(&mut self, ctx: &egui::Context, code: &str) {
        let code = session::net::clean_code(code);
        if code.is_empty() {
            self.error = Some("Enter the room code your friend sent you.".into());
            return;
        }
        let token = web::saved_token(&code);
        let hello = ClientMsg::Join { version: PROTOCOL_VERSION.into(), code, army: self.my_army().into(), token };
        self.start_online(ctx, hello);
    }

    /// Leaves the room (forfeiting an unfinished game) and goes back to the menu.
    fn leave_online(&mut self) {
        if let Some(on) = self.online()
            && let Some(n) = on.net.take()
        {
            n.send(&ClientMsg::Leave);
        }
        web::clear_seat();
        web::set_url_room(None);
        self.invite = None;
        self.mode = Mode::Local(LocalConfig { armies: ["Classic"; 2], players: [PlayerKind::Human; 2], chess960: false });
        self.screen = Screen::Menu;
    }

    /// Drop back to the menu because the room can't be used.
    fn fail_online(&mut self, message: String) {
        self.leave_online();
        self.error = Some(message);
    }

    fn poll_online(&mut self, ctx: &egui::Context) {
        let Some(on) = self.online() else { return };
        let now = Instant::now();
        if on.retry_at.is_some_and(|t| now >= t) {
            on.retry_at = None;
            match NetClient::connect(ctx) {
                Ok(n) => {
                    n.send(&on.hello);
                    on.net = Some(n);
                }
                Err(_) => on.retry_at = Some(now + RETRY_AFTER),
            }
        }
        if let Some(n) = &on.net
            && n.is_open()
            && now.duration_since(on.last_ping) > PING_EVERY
        {
            n.send(&ClientMsg::Ping);
            on.last_ping = now;
        }
        let events = on.net.as_ref().map(NetClient::poll).unwrap_or_default();
        ctx.request_repaint_after(Duration::from_secs(1));
        for e in events {
            match e {
                NetEvent::Closed => {
                    let Some(on) = self.online() else { return };
                    on.net = None;
                    if on.code.is_some() {
                        on.status = NetStatus::Reconnecting;
                        on.retry_at = Some(Instant::now() + RETRY_AFTER);
                    } else {
                        self.fail_online("Couldn't reach the game server. Check your connection and try again.".into());
                        return;
                    }
                }
                NetEvent::Msg(m) => self.on_server_msg(m),
            }
        }
    }

    fn on_server_msg(&mut self, msg: ServerMsg) {
        let Some(on) = self.online() else { return };
        match msg {
            ServerMsg::Welcome { code, token, you } => {
                web::save_seat(&code, &token);
                web::set_url_room(Some(&code));
                on.hello = ClientMsg::Join { version: PROTOCOL_VERSION.into(), code: code.clone(), army: on.my_army.clone(), token: Some(token) };
                on.code = Some(code);
                on.you = Some(you);
                on.status = NetStatus::Live;
                self.invite = None;
            }
            ServerMsg::Room(view) => {
                on.status = NetStatus::Live;
                on.clock_at = Instant::now();
                self.apply_room(view);
            }
            ServerMsg::Moved { ply, uci, clock } => {
                if let Some(v) = on.view.as_mut() {
                    // A move answers any open draw offer or takeback request.
                    v.draw_offer = None;
                    v.takeback_offer = None;
                    if clock.is_some() {
                        v.clock = clock;
                        on.clock_at = Instant::now();
                    }
                }
                self.apply_moved(ply, uci);
            }
            ServerMsg::Chat(line) => {
                let mine = on.you == Some(line.from);
                // Muted: the message is kept (unmuting shows it) but doesn't announce itself.
                let announce = !mine && !on.chat_muted;
                if announce {
                    on.chat_unread += 1;
                }
                if let Some(v) = on.view.as_mut() {
                    v.chat.push(line.clone());
                }
                if announce {
                    self.notify(format!("Opponent: {}", line.text));
                }
            }
            ServerMsg::Opponent { connected } => {
                if let Some(v) = on.view.as_mut() {
                    v.opponent_connected = connected;
                }
                self.notify(if connected { "Your opponent is back." } else { "Your opponent lost connection." });
            }
            ServerMsg::Error { message } => {
                if on.you.is_none() {
                    self.fail_online(message);
                } else {
                    on.resync = true;
                    self.notify(message);
                }
            }
            ServerMsg::Pong => {}
        }
    }

    fn apply_room(&mut self, view: RoomView) {
        let Some(on) = self.online() else { return };
        let new_game = on.resync || on.view.as_ref().is_none_or(|v| v.game_no != view.game_no || v.undo_no != view.undo_no || !v.started());
        on.resync = false;
        on.you = Some(view.you);
        let started = view.started();
        let you = view.you;
        on.view = Some(view.clone());
        if !started {
            return;
        }
        let ours: Vec<String> = self.game.log().iter().map(|r| r.uci.clone()).collect();
        if !new_game && view.moves.starts_with(&ours) {
            // We're behind: catch up.
            if let Err(e) = self.game.replay_uci(&view.moves[ours.len()..]) {
                self.notify(e);
            }
        } else if !new_game && ours.starts_with(&view.moves) {
            // Our own move is on its way to the server: keep it.
        } else {
            let Some(rules) = view.rules() else { return };
            let mut players = [PlayerKind::Remote; 2];
            players[you.index()] = PlayerKind::Human;
            self.game = self.prepare(Game::new(&rules, players));
            if let Err(e) = self.game.replay_uci(&view.moves) {
                self.notify(e);
            }
            self.reset_board_ui();
        }
    }

    fn apply_moved(&mut self, ply: u32, uci: String) {
        let have = self.game.log().len() as u32;
        if ply < have {
            return; // our own move coming back
        }
        if ply == have && self.game.find_uci(&uci).is_some() {
            let _ = self.game.replay_uci(std::slice::from_ref(&uci));
            self.board.clear();
            self.promotion.clear();
            if let Some(on) = self.online()
                && let Some(v) = on.view.as_mut()
            {
                v.moves.push(uci);
            }
            return;
        }
        // Out of step: ask the server for a fresh snapshot.
        if let Some(on) = self.online() {
            on.resync = true;
            if let Some(n) = &on.net {
                n.send(&on.hello);
            }
        }
    }

    fn send_online(&mut self, msg: ClientMsg) {
        if let Some(on) = self.online()
            && let Some(n) = &on.net
        {
            n.send(&msg);
        }
    }

    // ------------------------------------------------------------ text

    /// The finished game's result, from the local player's point of view.
    fn result_line(&self) -> Option<String> {
        let result = match &self.mode {
            Mode::Online(on) => on.view.as_ref().and_then(|v| v.result.clone()).or_else(|| self.game.outcome().map(NetResult::from_outcome)),
            Mode::Local(_) => self.game.outcome().map(NetResult::from_outcome),
        }?;
        let reason = capitalise(&result.reason);
        Some(match (result.winner, self.me()) {
            (None, _) => format!("Draw by {}", result.reason),
            (Some(w), Some(me)) if w == me => format!("{reason}. You win!"),
            (Some(_), Some(_)) => format!("{reason}. You lose."),
            (Some(w), None) => format!("{reason}. {} wins.", w.name()),
        })
    }

    fn status_line(&self) -> String {
        let side = self.game.side_to_move();
        let check = if self.game.view().checked.is_empty() { "" } else { " (check!)" };
        let phase = if self.game.in_double_move() {
            " Second move of the double move."
        } else if self.game.king_armed() {
            " Turn stolen: make the first of two moves."
        } else {
            ""
        };
        let who = match (self.me(), &self.mode) {
            (Some(me), _) if me == side => "Your move".to_string(),
            (Some(_), Mode::Online(_)) => "Opponent's move".to_string(),
            (Some(_), Mode::Local(_)) => {
                if self.game.cpu_thinking() {
                    "Computer is thinking…".to_string()
                } else {
                    "Computer's move".to_string()
                }
            }
            (None, _) => format!("{} to move", side.name()),
        };
        format!("{who}{check}{phase}")
    }

    /// "Robotic · You", "Necrotic · Computer (Casual)", …
    fn player_label(&self, color: Color) -> String {
        let army = &self.game.rules().army(color).name;
        let who = match (&self.mode, self.game.players()[color.index()]) {
            (_, PlayerKind::Cpu { level }) => format!("Computer ({})", armies::level_name(level)),
            (Mode::Online(_), PlayerKind::Human) => "You".into(),
            (Mode::Online(on), _) => {
                let away = on.view.as_ref().is_some_and(|v| !v.opponent_connected);
                if away { "Opponent (offline)".into() } else { "Opponent".into() }
            }
            (Mode::Local(_), _) if self.me() == Some(color) => "You".into(),
            (Mode::Local(_), _) => color.name().into(),
        };
        format!("{army} · {who}")
    }
}

// ---------------------------------------------------------------------------
// UI
// ---------------------------------------------------------------------------

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll_online(&ctx);
        // Browser Back: the tutorial goes to the menu; a game asks first.
        if self.back.update(self.screen != Screen::Menu) {
            match self.screen {
                Screen::Tutorial => self.screen = Screen::Menu,
                Screen::Play => {
                    self.leave_prompt = true;
                    // Going back may have dropped the room from the address bar.
                    if let Mode::Online(on) = &self.mode
                        && let Some(code) = &on.code
                    {
                        web::set_url_room(Some(code));
                    }
                }
                Screen::Menu => {}
            }
        }
        if self.screen != Screen::Play {
            self.leave_prompt = false;
        }
        if let Mode::Online(on) = &self.mode
            && on.clock_running()
        {
            // Keep the ticking clock (and its tenths in time trouble) moving.
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        let events = self.game.update();
        self.handle_events(events);
        if self.game.cpu_thinking() {
            ctx.request_repaint_after(Duration::from_millis(30));
        }
        if self.notice.as_ref().is_some_and(|(_, t)| t.elapsed() > Duration::from_secs(4)) {
            self.notice = None;
        }

        let frame = egui::Frame::new().fill(BG).inner_margin(Margin::same(10));
        egui::CentralPanel::default_margins().frame(frame).show(ui, |ui| match self.screen {
            Screen::Menu => self.menu_screen(ui),
            Screen::Play => self.play_screen(ui),
            Screen::Tutorial => self.tutorial_screen(ui),
        });
        // Notices float over the page instead of pushing the board around.
        if let Some((msg, shown)) = &self.notice {
            let toast = egui::Frame::new()
                .fill(Color32::from_rgb(52, 46, 34))
                .stroke(Stroke::new(1.0, ACCENT))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::symmetric(14, 10));
            egui::Area::new(Id::unique("toast")).order(egui::Order::Foreground).anchor(egui::Align2::CENTER_TOP, Vec2::new(0.0, 52.0)).interactable(false).show(&ctx, |ui| {
                ui.set_max_width((ctx.content_rect().width() - 40.0).min(460.0));
                toast.show(ui, |ui| ui.label(RichText::new(msg).color(Color32::WHITE).size(16.0)));
            });
            ctx.request_repaint_after(Duration::from_secs(4).saturating_sub(shown.elapsed()));
        }
        self.promotion_picker(&ctx);
        self.leave_dialog(&ctx);
    }
}

impl App {
    // ------------------------------------------------------------ menu

    fn menu_screen(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            centered_column(ui, 520.0, |ui| {
                ui.add_space(8.0);
                ui.label(RichText::new("Chess Pluss").size(34.0).strong().color(ACCENT));
                ui.label(RichText::new("Every army plays by its own rules.").color(MUTED));
                ui.add_space(10.0);

                if ui.add(egui::Button::new(RichText::new("New here? Learn the armies (tutorial)").size(17.0)).min_size(Vec2::new(ui.available_width(), 42.0))).clicked() {
                    self.tutorial.get_or_insert_with(tutorial::Tutorial::new);
                    self.screen = Screen::Tutorial;
                }
                ui.add_space(8.0);

                if let Some(e) = &self.error {
                    card(ui, |ui| {
                        ui.label(RichText::new(e).color(DANGER));
                    });
                }

                if let Some(code) = self.invite.clone() {
                    card(ui, |ui| {
                        ui.label(RichText::new(format!("You're invited to room {code}")).strong().size(19.0));
                        ui.label("Pick your army below, then join.");
                        if primary_button(ui, "Join game").clicked() {
                            self.join_room(&ctx, &code);
                        }
                    });
                }

                card(ui, |ui| {
                    ui.label(RichText::new("Your army").strong().size(18.0));
                    army_picker(ui, &mut self.sprites, ("mine", 0), &mut self.menu.army);
                    army_rules(ui, ARMY_NAMES[self.menu.army]);
                });

                card(ui, |ui| {
                    ui.label(RichText::new("Play").strong().size(18.0));
                    segmented(ui, &mut self.menu.opponent, &[(Opponent::Cpu, "Computer"), (Opponent::Online, "Online friend"), (Opponent::SameDevice, "Same device")]);
                    ui.add_space(4.0);
                    match self.menu.opponent {
                        Opponent::Cpu => self.menu_cpu(ui),
                        Opponent::SameDevice => self.menu_same_device(ui),
                        Opponent::Online => self.menu_online(ui, &ctx),
                    }
                });

                egui::CollapsingHeader::new(RichText::new("Settings").strong()).id_salt("settings").show(ui, |ui| self.ranges_checkbox(ui));
                egui::CollapsingHeader::new(RichText::new("All armies").strong()).id_salt("all-armies").show(ui, |ui| {
                    for name in ARMY_NAMES {
                        ui.horizontal(|ui| {
                            if let Some(icon) = army_icon(ui, &mut self.sprites, name, 26.0) {
                                ui.add(icon);
                            }
                            ui.label(RichText::new(name).strong().color(ACCENT));
                        });
                        army_rules(ui, name);
                        ui.add_space(4.0);
                    }
                });
                ui.add_space(6.0);
                ui.label(RichText::new(format!("v{PROTOCOL_VERSION} alpha")).small().color(MUTED));
            });
        });
    }

    fn tutorial_screen(&mut self, ui: &mut egui::Ui) {
        let tut = self.tutorial.get_or_insert_with(tutorial::Tutorial::new);
        if let tutorial::TutorialAction::Close = tut.ui(ui, &mut self.sprites, self.use_sprites, self.show_ranges) {
            self.screen = Screen::Menu;
        }
    }

    fn menu_opponent_army(&mut self, ui: &mut egui::Ui) {
        ui.label("Opponent's army");
        let mut choice = self.menu.opp_army.unwrap_or(ARMY_NAMES.len());
        let sprites = &mut self.sprites;
        ui.horizontal_wrapped(|ui| {
            let size = Vec2::new(118.0, 48.0);
            for (i, name) in ARMY_NAMES.iter().enumerate() {
                if army_button(ui, sprites, name, choice == i, size, 40.0, true).clicked() {
                    choice = i;
                }
            }
            if ui.add(egui::Button::selectable(choice == ARMY_NAMES.len(), "Random").min_size(size)).clicked() {
                choice = ARMY_NAMES.len();
            }
        });
        self.menu.opp_army = (choice < ARMY_NAMES.len()).then_some(choice);
    }

    fn menu_color(&mut self, ui: &mut egui::Ui) {
        ui.label("You play");
        segmented(ui, &mut self.menu.color, &[(ColorPref::White, "White"), (ColorPref::Black, "Black"), (ColorPref::Random, "Random")]);
    }

    fn menu_cpu(&mut self, ui: &mut egui::Ui) {
        self.menu_opponent_army(ui);
        self.menu_color(ui);
        ui.label(format!("Difficulty: {}", armies::level_name(self.menu.level)));
        ui.horizontal_wrapped(|ui| {
            for level in 1..=MAX_LEVEL {
                let b = egui::Button::selectable(self.menu.level == level, level.to_string()).min_size(Vec2::new(44.0, 36.0));
                if ui.add(b).on_hover_text(armies::level_name(level)).clicked() {
                    self.menu.level = level;
                }
            }
        });
        ui.checkbox(&mut self.menu.chess960, "Chess960 (shuffled back rank)");
        ui.add_space(4.0);
        if primary_button(ui, "Start game").clicked() {
            self.start_from_menu();
        }
    }

    fn menu_same_device(&mut self, ui: &mut egui::Ui) {
        ui.label(RichText::new("Two players take turns on this device. You play White.").color(MUTED));
        self.menu_opponent_army(ui);
        ui.checkbox(&mut self.menu.chess960, "Chess960 (shuffled back rank)");
        ui.add_space(4.0);
        if primary_button(ui, "Start game").clicked() {
            self.menu.color = ColorPref::White;
            self.start_from_menu();
        }
    }

    fn menu_online(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.label(RichText::new("Create a room and send the link to a friend. They pick their own army.").color(MUTED));
        self.menu_color(ui);
        ui.label("Clock (minutes + seconds added per move)");
        time_control_grid(ui, &mut self.menu.time_control);
        ui.checkbox(&mut self.menu.chess960, "Chess960 (shuffled back rank)");
        if primary_button(ui, "Create room").clicked() {
            self.create_room(ctx);
        }
        ui.add_space(8.0);
        ui.separator();
        ui.label("Or join a friend's room");
        let mut join = false;
        ui.horizontal(|ui| {
            let edit = egui::TextEdit::singleline(&mut self.menu.join_code)
                .hint_text("Room code")
                .char_limit(64)
                .desired_width(140.0)
                .font(FontId::new(20.0, FontFamily::Monospace));
            let r = ui.add(edit);
            join |= r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            join |= ui.add(egui::Button::new("Join").min_size(Vec2::new(80.0, 36.0))).clicked();
        });
        if join {
            let code = self.menu.join_code.clone();
            self.join_room(ctx, &code);
        }
    }

    // ------------------------------------------------------------ game screen

    fn play_screen(&mut self, ui: &mut egui::Ui) {
        if let Mode::Online(on) = &self.mode
            && !on.view.as_ref().is_some_and(RoomView::started)
        {
            self.waiting_screen(ui);
            return;
        }
        let avail = ui.available_size();
        let landscape = avail.x >= 720.0 && avail.x > avail.y * 1.15;
        let strip_h = 30.0;
        if landscape {
            let side_w = (avail.x * 0.36).clamp(280.0, 380.0);
            let board_w = avail.x - side_w - 16.0;
            let size = board_w.min(avail.y - 2.0 * strip_h - 16.0).max(160.0);
            let column = egui::Layout::top_down(egui::Align::Min);
            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(Vec2::new(board_w, avail.y), egui::Layout::top_down(egui::Align::Center), |ui| {
                    self.board_column(ui, size, strip_h);
                });
                ui.add_space(8.0);
                ui.allocate_ui_with_layout(Vec2::new(side_w, avail.y), column, |ui| {
                    egui::ScrollArea::vertical().id_salt("side").auto_shrink(false).show(ui, |ui| {
                        self.top_bar(ui);
                        self.info_panel(ui, true);
                    });
                });
            });
        } else {
            // The board stays put; only the panel underneath scrolls (a scroll area
            // around the board would also fight with dragging pieces).
            self.top_bar(ui);
            let size = avail.x.min(avail.y - 2.0 * strip_h - 150.0).max(160.0);
            ui.vertical_centered(|ui| self.board_column(ui, size, strip_h));
            ui.add_space(4.0);
            egui::ScrollArea::vertical().id_salt("portrait").auto_shrink(false).show(ui, |ui| self.info_panel(ui, false));
        }
    }

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if ui.add(egui::Button::new("\u{2190} Menu").min_size(Vec2::new(0.0, 34.0))).clicked() {
                if matches!(self.mode, Mode::Online(_)) {
                    // Leaving an online game needs the same confirmation as resigning.
                    self.leave_or_confirm();
                } else {
                    self.screen = Screen::Menu;
                }
            }
            if let Mode::Online(on) = &self.mode
                && let Some(code) = &on.code
            {
                ui.label(RichText::new(format!("Room {code}")).monospace().color(MUTED));
                if on.status == NetStatus::Reconnecting {
                    ui.label(RichText::new("Reconnecting…").color(DANGER));
                }
            }
        });
    }

    fn leave_or_confirm(&mut self) {
        let unfinished = self.result_line().is_none();
        if !unfinished || self.resign_armed.is_some_and(|t| t.elapsed() < CONFIRM_WINDOW) {
            self.leave_online();
        } else {
            self.resign_armed = Some(Instant::now());
            self.notify("Leaving forfeits the game. Tap Menu again to leave.");
        }
    }

    fn board_column(&mut self, ui: &mut egui::Ui, size: f32, strip_h: f32) {
        let bottom = self.me().unwrap_or(Color::White);
        let flipped = (bottom == Color::Black) != self.flip;
        let (top_color, bottom_color) = if flipped { (Color::White, Color::Black) } else { (Color::Black, Color::White) };
        self.player_strip(ui, top_color, size, strip_h);
        let interactive = self.game.is_human_turn() && self.promotion.is_empty();
        // A turned-over king (double move armed) gets a gold frame.
        let marks = if self.game.king_armed() { self.game.position().royal_squares(self.game.side_to_move()) } else { Vec::new() };
        let opts = BoardOptions { flipped, interactive, use_sprites: self.use_sprites, marks, peek: self.show_ranges };
        if let Some(candidates) = board::show(ui, &self.game, &mut self.board, &mut self.sprites, size, &opts) {
            if candidates.len() == 1 {
                self.play_local(candidates[0]);
            } else {
                self.promotion = candidates;
            }
        }
        self.player_strip(ui, bottom_color, size, strip_h);
    }

    fn player_strip(&mut self, ui: &mut egui::Ui, color: Color, width: f32, height: f32) {
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
        // The army's badge, between the turn dot and the name.
        let icon_size = height.min(30.0);
        let px = ((icon_size * ui.ctx().pixels_per_point()) as u32).div_ceil(16).max(1) * 16;
        let army = self.game.rules().army(color).name.clone();
        let icon = self.sprites.icon(ui.ctx(), &army, px);
        let p = ui.painter().clone();
        let mut right = rect.right();
        // (Online games can also end by resignation, timeout or agreement.)
        let to_move = self.result_line().is_none() && self.game.side_to_move() == color;
        let c = rect.left_center() + Vec2::new(10.0, 0.0);
        let (fill, ring) = match color {
            Color::White => (Color32::from_rgb(240, 240, 235), Color32::from_gray(90)),
            Color::Black => (Color32::from_rgb(30, 30, 34), Color32::from_gray(150)),
        };
        if to_move {
            p.circle_filled(c, 10.0, ACCENT);
        }
        p.circle_filled(c, 7.0, fill);
        p.circle_stroke(c, 7.0, Stroke::new(1.0, ring));
        let text_color = if to_move { Color32::WHITE } else { MUTED };
        let mut text_x = 16.0;
        if let Some(tex) = icon {
            let icon_rect = egui::Rect::from_center_size(c + Vec2::new(16.0 + icon_size / 2.0, 0.0), Vec2::splat(icon_size));
            let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
            p.image(tex, icon_rect, uv, Color32::WHITE);
            text_x += icon_size + 4.0;
        }
        p.text(c + Vec2::new(text_x, 0.0), egui::Align2::LEFT_CENTER, self.player_label(color), FontId::proportional(16.0), text_color);

        // Clock, right-aligned: a highlighted pill while it runs, red when low.
        if let Mode::Online(on) = &self.mode
            && let Some(left) = on.clock_left(color)
        {
            let running = on.clock_running() && to_move;
            let low = left < Duration::from_secs(20);
            let text = format_clock(left);
            let font = FontId::monospace(17.0);
            let galley = p.layout_no_wrap(text, font, if running { Color32::from_rgb(30, 24, 12) } else if low { DANGER } else { Color32::WHITE });
            let pad = Vec2::new(8.0, 2.0);
            let size = galley.size() + 2.0 * pad;
            let pill = egui::Rect::from_min_size(rect.right_center() - Vec2::new(size.x, size.y / 2.0), size);
            let fill = match (running, low) {
                (true, true) => DANGER,
                (true, false) => ACCENT,
                _ => CARD,
            };
            p.rect_filled(pill, CornerRadius::same(6), fill);
            p.galley(pill.min + pad, galley, Color32::WHITE);
            right = pill.left() - 8.0;
        }

        // The Demonic double move: a small toggle next to the clock of the side
        // that may use it. Armed, it glows and the king's square is framed.
        if self.game.side_to_move() == color && self.game.can_turn_king() {
            let armed = self.game.king_armed();
            let font = FontId::proportional(15.0);
            let ink = if armed { Color32::from_rgb(30, 24, 12) } else { Color32::WHITE };
            let galley = p.layout_no_wrap("Steal".into(), font, ink);
            let pad = Vec2::new(10.0, 4.0);
            let size = galley.size() + 2.0 * pad;
            let pill = egui::Rect::from_min_size(egui::pos2(right - size.x, rect.center().y - size.y / 2.0), size);
            let response = ui
                .interact(pill, ui.scope_id().with(("double-move", color.index())), Sense::click())
                .on_hover_text(if armed {
                    "Turn stolen: your next two moves are in a row. Tap to cancel."
                } else {
                    "Steal a turn: move twice in a row (once per game)."
                });
            let fill = match (armed, response.hovered()) {
                (true, _) => ACCENT,
                (false, true) => CARD.gamma_multiply(1.6),
                (false, false) => CARD,
            };
            p.rect_filled(pill, CornerRadius::same(12), fill);
            p.rect_stroke(pill, CornerRadius::same(12), Stroke::new(1.0, ACCENT), egui::StrokeKind::Inside);
            p.galley(pill.min + pad, galley, ink);
            if response.clicked() {
                self.game.turn_king(!armed);
                self.board.clear();
            }
        }
    }

    fn info_panel(&mut self, ui: &mut egui::Ui, wide: bool) {
        // Status or result.
        if let Some(result) = self.result_line() {
            card(ui, |ui| {
                ui.label(RichText::new(result).strong().size(20.0).color(ACCENT));
                self.game_over_buttons(ui);
            });
        } else {
            ui.label(RichText::new(self.status_line()).strong().size(17.0));
            if let Mode::Online(on) = &self.mode
                && on.view.as_ref().is_some_and(|v| !v.opponent_connected)
            {
                ui.label(RichText::new("Your opponent is offline. Their seat is kept for when they come back.").color(MUTED));
            }
            // The opponent's draw offer.
            if let Mode::Online(on) = &self.mode
                && let (Some(v), Some(you)) = (&on.view, on.you)
                && v.draw_offer == Some(you.opposite())
            {
                card(ui, |ui| {
                    ui.label(RichText::new("Your opponent offers a draw.").strong().color(GOOD));
                    ui.horizontal(|ui| {
                        let big = Vec2::new(0.0, 38.0);
                        if primary_button_sized(ui, "Accept draw", big).clicked() {
                            self.send_online(ClientMsg::OfferDraw);
                        }
                        if ui.add(egui::Button::new("Decline").min_size(big)).clicked() {
                            self.send_online(ClientMsg::DeclineDraw);
                        }
                    });
                    ui.label(RichText::new("Making a move also declines it.").small().color(MUTED));
                });
            }
            // The opponent's takeback request.
            if let Mode::Online(on) = &self.mode
                && let (Some(v), Some(you)) = (&on.view, on.you)
                && v.takeback_offer == Some(you.opposite())
            {
                card(ui, |ui| {
                    ui.label(RichText::new("Your opponent asks to take back their last move.").strong().color(GOOD));
                    ui.horizontal(|ui| {
                        let big = Vec2::new(0.0, 38.0);
                        if primary_button_sized(ui, "Allow takeback", big).clicked() {
                            self.send_online(ClientMsg::Takeback);
                        }
                        if ui.add(egui::Button::new("Decline").min_size(big)).clicked() {
                            self.send_online(ClientMsg::DeclineTakeback);
                        }
                    });
                    ui.label(RichText::new("Making a move also declines it.").small().color(MUTED));
                });
            }
        }

        // Actions.
        ui.horizontal_wrapped(|ui| {
            let big = Vec2::new(0.0, 38.0);
            if ui.add(egui::Button::new("Flip board").min_size(big)).clicked() {
                self.flip = !self.flip;
            }
            match &self.mode {
                Mode::Local(_) => {
                    if !self.game.log().is_empty() && ui.add(egui::Button::new("Undo").min_size(big)).clicked() {
                        self.game.undo();
                        self.reset_board_ui();
                    }
                    if self.result_line().is_none() && ui.add(egui::Button::new("Restart").min_size(big)).clicked()
                        && let Mode::Local(cfg) = &self.mode
                    {
                        let cfg = cfg.clone();
                        self.start_local(cfg);
                    }
                    // Resign (tap twice): you against the computer, or the side to move
                    // when two people share the device.
                    if self.result_line().is_none() {
                        let armed = self.resign_armed.is_some_and(|t| t.elapsed() < CONFIRM_WINDOW);
                        let text = if armed { RichText::new("Tap again to resign").color(DANGER) } else { RichText::new("Resign") };
                        if ui.add(egui::Button::new(text).min_size(big)).clicked() {
                            if armed {
                                self.resign_armed = None;
                                let loser = self.me().unwrap_or(self.game.side_to_move());
                                self.game.resign(loser);
                                self.reset_board_ui();
                            } else {
                                self.resign_armed = Some(Instant::now());
                            }
                        }
                    }
                }
                Mode::Online(on) => {
                    if self.result_line().is_none() {
                        // Draw offers: one button, or a note that ours is waiting.
                        let offer = on.view.as_ref().and_then(|v| v.draw_offer);
                        let takeback = on.view.as_ref().and_then(|v| v.takeback_offer);
                        let you = on.you;
                        // Takebacks: only once you've moved.
                        let moved = you.is_some_and(|y| self.game.log().iter().any(|r| r.color == y));
                        if takeback.is_some() && takeback == you {
                            ui.label(RichText::new("Takeback requested").color(MUTED));
                        } else if takeback.is_none() && moved && ui.add(egui::Button::new("Takeback").min_size(big)).clicked() {
                            self.send_online(ClientMsg::Takeback);
                        }
                        match offer {
                            Some(c) if Some(c) == you => {
                                ui.label(RichText::new("Draw offered").color(MUTED));
                            }
                            Some(_) => {}
                            None => {
                                if ui.add(egui::Button::new("Offer draw").min_size(big)).clicked() {
                                    self.send_online(ClientMsg::OfferDraw);
                                }
                            }
                        }
                        let armed = self.resign_armed.is_some_and(|t| t.elapsed() < CONFIRM_WINDOW);
                        let text = if armed { RichText::new("Tap again to resign").color(DANGER) } else { RichText::new("Resign") };
                        if ui.add(egui::Button::new(text).min_size(big)).clicked() {
                            if armed {
                                self.resign_armed = None;
                                self.send_online(ClientMsg::Resign);
                            } else {
                                self.resign_armed = Some(Instant::now());
                            }
                        }
                    }
                }
            }
        });

        if matches!(self.mode, Mode::Online(_)) {
            self.chat_panel(ui, wide);
        }

        self.rules_panel(ui, wide);

        // Move list.
        let log = self.game.log();
        let header = format!("Moves ({})", log.len());
        egui::CollapsingHeader::new(header).id_salt("moves").default_open(wide).show(ui, |ui| {
            let height = if wide { 260.0 } else { 140.0 };
            egui::ScrollArea::vertical().id_salt("move-list").max_height(height).stick_to_bottom(true).show(ui, |ui| {
                // Pair moves into turns by colour (a double move gives one side two in a row).
                let mut line = String::new();
                let mut turn = 0;
                let mut last = None;
                ui.horizontal_wrapped(|ui| {
                    for rec in log {
                        if rec.color == Color::White && last != Some(Color::White) {
                            if !line.is_empty() {
                                ui.monospace(std::mem::take(&mut line));
                            }
                            turn += 1;
                            line = format!("{turn}.");
                        } else if line.is_empty() {
                            turn = turn.max(1);
                            line = format!("{turn}…");
                        }
                        line.push(' ');
                        line.push_str(&rec.notation);
                        last = Some(rec.color);
                    }
                    if !line.is_empty() {
                        ui.monospace(line);
                    }
                });
            });
        });

        self.ranges_checkbox(ui);
        if matches!(self.mode, Mode::Local(_)) {
            self.dev_tools(ui);
        }
    }

    /// Both armies' rules, so nobody has to remember them from the menu.
    fn rules_panel(&mut self, ui: &mut egui::Ui, wide: bool) {
        let first = self.me().unwrap_or(Color::White);
        let sides = [first, first.opposite()];
        let names = sides.map(|c| self.game.rules().army(c).name.clone());
        let mirror = names[0] == names[1];
        let header = if mirror { format!("Rules: {}", names[0]) } else { format!("Rules: {} vs {}", names[0], names[1]) };
        egui::CollapsingHeader::new(header).id_salt("rules").default_open(wide).show(ui, |ui| {
            for (i, color) in sides.into_iter().enumerate() {
                if mirror && i == 1 {
                    break;
                }
                let title = if mirror { format!("{} · both sides", names[0]) } else { self.player_label(color) };
                ui.horizontal(|ui| {
                    if let Some(icon) = army_icon(ui, &mut self.sprites, &names[i], 22.0) {
                        ui.add(icon);
                    }
                    ui.label(RichText::new(title).strong().color(ACCENT));
                });
                army_rules(ui, &names[i]);
                ui.add_space(6.0);
            }
        });
    }

    fn game_over_buttons(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            let big = Vec2::new(0.0, 40.0);
            match &self.mode {
                Mode::Local(cfg) => {
                    let cfg = cfg.clone();
                    if primary_button_sized(ui, "Play again", big).clicked() {
                        self.start_local(cfg);
                    }
                    if ui.add(egui::Button::new("Menu").min_size(big)).clicked() {
                        self.screen = Screen::Menu;
                    }
                }
                Mode::Online(on) => {
                    let (mine, theirs) = match (&on.view, on.you) {
                        (Some(v), Some(you)) => (v.rematch[you.index()], v.rematch[you.opposite().index()]),
                        _ => (false, false),
                    };
                    if mine {
                        ui.label(RichText::new("Rematch requested. Waiting for your opponent…").color(MUTED));
                    } else {
                        let text = if theirs { "Accept rematch" } else { "Rematch" };
                        if primary_button_sized(ui, text, big).clicked() {
                            self.send_online(ClientMsg::Rematch);
                        }
                        if theirs {
                            ui.label(RichText::new("Your opponent wants a rematch (colours swap).").color(GOOD));
                        }
                    }
                    if ui.add(egui::Button::new("Leave room").min_size(big)).clicked() {
                        self.leave_online();
                    }
                }
            }
        });
    }

    /// Room chat: history, a text box, and quick replies for phones.
    fn chat_panel(&mut self, ui: &mut egui::Ui, wide: bool) {
        let Mode::Online(on) = &mut self.mode else { return };
        let unread = on.chat_unread;
        let header = if unread > 0 { format!("Chat ({unread} new)") } else { "Chat".to_string() };
        let mut send: Option<String> = None;
        let shown = egui::CollapsingHeader::new(header).id_salt("chat").default_open(wide).show(ui, |ui| {
            let you = on.you;
            ui.checkbox(&mut on.chat_muted, "Mute opponent");
            let muted = on.chat_muted;
            let lines: Vec<_> = on
                .view
                .as_ref()
                .map(|v| v.chat.iter().filter(|l| !muted || Some(l.from) == you).cloned().collect())
                .unwrap_or_default();
            egui::ScrollArea::vertical().id_salt("chat-lines").max_height(if wide { 180.0 } else { 130.0 }).stick_to_bottom(true).show(ui, |ui| {
                if lines.is_empty() {
                    ui.label(RichText::new("No messages yet.").color(MUTED));
                }
                for line in &lines {
                    let (who, color) = if Some(line.from) == you { ("You", ACCENT) } else { ("Opponent", GOOD) };
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(format!("{who}:")).strong().color(color));
                        ui.label(&line.text);
                    });
                }
            });
            ui.horizontal(|ui| {
                let edit = egui::TextEdit::singleline(&mut on.chat_input)
                    .hint_text("Say something…")
                    .char_limit(MAX_CHAT_CHARS)
                    .desired_width((ui.available_width() - 70.0).max(80.0));
                let r = ui.add(edit);
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if (enter || ui.add(egui::Button::new("Send").min_size(Vec2::new(60.0, 30.0))).clicked()) && !on.chat_input.trim().is_empty() {
                    send = Some(std::mem::take(&mut on.chat_input));
                    if enter {
                        r.request_focus();
                    }
                }
            });
            ui.horizontal_wrapped(|ui| {
                for quick in ["Good luck!", "Nice move!", "Oops", "Good game!", "Rematch?"] {
                    if ui.small_button(quick).clicked() {
                        send = Some(quick.to_string());
                    }
                }
            });
        });
        if shown.body_returned.is_some() {
            on.chat_unread = 0;
        }
        if let Some(text) = send {
            self.send_online(ClientMsg::Chat { text });
        }
    }

    fn ranges_checkbox(&mut self, ui: &mut egui::Ui) {
        let r = ui.checkbox(&mut self.show_ranges, "Show where opponent pieces can move (tap or hover them)");
        if r.changed() {
            web::save_flag(RANGES_KEY, self.show_ranges);
            self.board.clear();
        }
    }

    fn dev_tools(&mut self, ui: &mut egui::Ui) {
        egui::CollapsingHeader::new("Developer tools").id_salt("dev").show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut self.use_sprites, "Piece art");
                if ui.checkbox(&mut self.use_book, "Opening book").changed() {
                    self.game.set_use_book(self.use_book);
                }
                let paused = self.game.paused();
                if ui.button(if paused { "Resume CPU" } else { "Pause CPU" }).clicked() {
                    self.game.set_paused(!paused);
                }
            });
            if !self.dev_info.is_empty() {
                ui.label(RichText::new(&self.dev_info).small().color(MUTED));
            }
            ui.label("Position (FEN)");
            ui.add(egui::TextEdit::multiline(&mut self.fen_input).desired_rows(2).desired_width(f32::INFINITY));
            if ui.button("Load FEN").clicked() {
                self.load_fen();
            }
        });
    }

    fn waiting_screen(&mut self, ui: &mut egui::Ui) {
        let Mode::Online(on) = &self.mode else { return };
        let code = on.code.clone();
        let status = on.status.clone();
        let you = on.you;
        let army = on.my_army.clone();
        let time_control = on.view.as_ref().and_then(|v| v.time_control);
        let mut cancel = false;
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            centered_column(ui, 460.0, |ui| {
                ui.add_space(24.0);
                card(ui, |ui| match &code {
                    None => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(if status == NetStatus::Reconnecting { "Reconnecting…" } else { "Connecting to the game server…" });
                        });
                    }
                    Some(code) => {
                        ui.label(RichText::new("Your room").color(MUTED));
                        ui.label(RichText::new(code).monospace().size(44.0).strong().color(ACCENT));
                        let link = web::invite_link(code);
                        ui.label("Send this link to a friend:");
                        ui.label(RichText::new(&link).monospace().small());
                        ui.horizontal_wrapped(|ui| {
                            let big = Vec2::new(0.0, 40.0);
                            if primary_button_sized(ui, "Share link", big).clicked() && !web::share("Play Chess Pluss with me", &link) {
                                ui.ctx().copy_text(link.clone());
                                self.notice = Some(("Link copied.".into(), Instant::now()));
                            }
                            if ui.add(egui::Button::new("Copy link").min_size(big)).clicked() {
                                ui.ctx().copy_text(link.clone());
                                self.notice = Some(("Link copied.".into(), Instant::now()));
                            }
                        });
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label("Waiting for your friend to join…");
                        });
                        if let Some(you) = you {
                            ui.label(RichText::new(format!("You play {} with the {army} army.", you.name())).color(MUTED));
                        }
                        let clock = match time_control {
                            Some(tc) => format!("Clock: {} (minutes + seconds per move)", tc.label()),
                            None => "No clock.".to_string(),
                        };
                        ui.label(RichText::new(clock).color(MUTED));
                    }
                });
                if ui.add(egui::Button::new("Cancel").min_size(Vec2::new(120.0, 38.0))).clicked() {
                    cancel = true;
                }
            });
        });
        if cancel {
            self.leave_online();
        }
    }

    /// "Leave this game?" after the browser's Back button.
    fn leave_dialog(&mut self, ctx: &egui::Context) {
        if !self.leave_prompt {
            return;
        }
        let unfinished = self.result_line().is_none();
        let online = matches!(self.mode, Mode::Online(_));
        let note = match (online, unfinished) {
            (true, true) => Some("Leaving forfeits the game."),
            (false, true) => Some("This game will be lost."),
            _ => None,
        };
        let mut leave = false;
        let modal = egui::Modal::new(Id::unique("leave-game")).show(ctx, |ui| {
            ui.set_max_width(320.0);
            ui.label(RichText::new("Leave this game?").strong().size(19.0));
            if let Some(note) = note {
                ui.label(RichText::new(note).color(MUTED));
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let big = Vec2::new(0.0, 38.0);
                if ui.add(egui::Button::new(RichText::new("Leave").color(DANGER)).min_size(big)).clicked() {
                    leave = true;
                }
                primary_button_sized(ui, "Stay", big).clicked()
            })
            .inner
        });
        if leave {
            self.leave_prompt = false;
            if online {
                self.leave_online();
            } else {
                self.screen = Screen::Menu;
            }
        } else if modal.inner || modal.should_close() {
            self.leave_prompt = false;
        }
    }

    fn promotion_picker(&mut self, ctx: &egui::Context) {
        if self.promotion.is_empty() {
            return;
        }
        let rules: Arc<Ruleset> = Arc::clone(self.game.rules());
        let color = self.game.side_to_move();
        let mut chosen = None;
        let modal = egui::Modal::new(Id::unique("promotion")).show(ctx, |ui| {
            ui.label(RichText::new("Promote to").strong().size(18.0));
            ui.horizontal(|ui| {
                for &m in &self.promotion {
                    let MoveFlag::Promotion(k) = m.flag else { continue };
                    let def = &rules.piece(k).def;
                    let pv = PieceView {
                        kind: k,
                        color,
                        symbol: def.symbol,
                        name: def.name.clone(),
                        royal: def.royal,
                        army: rules.army(color).name.clone(),
                        upside_down: false,
                    };
                    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(68.0), Sense::click());
                    let fill = if resp.hovered() { board::LIGHT } else { board::DARK };
                    ui.painter().rect_filled(rect, CornerRadius::same(8), fill);
                    let px = ((rect.width() * ctx.pixels_per_point()) as u32).div_ceil(32) * 32;
                    board::draw_piece(ui.painter(), ctx, &mut self.sprites, &pv, rect.shrink(4.0), px, self.use_sprites);
                    if resp.on_hover_text(&def.name).clicked() {
                        chosen = Some(m);
                    }
                }
            });
            ui.add_space(4.0);
            ui.button("Cancel").clicked()
        });
        if let Some(m) = chosen {
            self.play_local(m);
        } else if modal.inner || modal.should_close() {
            self.promotion.clear();
            self.board.clear();
        }
    }
}

// ---------------------------------------------------------------------------
// Widgets and helpers
// ---------------------------------------------------------------------------

fn setup_style(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|s| {
        use egui::TextStyle;
        s.text_styles.insert(TextStyle::Heading, FontId::new(26.0, FontFamily::Proportional));
        s.text_styles.insert(TextStyle::Body, FontId::new(16.0, FontFamily::Proportional));
        s.text_styles.insert(TextStyle::Button, FontId::new(16.0, FontFamily::Proportional));
        s.text_styles.insert(TextStyle::Small, FontId::new(13.0, FontFamily::Proportional));
        s.text_styles.insert(TextStyle::Monospace, FontId::new(15.0, FontFamily::Monospace));
        s.spacing.button_padding = Vec2::new(14.0, 8.0);
        s.spacing.item_spacing = Vec2::new(8.0, 8.0);
        s.spacing.interact_size.y = 34.0;
        s.visuals.panel_fill = BG;
        s.visuals.selection.bg_fill = ACCENT.linear_multiply(0.55);
    });
}

/// A column of at most `max_width`, centred in the available space.
fn centered_column(ui: &mut egui::Ui, max_width: f32, add: impl FnOnce(&mut egui::Ui)) {
    let width = ui.available_width().min(max_width);
    let pad = ((ui.available_width() - width) / 2.0).max(0.0);
    ui.horizontal_top(|ui| {
        ui.add_space(pad);
        ui.vertical(|ui| {
            ui.set_width(width);
            add(ui);
        });
    });
}

fn card(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new().fill(CARD).corner_radius(CornerRadius::same(10)).inner_margin(Margin::same(14)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui);
    });
    ui.add_space(8.0);
}

fn primary_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let w = ui.available_width();
    primary_button_sized(ui, text, Vec2::new(w, 44.0))
}

fn primary_button_sized(ui: &mut egui::Ui, text: &str, size: Vec2) -> egui::Response {
    let label = RichText::new(text).strong().size(17.0).color(Color32::from_rgb(30, 24, 12));
    ui.add(egui::Button::new(label).fill(ACCENT).min_size(size))
}

fn segmented<T: PartialEq + Copy>(ui: &mut egui::Ui, value: &mut T, options: &[(T, &str)]) {
    ui.horizontal_wrapped(|ui| {
        for &(v, label) in options {
            if ui.add(egui::Button::selectable(*value == v, label).min_size(Vec2::new(0.0, 36.0))).clicked() {
                *value = v;
            }
        }
    });
}

/// Time controls as a grid of tiles, three per row: "3+2" big, "Blitz" small underneath,
/// with "No clock" as the last tile.
fn time_control_grid(ui: &mut egui::Ui, selected: &mut Option<TimeControl>) {
    const COLS: usize = 3;
    let gap = 8.0;
    let width = ((ui.available_width() - gap * (COLS - 1) as f32) / COLS as f32).floor();
    let size = Vec2::new(width, 62.0);
    let tiles: Vec<Option<TimeControl>> = TIME_CONTROLS.iter().copied().map(Some).chain([None]).collect();
    for row in tiles.chunks(COLS) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for &tile in row {
                let (rect, response) = ui.allocate_exact_size(size, Sense::click());
                let on = *selected == tile;
                let hovered = response.hovered();
                let fill = if on {
                    ACCENT
                } else if hovered {
                    Color32::from_rgb(54, 54, 62)
                } else {
                    Color32::from_rgb(44, 44, 51)
                };
                let p = ui.painter();
                p.rect_filled(rect, CornerRadius::same(8), fill);
                let (big, small) = match tile {
                    Some(tc) => (tc.label(), tc.category()),
                    None => ("\u{221E}".to_string(), "No clock"),
                };
                let ink = if on { Color32::from_rgb(30, 24, 12) } else { Color32::WHITE };
                let sub = if on { Color32::from_rgb(70, 54, 22) } else { MUTED };
                p.text(rect.center() - Vec2::new(0.0, 9.0), egui::Align2::CENTER_CENTER, big, FontId::proportional(22.0), ink);
                p.text(rect.center() + Vec2::new(0.0, 15.0), egui::Align2::CENTER_CENTER, small, FontId::proportional(13.0), sub);
                if response.clicked() {
                    *selected = tile;
                }
                if hovered {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
            }
        });
        ui.add_space(gap - ui.spacing().item_spacing.y);
    }
}

/// An army's badge icon, `size` points across.
fn army_icon<'a>(ui: &egui::Ui, sprites: &mut SpriteCache, army: &str, size: f32) -> Option<egui::Image<'a>> {
    // Rasterise at screen resolution, bucketed so it isn't re-rendered on every zoom step.
    let px = ((size * ui.ctx().pixels_per_point()) as u32).div_ceil(16).max(1) * 16;
    let tex = sprites.icon(ui.ctx(), army, px)?;
    Some(egui::Image::from_texture(egui::load::SizedTexture::new(tex, Vec2::splat(size))).fit_to_exact_size(Vec2::splat(size)))
}

/// A selectable army button: icon (`icon` points) and, if `label`, the name.
fn army_button(ui: &mut egui::Ui, sprites: &mut SpriteCache, army: &str, selected: bool, min: Vec2, icon: f32, label: bool) -> egui::Response {
    use egui::AtomExt;
    let button = match army_icon(ui, sprites, army, icon) {
        // Buttons shrink images to the text height unless told their size.
        Some(img) if label => egui::Button::selectable(selected, (img.atom_size(Vec2::splat(icon)), army)),
        Some(img) => egui::Button::selectable(selected, img.atom_size(Vec2::splat(icon))),
        None => egui::Button::selectable(selected, army),
    };
    let response = ui.add(button.min_size(min));
    if label { response } else { response.on_hover_text(army) }
}

fn army_picker(ui: &mut egui::Ui, sprites: &mut SpriteCache, id: (&str, usize), selected: &mut usize) {
    ui.push_id(id, |ui| {
        ui.horizontal_wrapped(|ui| {
            for (i, name) in ARMY_NAMES.iter().enumerate() {
                if army_button(ui, sprites, name, *selected == i, Vec2::new(118.0, 48.0), 40.0, true).clicked() {
                    *selected = i;
                }
            }
        });
    });
}

fn army_rules(ui: &mut egui::Ui, army: &str) {
    let info = armies::info(army);
    ui.label(RichText::new(info.tagline).italics().color(MUTED));
    for rule in info.rules {
        ui.horizontal_top(|ui| {
            ui.label("•");
            ui.add(egui::Label::new(*rule).wrap());
        });
    }
}

fn resolve_color(pref: ColorPref) -> Color {
    match pref {
        ColorPref::White => Color::White,
        ColorPref::Black => Color::Black,
        ColorPref::Random => {
            if random_u32().is_multiple_of(2) {
                Color::White
            } else {
                Color::Black
            }
        }
    }
}

/// Good enough for picking colours, armies and Chess960 positions.
fn random_u32() -> u32 {
    use std::sync::atomic::{AtomicU32, Ordering};
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let nanos = web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
    let mut x = nanos ^ (COUNTER.fetch_add(0x9E37_79B9, Ordering::Relaxed) as u64).wrapping_mul(0x2545_F491_4F6C_DD1D);
    x ^= x >> 33;
    x = x.wrapping_mul(0xff51_afd7_ed55_8ccd);
    x ^= x >> 33;
    x as u32
}

fn capitalise(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}

/// "4:59", "0:42", and tenths under ten seconds ("7.3").
fn format_clock(left: Duration) -> String {
    let ms = left.as_millis() as u64;
    if ms < 10_000 {
        format!("{}.{}", ms / 1000, (ms % 1000) / 100)
    } else {
        let s = ms.div_ceil(1000);
        if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
    }
}

fn format_score(s: i32) -> String {
    if engine::search::is_mate_score(s) {
        let plies = engine::search::MATE - s.abs();
        format!("{}M{}", if s > 0 { "+" } else { "-" }, (plies + 1) / 2)
    } else {
        format!("{:+.2}", s as f32 / 100.0)
    }
}
