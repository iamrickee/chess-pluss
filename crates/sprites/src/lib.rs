//! Piece art, independent of any GUI toolkit.
//!
//! Each piece shape is an SVG *template* (`assets/pieces/<army>/<SYMBOL>.svg`) using the
//! placeholders `{{fill}}`, `{{stroke}}` and `{{accent}}`. An [`ArmyStyle`] supplies the
//! colours per side, so one drawing serves both colours and every army shares a common
//! look (same stroke weight, base, proportions) while having its own palette.
//!
//! Frontends either rasterise on demand with [`render_rgba`] or use PNGs exported by the
//! `export-sprites` binary (e.g. for Unity or mobile).

use engine::Color;

/// Colours for one side of one army (any CSS colour string).
#[derive(Clone, Debug)]
pub struct Palette {
    pub fill: &'static str,
    pub stroke: &'static str,
    pub accent: &'static str,
    /// Background detail such as wings (unused by armies whose shapes have none).
    pub wing: &'static str,
}

#[derive(Clone, Debug)]
pub struct ArmyStyle {
    /// Folder name under `assets/pieces/`.
    pub slug: &'static str,
    pub white: Palette,
    pub black: Palette,
}

impl ArmyStyle {
    pub fn palette(&self, color: Color) -> &Palette {
        match color {
            Color::White => &self.white,
            Color::Black => &self.black,
        }
    }
}

const WHITE_FILL: &str = "#f5f2ea";
const WHITE_STROKE: &str = "#26262a";
const BLACK_FILL: &str = "#34343c";
const BLACK_STROKE: &str = "#0e0e10";

/// Style for an army, by its `Army::name`. New armies get an entry here.
pub fn style_for_army(army_name: &str) -> Option<ArmyStyle> {
    match army_name {
        // Traditional identity: white vs black, gold trim.
        "Classic" => Some(ArmyStyle {
            slug: "classic",
            white: Palette {
                fill: WHITE_FILL,
                stroke: WHITE_STROKE,
                accent: "#c9a43a",
                wing: "none",
            },
            black: Palette {
                fill: BLACK_FILL,
                stroke: BLACK_STROKE,
                accent: "#c9a43a",
                wing: "none",
            },
        }),
        // Angelic identity: light gold vs dark gold, slender shapes with wings.
        "Angelic" => Some(ArmyStyle {
            slug: "angelic",
            white: Palette {
                fill: "#f6e3a1",
                stroke: "#5c4714",
                accent: "#fffaf0",
                wing: "#fffdf6",
            },
            black: Palette {
                fill: "#a67a22",
                stroke: "#2b1f07",
                accent: "#f6e3a1",
                wing: "#d9b75e",
            },
        }),
        _ => None,
    }
}

/// Raw template for `(army slug, piece symbol)`. Templates are embedded at compile time.
pub fn template(slug: &str, symbol: char) -> Option<&'static str> {
    macro_rules! army {
        ($dir:literal: $($sym:literal),*) => {
            match symbol.to_ascii_uppercase() {
                $($sym => Some(include_str!(concat!("../../../assets/pieces/", $dir, "/", $sym, ".svg"))),)*
                _ => None,
            }
        };
    }
    match slug {
        "classic" => army!("classic": 'K', 'Q', 'R', 'B', 'N', 'P'),
        "angelic" => army!("angelic": 'K', 'Q', 'R', 'B', 'N', 'P'),
        _ => None,
    }
}

/// Final SVG for a piece with its side's colours applied.
pub fn piece_svg(army_name: &str, symbol: char, color: Color) -> Option<String> {
    let style = style_for_army(army_name)?;
    let p = style.palette(color);
    let t = template(style.slug, symbol)?;
    Some(
        t.replace("{{fill}}", p.fill)
            .replace("{{stroke}}", p.stroke)
            .replace("{{accent}}", p.accent)
            .replace("{{wing}}", p.wing),
    )
}

/// Rasterises an SVG to a `size`×`size` image. Returns **premultiplied** RGBA8 bytes.
pub fn render_rgba(svg: &str, size: u32) -> Option<Vec<u8>> {
    use resvg::{tiny_skia, usvg};
    let tree = usvg::Tree::from_str(svg, &usvg::Options::default()).ok()?;
    let mut pixmap = tiny_skia::Pixmap::new(size, size)?;
    let s = tree.size();
    let scale = size as f32 / s.width().max(s.height());
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    Some(pixmap.take())
}

/// Convenience: look up and rasterise a piece in one step.
pub fn render_piece(army_name: &str, symbol: char, color: Color, size: u32) -> Option<Vec<u8>> {
    render_rgba(&piece_svg(army_name, symbol, color)?, size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_army_pieces_render() {
        for army in engine::variants::ARMY_NAMES {
            for sym in ['K', 'Q', 'R', 'B', 'N', 'P'] {
                for color in Color::ALL {
                    let px = render_piece(army, sym, color, 64).expect("renders");
                    assert_eq!(px.len(), 64 * 64 * 4);
                    assert!(px.chunks(4).any(|p| p[3] > 0), "{army} {sym} is not blank");
                }
            }
        }
    }
}
