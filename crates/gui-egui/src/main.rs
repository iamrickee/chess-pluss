//! Minimal 2D test frontend. Everything it knows about the game comes from the
//! `session` crate's `Game` API, so other frontends (3D, mobile, web) work the same way.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use engine::{Color, DrawReason, GameOutcome, Move, MoveFlag, Ruleset, Sq, WinReason};
use session::{BoardView, Game, GameEvent, PieceView, PlayerKind, MAX_LEVEL};

#[cfg(target_arch = "wasm32")]
mod web_worker;

#[cfg(not(target_arch = "wasm32"))]
fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Chess Pluss — test board")
            .with_inner_size([1000.0, 720.0]),
        ..Default::default()
    };
    eframe::run_native("chess-pluss", options, Box::new(|_cc| Ok(Box::new(App::new()))))
}

/// Web entry point: attaches to the `<canvas id="board_canvas">` in index.html.
#[cfg(target_arch = "wasm32")]
fn main() {
    use wasm_bindgen::JsCast;

    let web_options = eframe::WebOptions { renderer: eframe::Renderer::Glow, ..Default::default() };
    wasm_bindgen_futures::spawn_local(async {
        let canvas = web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.get_element_by_id("board_canvas"))
            .and_then(|e| e.dyn_into::<web_sys::HtmlCanvasElement>().ok())
            .expect("index.html must contain <canvas id=\"board_canvas\">");
        eframe::WebRunner::new()
            .start(canvas, web_options, Box::new(|_cc| Ok(Box::new(App::new()))))
            .await
            .expect("failed to start eframe");
    });
}

#[derive(Copy, Clone, PartialEq, Eq)]
enum VariantChoice {
    Standard,
    Chess960Random,
    Chess960Index,
}

struct App {
    game: Game,
    variant: VariantChoice,
    index960: u16,
    /// Army names for White and Black (see `engine::variants::ARMY_NAMES`).
    armies: [&'static str; 2],
    players: [PlayerKind; 2],
    selected: Option<Sq>,
    promotion_choices: Vec<Move>,
    flipped: bool,
    fen_input: String,
    message: String,
    use_sprites: bool,
    use_book: bool,
    sprites: SpriteCache,
    #[cfg(target_arch = "wasm32")]
    cpu_backend: web_worker::WorkerBackend,
}

/// Textures for piece art, keyed by army, symbol, colour and pixel size.
/// `None` entries remember pieces that have no art, so we don't retry every frame.
#[derive(Default)]
struct SpriteCache {
    textures: HashMap<(String, char, Color, u32), Option<egui::TextureHandle>>,
}

impl SpriteCache {
    fn get(&mut self, ctx: &egui::Context, p: &PieceView, px: u32) -> Option<egui::TextureId> {
        let key = (p.army.clone(), p.symbol, p.color, px);
        self.textures
            .entry(key)
            .or_insert_with(|| {
                let rgba = sprites::render_piece(&p.army, p.symbol, p.color, px)?;
                let image = egui::ColorImage::from_rgba_premultiplied([px as usize, px as usize], &rgba);
                let name = format!("{}-{}-{:?}-{px}", p.army, p.symbol, p.color);
                Some(ctx.load_texture(name, image, egui::TextureOptions::LINEAR))
            })
            .as_ref()
            .map(|t| t.id())
    }
}

impl App {
    fn new() -> Self {
        let players = [PlayerKind::Human, PlayerKind::Cpu { level: 3 }];
        let rules = engine::variants::standard();
        let mut app = App {
            fen_input: String::new(),
            game: Game::new(&rules, players),
            variant: VariantChoice::Standard,
            index960: 518,
            armies: ["Classic", "Classic"],
            players,
            selected: None,
            promotion_choices: Vec::new(),
            flipped: false,
            message: String::new(),
            use_sprites: true,
            use_book: true,
            sprites: SpriteCache::default(),
            #[cfg(target_arch = "wasm32")]
            cpu_backend: web_worker::WorkerBackend::default(),
        };
        app.game = app.prepare(Game::new(&rules, players));
        app.fen_input = app.game.fen();
        app
    }

