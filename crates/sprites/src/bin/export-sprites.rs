//! Exports every piece of every known army as PNG sprites plus a contact sheet.
//!
//! Usage: `cargo run -p sprites --bin export-sprites --release -- [out_dir] [size]`
//! Defaults: `target/sprites`, 256 px.

use std::path::PathBuf;

use engine::Color;
use resvg::tiny_skia::{IntSize, Pixmap, PixmapPaint, Transform};

fn main() {
    let mut args = std::env::args().skip(1);
    let out = PathBuf::from(args.next().unwrap_or_else(|| "target/sprites".into()));
    let size: u32 = args.next().and_then(|s| s.parse().ok()).unwrap_or(256);

    let armies = engine::variants::all_armies();
    for army in &armies {
        let Some(style) = sprites::style_for_army(&army.name) else {
            eprintln!("no style for army '{}', skipping", army.name);
            continue;
        };
        let dir = out.join(style.slug);
        std::fs::create_dir_all(&dir).expect("create output dir");

        // Contact sheet: one row per colour, on alternating board squares.
        let cols = army.pieces.len() as u32;
        let mut sheet = Pixmap::new(cols * size, 2 * size).unwrap();
        for (row, color) in Color::ALL.into_iter().enumerate() {
            for (col, piece) in army.pieces.iter().enumerate() {
                let light = (row + col) % 2 == 0;
                let bg = if light {
                    [238, 220, 186]
                } else {
                    [176, 136, 98]
                };
                let rect = resvg::tiny_skia::Rect::from_xywh(
                    (col as u32 * size) as f32,
                    (row as u32 * size) as f32,
                    size as f32,
                    size as f32,
                )
                .unwrap();
                let mut paint = resvg::tiny_skia::Paint::default();
                paint.set_color_rgba8(bg[0], bg[1], bg[2], 255);
                sheet.fill_rect(rect, &paint, Transform::identity(), None);

                let Some(px) = sprites::render_piece(&army.name, piece.symbol, color, size) else {
                    eprintln!("no art for {} {}", army.name, piece.name);
                    continue;
                };
                let sprite = Pixmap::from_vec(px, IntSize::from_wh(size, size).unwrap()).unwrap();
                let file = dir.join(format!(
                    "{}_{}.png",
                    color.name().to_lowercase(),
                    piece.name.to_lowercase()
                ));
                sprite.save_png(&file).expect("write png");
                sheet.draw_pixmap(
                    (col as u32 * size) as i32,
                    (row as u32 * size) as i32,
                    sprite.as_ref(),
                    &PixmapPaint::default(),
                    Transform::identity(),
                    None,
                );
            }
        }
        let sheet_path = dir.join("sheet.png");
        sheet.save_png(&sheet_path).expect("write sheet");
        println!("wrote {}", sheet_path.display());
    }
}
