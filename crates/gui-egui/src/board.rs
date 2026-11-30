//! Board rendering and input: tap a piece then a square, or drag and drop.

use std::collections::HashMap;

use eframe::egui::{self, Align2, Color32, FontId, Id, LayerId, Order, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use engine::{Color, Move, MoveFlag, Sq};
use session::{Game, PieceView};

pub const LIGHT: Color32 = Color32::from_rgb(238, 220, 186);
pub const DARK: Color32 = Color32::from_rgb(176, 136, 98);
/// Highlight for a piece whose range is being inspected.
const PEEK: Color32 = Color32::from_rgb(220, 110, 60);

/// Textures for piece art, keyed by army, symbol, colour and pixel size.
/// `None` entries remember pieces that have no art, so we don't retry every frame.
#[derive(Default)]
pub struct SpriteCache {
    textures: HashMap<(String, char, Color, u32), Option<egui::TextureHandle>>,
    icons: HashMap<(String, u32), Option<egui::TextureHandle>>,
}

impl SpriteCache {
    /// An army's badge icon at `px` pixels (None for armies without one).
    pub fn icon(&mut self, ctx: &egui::Context, army: &str, px: u32) -> Option<egui::TextureId> {
        self.icons
            .entry((army.to_string(), px))
            .or_insert_with(|| {
                let rgba = sprites::render_army_icon(army, px)?;
                let image = egui::ColorImage::from_rgba_premultiplied([px as usize, px as usize], &rgba);
                Some(ctx.load_texture(format!("icon-{army}-{px}"), image, egui::TextureOptions::LINEAR))
            })
            .as_ref()
            .map(|t| t.id())
    }

    pub fn get(&mut self, ctx: &egui::Context, p: &PieceView, px: u32) -> Option<egui::TextureId> {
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

/// Selection and drag state that lives between frames.
#[derive(Default)]
pub struct BoardUi {
    pub selected: Option<Sq>,
    dragging: Option<Sq>,
    /// A piece whose range is shown (tapped; usually an opponent's).
    peek: Option<Sq>,
}

impl BoardUi {
    pub fn clear(&mut self) {
        self.selected = None;
        self.dragging = None;
        self.peek = None;
    }
}

pub struct BoardOptions {
    /// White at the top.
    pub flipped: bool,
    /// The local player may move pieces now.
    pub interactive: bool,
    pub use_sprites: bool,
    /// Squares to outline (tutorial hints).
    pub marks: Vec<Sq>,
    /// Tapping (or hovering) a piece you can't move shows where it could go.
    pub peek: bool,
}

/// Draws the board in a `size`×`size` square and returns candidate moves when the
/// player completes a move gesture (more than one means a promotion choice).
pub fn show(
    ui: &mut egui::Ui,
    game: &Game,
    state: &mut BoardUi,
    sprites: &mut SpriteCache,
    size: f32,
    opts: &BoardOptions,
) -> Option<Vec<Move>> {
    let view = game.view();
    let (w, h) = (view.width as usize, view.height as usize);
    let cell = (size / w.max(h) as f32).floor().max(8.0);
    let board_size = Vec2::new(cell * w as f32, cell * h as f32);
    let (response, painter) = ui.allocate_painter(board_size, Sense::click_and_drag());
    let origin = response.rect.min;
    let ctx = ui.ctx().clone();
    // Rasterise sprites at the on-screen pixel size, bucketed so resizing doesn't re-render constantly.
    let sprite_px = ((cell * ctx.pixels_per_point()) as u32).div_ceil(32).max(1) * 32;

    let to_screen = |sq: Sq| -> Rect {
        let file = sq as usize % w;
        let rank = sq as usize / w;
        let (col, row) = if opts.flipped { (w - 1 - file, rank) } else { (file, h - 1 - rank) };
        Rect::from_min_size(origin + Vec2::new(col as f32 * cell, row as f32 * cell), Vec2::splat(cell))
    };
    let square_at = |pos: Pos2| -> Option<Sq> {
        let rel = pos - origin;
        if rel.x < 0.0 || rel.y < 0.0 {
            return None;
        }
        let (col, row) = ((rel.x / cell) as usize, (rel.y / cell) as usize);
        if col >= w || row >= h {
            return None;
        }
        let (file, rank) = if opts.flipped { (w - 1 - col, row) } else { (col, h - 1 - row) };
        Some((rank * w + file) as Sq)
    };

    if !opts.interactive {
        state.selected = None;
        state.dragging = None;
    }
    let us = game.side_to_move();
    let own_piece = |sq: Sq| view.squares[sq as usize].as_ref().is_some_and(|p| p.color == us);
    // Pieces the player can't move right now can be inspected instead.
    let peekable = |sq: Sq| opts.peek && view.squares[sq as usize].is_some() && !(opts.interactive && own_piece(sq));

    // ---- input
    let mut result = None;
    if opts.interactive
        && response.drag_started()
        && let Some(sq) = ctx.input(|i| i.pointer.press_origin()).and_then(square_at)
        && own_piece(sq)
    {
        state.selected = Some(sq);
        state.dragging = Some(sq);
        state.peek = None;
    }
    if response.drag_stopped()
        && let Some(from) = state.dragging.take()
    {
        let to = ctx.input(|i| i.pointer.latest_pos()).and_then(square_at);
        if let Some(to) = to
            && to != from
        {
            let candidates = game.moves_between(from, to);
            if !candidates.is_empty() {
                result = Some(candidates);
            }
        }
    } else if response.clicked()
        && let Some(sq) = response.interact_pointer_pos().and_then(square_at)
    {
        if let Some(from) = state.selected
            && from != sq
        {
            let candidates = game.moves_between(from, sq);
            if !candidates.is_empty() {
                result = Some(candidates);
            }
        }
        if result.is_none() {
            if opts.interactive && own_piece(sq) {
                state.selected = (state.selected != Some(sq)).then_some(sq);
                state.peek = None;
            } else {
                // Tap an opponent's piece to see its range; tap it again (or elsewhere) to hide it.
                state.selected = None;
                state.peek = (peekable(sq) && state.peek != Some(sq)).then_some(sq);
            }
        }
    }
    if state.peek.is_some_and(|sq| !peekable(sq)) {
        state.peek = None;
    }
    // With a mouse, hovering shows the range too.
    let hover_peek = (state.selected.is_none() && state.dragging.is_none() && !ctx.input(|i| i.any_touches()))
        .then(|| response.hover_pos().and_then(square_at))
        .flatten()
        .filter(|&sq| peekable(sq));
    let peek = hover_peek.or(state.peek);

    // ---- drawing
    let target_of = |m: &Move| match m.flag {
        MoveFlag::Castle { rook_from } => rook_from,
        _ => m.to,
    };
    let targets: Vec<Sq> = state.selected.map(|s| game.legal_moves_from(s).iter().map(target_of).collect()).unwrap_or_default();
    let peek_targets: Vec<Sq> = peek.map(|s| game.reach(s).iter().map(target_of).collect()).unwrap_or_default();
    let hovered = state.dragging.and(ctx.input(|i| i.pointer.latest_pos())).and_then(square_at);

    for sq in 0..(w * h) as Sq {
        let rect = to_screen(sq);
        let file = sq as usize % w;
        let rank = sq as usize / w;
        let light = (file + rank) % 2 == 1;
        let base = if light { LIGHT } else { DARK };
        let mut fill = base;
        if let Some(m) = view.last_move
            && (m.from == sq || m.to == sq)
        {
            fill = blend(fill, Color32::from_rgb(220, 210, 80), 0.45);
        }
        if state.selected == Some(sq) {
            fill = blend(fill, Color32::from_rgb(90, 160, 230), 0.55);
        }
        if peek == Some(sq) {
            fill = blend(fill, PEEK, 0.45);
        }
        if view.checked.contains(&sq) {
            fill = blend(fill, Color32::from_rgb(230, 60, 60), 0.6);
        }
        painter.rect_filled(rect, 0.0, fill);
        if opts.marks.contains(&sq) {
            painter.rect_stroke(rect.shrink(cell * 0.04), 0.0, Stroke::new(cell * 0.07, Color32::from_rgb(214, 170, 90)), StrokeKind::Inside);
        }
        if hovered == Some(sq) && targets.contains(&sq) {
            painter.rect_stroke(rect.shrink(cell * 0.03), 0.0, Stroke::new(cell * 0.06, Color32::from_white_alpha(200)), StrokeKind::Inside);
        }

        if let Some(p) = &view.squares[sq as usize]
            && state.dragging != Some(sq)
        {
            draw_piece(&painter, &ctx, sprites, p, rect, sprite_px, opts.use_sprites);
        }
        if peek_targets.contains(&sq) {
            let c = Color32::from_rgba_unmultiplied(200, 70, 40, 150);
            if view.squares[sq as usize].is_some() {
                painter.circle_stroke(rect.center(), cell * 0.46, Stroke::new(cell * 0.05, c));
            } else {
                painter.circle_filled(rect.center(), cell * 0.13, c);
            }
        }
        if targets.contains(&sq) {
            let c = Color32::from_rgba_unmultiplied(30, 90, 30, 140);
            if view.squares[sq as usize].is_some() {
                painter.circle_stroke(rect.center(), cell * 0.46, Stroke::new(cell * 0.06, c));
            } else {
                painter.circle_filled(rect.center(), cell * 0.15, c);
            }
        }

        // Coordinates inside the edge squares (saves space on phones).
        let ink = if light { DARK } else { LIGHT };
        let font = FontId::proportional((cell * 0.2).clamp(8.0, 14.0));
        let bottom_row = if opts.flipped { h - 1 } else { 0 };
        let left_col = if opts.flipped { w - 1 } else { 0 };
        if rank == bottom_row {
            let pos = rect.right_bottom() + Vec2::new(-cell * 0.06, -cell * 0.03);
            painter.text(pos, Align2::RIGHT_BOTTOM, (b'a' + file as u8) as char, font.clone(), ink);
        }
        if file == left_col {
            let pos = rect.left_top() + Vec2::new(cell * 0.06, cell * 0.03);
            painter.text(pos, Align2::LEFT_TOP, (rank + 1).to_string(), font, ink);
        }
    }

    // The dragged piece follows the finger, drawn above everything else.
    if let Some(from) = state.dragging
        && let Some(p) = &view.squares[from as usize]
        && let Some(pos) = ctx.input(|i| i.pointer.latest_pos())
    {
        let top = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::unique("dragged-piece")));
        // Lift it a little above the finger on touch screens so it stays visible.
        let lift = if ctx.input(|i| i.any_touches()) { cell * 0.6 } else { 0.0 };
        let rect = Rect::from_center_size(pos - Vec2::new(0.0, lift), Vec2::splat(cell * 1.15));
        draw_piece(&top, &ctx, sprites, p, rect, sprite_px, opts.use_sprites);
        ctx.request_repaint();
    }
    result
}

pub fn draw_piece(
    painter: &egui::Painter,
    ctx: &egui::Context,
    sprites: &mut SpriteCache,
    p: &PieceView,
    rect: Rect,
    px: u32,
    use_sprites: bool,
) {
    let sprite = if use_sprites { sprites.get(ctx, p, px) } else { None };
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
        None => draw_token(painter, rect, if p.upside_down { '↓' } else { p.symbol }, p.color, p.royal),
    }
}

/// Generic piece token: works for any piece type, including ones without art.
fn draw_token(painter: &egui::Painter, rect: Rect, symbol: char, color: Color, royal: bool) {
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

fn blend(a: Color32, b: Color32, t: f32) -> Color32 {
    let mix = |x: u8, y: u8| (x as f32 * (1.0 - t) + y as f32 * t) as u8;
    Color32::from_rgb(mix(a.r(), b.r()), mix(a.g(), b.g()), mix(a.b(), b.b()))
}