    /// Platform setup for every new game (in the browser: run the CPU in a Web Worker).
    #[allow(unused_mut)]
    fn prepare(&self, mut game: Game) -> Game {
        game.set_use_book(self.use_book);
        #[cfg(target_arch = "wasm32")]
        game.set_cpu_backend(Box::new(self.cpu_backend.clone()));
        game
    }

    fn make_rules(&mut self) -> Arc<Ruleset> {
        use engine::variants::Setup;
        let setup = match self.variant {
            VariantChoice::Standard => Setup::Standard,
            VariantChoice::Chess960Random => {
                let nanos = web_time::SystemTime::now()
                    .duration_since(web_time::UNIX_EPOCH)
                    .map_or(0, |d| d.subsec_nanos());
                self.index960 = (nanos % 960) as u16;
                Setup::Chess960(self.index960)
            }
            VariantChoice::Chess960Index => Setup::Chess960(self.index960),
        };
        engine::variants::matchup_by_name(self.armies[0], self.armies[1], setup)
            .expect("armies from ARMY_NAMES always build")
    }

    fn new_game(&mut self) {
        let rules = self.make_rules();
        self.game = self.prepare(Game::new(&rules, self.players));
        self.after_reset();
    }

    fn load_fen(&mut self) {
        let rules = Arc::clone(self.game.rules());
        match Game::from_fen(&rules, self.fen_input.trim(), self.players) {
            Ok(g) => {
                self.game = self.prepare(g);
                self.after_reset();
            }
            Err(e) => self.message = format!("FEN error: {e}"),
        }
    }

    fn after_reset(&mut self) {
        self.selected = None;
        self.promotion_choices.clear();
        self.fen_input = self.game.fen();
        self.message.clear();
    }

    fn handle_events(&mut self, events: Vec<GameEvent>) {
        for e in events {
            match e {
                GameEvent::MovePlayed(rec) => {
                    self.fen_input = self.game.fen();
                    if rec.cpu.as_ref().is_some_and(|i| i.from_book) {
                        self.message = format!("CPU: {}  (opening book)", rec.notation);
                    } else if let Some(info) = rec.cpu {
                        self.message = format!(
                            "CPU: {}  (depth {}, eval {}, {} nodes, {:.2}s)",
                            rec.notation,
                            info.depth,
                            format_score(info.score),
                            info.nodes,
                            info.elapsed.as_secs_f32()
                        );
                    }
                }
                GameEvent::CpuError(e) => self.message = format!("CPU error: {e}"),
                GameEvent::CpuThinking(_) | GameEvent::GameOver(_) => {}
            }
        }
    }

    fn try_play(&mut self, m: Move) {
        match self.game.play(m) {
            Ok(events) => self.handle_events(events),
            Err(e) => self.message = format!("{e:?}"),
        }
        self.selected = None;
        self.promotion_choices.clear();
    }

    fn on_square_clicked(&mut self, sq: Sq) {
        if !self.game.is_human_turn() || !self.promotion_choices.is_empty() {
            return;
        }
        let us = self.game.side_to_move();
        if let Some(from) = self.selected {
            let candidates = self.game.moves_between(from, sq);
            match candidates.len() {
                0 => {}
                1 => return self.try_play(candidates[0]),
                _ => {
                    self.promotion_choices = candidates;
                    return;
                }
            }
        }
        // (Re)select one of our own pieces, or clear the selection.
        let own = self.game.view().squares[sq as usize].as_ref().is_some_and(|p| p.color == us);
        self.selected = (own && self.selected != Some(sq)).then_some(sq);
    }

    // ------------------------------------------------------------------ UI

