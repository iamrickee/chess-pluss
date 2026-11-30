//! Exports every piece of every styled army as PNG sprites, a contact sheet per army,
//! and `all.png`: an overview of every army (two rows each: white side, black side).
//!
//! Usage: `cargo run -p sprites --bin export-sprites --release -- [out_dir] [size]`
//! Defaults: `target/sprites`, 256 px.

use std::path::PathBuf;

use engine::Color;
use resvg::tiny_skia::{IntSize, Paint, Pixmap, PixmapPaint, Rect, Transform};
use sprites::{PIECE_SYMBOLS, STYLED_ARMIES};

const LIGHT: [u8; 3] = [238, 220, 186];
const DARK: [u8; 3] = [176, 136, 98];

/// Draws one cell (board square + optional sprite) at grid position (col, row).
fn draw_cell(sheet: &mut Pixmap, col: u32, row: u32, size: u32, sprite: Option<&Pixmap>) {
    let bg = if (row + col).is_multiple_of(2) { LIGHT } else { DARK };
    let rect = Rect::from_xywh((col * size) as f32, (row * size) as f32, size as f32, size as f32).unwrap();
    let mut paint = Paint::default();
    paint.set_color_rgba8(bg[0], bg[1], bg[2], 255);
    sheet.fill_rect(rect, &paint, Transform::identity(), None);
    if let Some(sprite) = sprite {
        let (x, y) = ((col * size) as i32, (row * size) as i32);
        sheet.draw_pixmap(x, y, sprite.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let out = PathBuf::from(args.next().unwrap_or_else(|| "target/sprites".into()));
    let size: u32 = args.next().and_then(|s| s.parse().ok()).unwrap_or(256);
    let cols = PIECE_SYMBOLS.len() as u32;

    let mut overview = Pixmap::new(cols * size, STYLED_ARMIES.len() as u32 * 2 * size).unwrap();
    for (a, army) in STYLED_ARMIES.iter().enumerate() {
        let style = sprites::style_for_army(army).expect("styled army has a style");
        let dir = out.join(style.slug);
        std::fs::create_dir_all(&dir).expect("create output dir");
        let mut sheet = Pixmap::new(cols * size, 2 * size).unwrap();

        for (row, color) in Color::ALL.into_iter().enumerate() {
            for (col, (symbol, piece_name)) in PIECE_SYMBOLS.iter().enumerate() {
                let sprite = sprites::render_piece(army, *symbol, color, size)
                    .map(|px| Pixmap::from_vec(px, IntSize::from_wh(size, size).unwrap()).unwrap());
                match &sprite {
                    Some(s) => {
                        let file = dir.join(format!("{}_{piece_name}.png", color.name().to_lowercase()));
                        s.save_png(&file).expect("write png");
                    }
                    None => eprintln!("no art for {army} {piece_name}"),
                }
                draw_cell(&mut sheet, col as u32, row as u32, size, sprite.as_ref());
                draw_cell(&mut overview, col as u32, (a * 2 + row) as u32, size, sprite.as_ref());
            }
        }
        let sheet_path = dir.join("sheet.png");
        sheet.save_png(&sheet_path).expect("write sheet");
        println!("wrote {}", sheet_path.display());
    }
    let overview_path = out.join("all.png");
    overview.save_png(&overview_path).expect("write overview");
    println!("wrote {}", overview_path.display());

    // Army icons in a strip on the app's dark background.
    let n = STYLED_ARMIES.len() as u32;
    let mut icons = Pixmap::new(size * n, size).expect("icon strip size");
    icons.fill(resvg::tiny_skia::Color::from_rgba8(36, 36, 42, 255));
    for (i, army) in STYLED_ARMIES.iter().enumerate() {
        let rgba = sprites::render_army_icon(army, size).expect("icon renders");
        let icon = Pixmap::from_vec(rgba, IntSize::from_wh(size, size).unwrap()).unwrap();
        icons.draw_pixmap((i as u32 * size) as i32, 0, icon.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
    }
    let icons_path = out.join("icons.png");
    icons.save_png(&icons_path).expect("write icons");
    println!("wrote {}", icons_path.display());
}
