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

/// Every army that has art, in display order (some may not be playable yet).
pub const STYLED_ARMIES: [&str; 6] = ["Classic", "Angelic", "Robotic", "Geologic", "Demonic", "Necrotic"];

/// Piece symbols drawn for every army, with display names.
pub const PIECE_SYMBOLS: [(char, &str); 6] =
    [('K', "king"), ('Q', "queen"), ('R', "rook"), ('B', "bishop"), ('N', "knight"), ('P', "pawn")];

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
                fill: "#664812",
                stroke: "#2b1f07",
                accent: "#f6e3a1",
                wing: "#c9a24a",
            },
        }),
        // Robotic identity: brushed steel vs blue steel, cyan lights, squared shapes.
        "Robotic" => Some(ArmyStyle {
            slug: "robotic",
            white: Palette { fill: "#d3dbe4", stroke: "#1b2836", accent: "#2fc4ef", wing: "none" },
            black: Palette { fill: "#35557f", stroke: "#0a1422", accent: "#7fe6ff", wing: "none" },
        }),
        // Geologic identity: pale sandstone vs grey basalt, glowing cracks (golems).
        "Geologic" => Some(ArmyStyle {
            slug: "geologic",
            white: Palette { fill: "#f6d3a6", stroke: "#4a2810", accent: "#f08a2a", wing: "none" },
            black: Palette { fill: "#57534f", stroke: "#141110", accent: "#ff8a3d", wing: "none" },
        }),
        // Demonic identity: pale pink vs deep red, plump bodies, outward-curving horns.
        "Demonic" => Some(ArmyStyle {
            slug: "demonic",
            white: Palette { fill: "#fccfdc", stroke: "#4a0f1c", accent: "#fff1d0", wing: "none" },
            black: Palette { fill: "#99192a", stroke: "#22040a", accent: "#ffcf6b", wing: "none" },
        }),
        // Necrotic identity: pale vs dark green, glowing eyes (`wing` = bone/crown colour).
        "Necrotic" => Some(ArmyStyle {
            slug: "necrotic",
            white: Palette { fill: "#cfe6bb", stroke: "#1c3015", accent: "#4fd01a", wing: "#e3dcae" },
            black: Palette { fill: "#305a2b", stroke: "#0b1709", accent: "#a6ff5c", wing: "#9b9457" },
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
        "robotic" => army!("robotic": 'K', 'Q', 'R', 'B', 'N', 'P'),
        "geologic" => army!("geologic": 'K', 'Q', 'R', 'B', 'N', 'P'),
        "demonic" => army!("demonic": 'K', 'Q', 'R', 'B', 'N', 'P'),
        "necrotic" => army!("necrotic": 'K', 'Q', 'R', 'B', 'N', 'P'),
        _ => None,
    }
}

/// Flat badge icon for an army (menu buttons and the like), by its `Army::name`.
pub fn army_icon_svg(army_name: &str) -> Option<&'static str> {
    let slug = style_for_army(army_name)?.slug;
    macro_rules! icons {
        ($($s:literal),*) => {
            match slug {
                $($s => Some(include_str!(concat!("../../../assets/icons/", $s, ".svg"))),)*
                _ => None,
            }
        };
    }
    icons!("classic", "angelic", "robotic", "geologic", "demonic", "necrotic")
}

/// Rasterised army icon (premultiplied RGBA8, `size`×`size`).
pub fn render_army_icon(army_name: &str, size: u32) -> Option<Vec<u8>> {
    render_rgba(army_icon_svg(army_name)?, size)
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
    fn all_army_icons_render() {
        for army in STYLED_ARMIES {
            let px = render_army_icon(army, 64).expect("renders");
            assert!(px.chunks(4).filter(|p| p[3] > 0).count() > 64 * 64 / 5, "{army} icon is mostly blank");
        }
    }

    #[test]
    fn all_army_pieces_render() {
        for army in STYLED_ARMIES {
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