    fn side_panel(&mut self, ui: &mut egui::Ui) {
        ui.heading("Chess Pluss");
        ui.add_space(6.0);

        ui.label("Setup");
        egui::ComboBox::from_id_salt("variant")
            .selected_text(match self.variant {
                VariantChoice::Standard => "Standard",
                VariantChoice::Chess960Random => "Chess960 (random)",
                VariantChoice::Chess960Index => "Chess960 (by number)",
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut self.variant, VariantChoice::Standard, "Standard");
                ui.selectable_value(&mut self.variant, VariantChoice::Chess960Random, "Chess960 (random)");
                ui.selectable_value(&mut self.variant, VariantChoice::Chess960Index, "Chess960 (by number)");
            });
        if self.variant == VariantChoice::Chess960Index {
            ui.add(egui::DragValue::new(&mut self.index960).range(0..=959).prefix("#"));
        }

        let mut army_changed = false;
        for color in Color::ALL {
            ui.label(color.name());
            let i = color.index();
            let army_before = self.armies[i];
            egui::ComboBox::from_id_salt(("army", i))
                .selected_text(format!("{} army", self.armies[i]))
                .show_ui(ui, |ui| {
                    for name in engine::variants::ARMY_NAMES {
                        let label = if engine::variants::is_placeholder(name) {
                            format!("{name} (art preview)")
                        } else {
                            name.to_string()
                        };
                        ui.selectable_value(&mut self.armies[i], name, label);
                    }
                });
            army_changed |= self.armies[i] != army_before;
            let before = self.players[i];
            egui::ComboBox::from_id_salt(("player", i))
                .selected_text(player_label(self.players[i]))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.players[i], PlayerKind::Human, "Human");
                    for level in 1..=MAX_LEVEL {
                        let kind = PlayerKind::Cpu { level };
                        ui.selectable_value(&mut self.players[i], kind, player_label(kind));
                    }
                });
            if self.players[i] != before {
                self.game.set_player(color, self.players[i]);
            }
        }
        if army_changed {
            self.new_game(); // a different army means a different game
        }

        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            if ui.button("New game").clicked() {
                self.new_game();
            }
            if ui.button("Undo").clicked() {
                self.game.undo();
                self.after_reset();
            }
            if ui.button("Flip").clicked() {
                self.flipped = !self.flipped;
            }
            ui.checkbox(&mut self.use_sprites, "Piece art");
            if ui.checkbox(&mut self.use_book, "Opening book").changed() {
                self.game.set_use_book(self.use_book);
            }
            let paused = self.game.paused();
            if ui.button(if paused { "Resume CPU" } else { "Pause CPU" }).clicked() {
                self.game.set_paused(!paused);
            }
        });
        if self.game.can_turn_king() {
            let mut armed = self.game.king_armed();
            if ui.toggle_value(&mut armed, "Turn king over (move twice)").changed() {
                self.game.turn_king(armed);
                self.selected = None;
            }
        }

        ui.separator();
        ui.label(egui::RichText::new(self.status_text()).strong());
        if !self.message.is_empty() {
            ui.label(&self.message);
        }

        ui.separator();
        ui.label("FEN");
        ui.add(egui::TextEdit::multiline(&mut self.fen_input).desired_rows(2).desired_width(f32::INFINITY));
        if ui.button("Load FEN").clicked() {
            self.load_fen();
        }

        ui.separator();
        ui.label("Moves");
        egui::ScrollArea::vertical().stick_to_bottom(true).show(ui, |ui| {
            let log = self.game.log();
            for (i, pair) in log.chunks(2).enumerate() {
                let white = &pair[0].notation;
                let black = pair.get(1).map_or("", |r| r.notation.as_str());
                ui.monospace(format!("{:>3}. {:<10} {}", i + 1, white, black));
            }
        });
    }

    fn status_text(&self) -> String {
        if let Some(o) = self.game.outcome() {
            return match o {
                GameOutcome::Win { winner, reason: WinReason::Checkmate } => {
                    format!("Checkmate — {} wins", winner.name())
                }
                GameOutcome::Draw(r) => format!(
                    "Draw — {}",
                    match r {
                        DrawReason::Stalemate => "stalemate",
                        DrawReason::FiftyMove => "fifty-move rule",
                        DrawReason::Repetition => "threefold repetition",
                        DrawReason::BareRoyals => "insufficient material",
                    }
                ),
            };
        }
        let side = self.game.side_to_move().name();
        let check = if self.game.view().checked.is_empty() { "" } else { " (check)" };
        let which = if self.game.in_double_move() {
            " (second move)"
        } else if self.game.king_armed() {
            " (king turned: first of two moves)"
        } else {
            ""
        };
        if self.game.cpu_thinking() {
            format!("{side} (CPU) is thinking…{which}{check}")
        } else {
            format!("{side} to move{which}{check}")
        }
    }

    fn board(&mut self, ui: &mut egui::Ui) {
        let view = self.game.view();
        let (w, h) = (view.width as f32, view.height as f32);
        let avail = ui.available_size();
        let cell = ((avail.x - 30.0) / w).min((avail.y - 30.0) / h).max(10.0);
        let (response, painter) = ui.allocate_painter(Vec2::new(cell * w + 30.0, cell * h + 30.0), Sense::click());
        let origin = response.rect.min + Vec2::new(24.0, 6.0);
        // Rasterise sprites at the on-screen pixel size, bucketed to avoid re-rendering on every resize step.
        let sprite_px = ((cell * ui.ctx().pixels_per_point()) as u32).div_ceil(32).max(1) * 32;
        let flipped = self.flipped;

        let to_screen = |sq: Sq| -> Rect {
            let file = sq % view.width as Sq;
            let rank = sq / view.width as Sq;
            let (col, row) = if flipped {
                (view.width as Sq - 1 - file, rank)
            } else {
                (file, view.height as Sq - 1 - rank)
            };
            Rect::from_min_size(origin + Vec2::new(col as f32 * cell, row as f32 * cell), Vec2::splat(cell))
        };

        let selected_targets: Vec<Sq> = self
            .selected
            .map(|s| {
                self.game
                    .legal_moves_from(s)
                    .iter()
                    .map(|m| match m.flag {
                        MoveFlag::Castle { rook_from } => rook_from,
                        _ => m.to,
                    })
                    .collect()
            })
            .unwrap_or_default();

        for sq in 0..(view.width as Sq * view.height as Sq) {
            let rect = to_screen(sq);
            let file = sq % view.width as Sq;
            let rank = sq / view.width as Sq;
            let light = (file + rank) % 2 == 1;
            let mut fill = if light { Color32::from_rgb(238, 220, 186) } else { Color32::from_rgb(176, 136, 98) };
            if let Some(m) = view.last_move
                && (m.from == sq || m.to == sq)
            {
                fill = blend(fill, Color32::from_rgb(220, 210, 80), 0.45);
            }
            if self.selected == Some(sq) {
                fill = blend(fill, Color32::from_rgb(90, 160, 230), 0.55);
            }
            if view.checked.contains(&sq) {
                fill = blend(fill, Color32::from_rgb(230, 60, 60), 0.6);
            }
            painter.rect_filled(rect, 0.0, fill);

            if let Some(p) = &view.squares[sq as usize] {
                let sprite = if self.use_sprites { self.sprites.get(ui.ctx(), p, sprite_px) } else { None };
                match sprite {
                    Some(tex) => {
                        // Upside down = UVs flipped both ways (a 180° turn).
                        let uv = if p.upside_down {
                            Rect::from_min_max(Pos2::new(1.0, 1.0), Pos2::ZERO)
                        } else {
                            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0))
                        };
                        painter.image(tex, rect, uv, Color32::WHITE);
                    }
                    // Pieces without art fall back to a lettered token.
                    None => draw_piece(&painter, rect, if p.upside_down { '↓' } else { p.symbol }, p.color, p.royal),
                }
            }
            if selected_targets.contains(&sq) {
                let r = if view.squares[sq as usize].is_some() { cell * 0.46 } else { cell * 0.14 };
                let c = Color32::from_rgba_unmultiplied(30, 90, 30, 140);
                if view.squares[sq as usize].is_some() {
                    painter.circle_stroke(rect.center(), r, Stroke::new(cell * 0.06, c));
                } else {
                    painter.circle_filled(rect.center(), r, c);
                }
            }
        }
        draw_coordinates(&painter, &view, self.flipped, origin, cell);

        if response.clicked()
            && let Some(pos) = response.interact_pointer_pos()
            && let Some(sq) = (0..(view.width as Sq * view.height as Sq)).find(|&s| to_screen(s).contains(pos))
        {
            self.on_square_clicked(sq);
        }

        // Promotion picker.
        if !self.promotion_choices.is_empty() {
            let mut chosen = None;
            let mut cancel = false;
            egui::Window::new("Promote to")
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ui.ctx(), |ui| {
                    ui.horizontal(|ui| {
                        for &m in &self.promotion_choices {
                            if let MoveFlag::Promotion(k) = m.flag {
                                let name = &self.game.rules().piece(k).def.name;
                                if ui.button(name).clicked() {
                                    chosen = Some(m);
                                }
                            }
                        }
                        if ui.button("Cancel").clicked() {
                            cancel = true;
                        }
                    });
                });
            if let Some(m) = chosen {
                self.try_play(m);
            } else if cancel {
                self.promotion_choices.clear();
                self.selected = None;
            }
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let events = self.game.update();
        self.handle_events(events);
        if self.game.cpu_thinking() {
            ui.ctx().request_repaint_after(Duration::from_millis(30));
        }
        egui::Panel::left("controls").default_size(280.0).resizable(true).show(ui, |ui| self.side_panel(ui));
        egui::CentralPanel::default_margins().show(ui, |ui| self.board(ui));
    }
}

fn player_label(p: PlayerKind) -> String {
    match p {
        PlayerKind::Human => "Human".into(),
        PlayerKind::Cpu { level } => format!("CPU level {level}"),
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

fn blend(a: Color32, b: Color32, t: f32) -> Color32 {
    let mix = |x: u8, y: u8| (x as f32 * (1.0 - t) + y as f32 * t) as u8;
    Color32::from_rgb(mix(a.r(), b.r()), mix(a.g(), b.g()), mix(a.b(), b.b()))
}

/// Generic piece token: works for any piece type, including ones you invent.
fn draw_piece(painter: &egui::Painter, rect: Rect, symbol: char, color: Color, royal: bool) {
    let c = rect.center();
    let r = rect.width() * 0.38;
    let (fill, ink) = match color {
        Color::White => (Color32::from_rgb(250, 250, 245), Color32::from_rgb(30, 30, 30)),
        Color::Black => (Color32::from_rgb(35, 35, 40), Color32::from_rgb(240, 240, 235)),
    };
    painter.circle_filled(c + Vec2::new(0.0, r * 0.08), r, Color32::from_black_alpha(60));
    painter.circle_filled(c, r, fill);
    painter.circle_stroke(c, r, Stroke::new(1.5, Color32::from_gray(20)));
    if royal {
        painter.circle_stroke(c, r * 0.82, Stroke::new(1.5, Color32::from_rgb(200, 160, 40)));
    }
    painter.text(c, Align2::CENTER_CENTER, symbol, FontId::proportional(r * 1.15), ink);
}

fn draw_coordinates(painter: &egui::Painter, view: &BoardView, flipped: bool, origin: Pos2, cell: f32) {
    let ink = Color32::from_gray(150);
    let font = FontId::proportional(13.0);
    for f in 0..view.width {
        let col = if flipped { view.width - 1 - f } else { f };
        let pos = origin + Vec2::new((col as f32 + 0.5) * cell, view.height as f32 * cell + 10.0);
        painter.text(pos, Align2::CENTER_CENTER, (b'a' + f) as char, font.clone(), ink);
    }
    for r in 0..view.height {
        let row = if flipped { r } else { view.height - 1 - r };
        let pos = origin + Vec2::new(-12.0, (row as f32 + 0.5) * cell);
        painter.text(pos, Align2::CENTER_CENTER, (r + 1).to_string(), font.clone(), ink);
    }
    let board = Rect::from_min_size(origin, Vec2::new(view.width as f32 * cell, view.height as f32 * cell));
    painter.rect_stroke(board, 0.0, Stroke::new(1.0, Color32::from_gray(80)), StrokeKind::Outside);
}
