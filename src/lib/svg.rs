//! Drawings as SVG on a fixed character grid, styled like a terminal window, and as PNG.
//!
//! Block elements become rectangles and box drawing becomes strokes, so bars have no
//! seams and borders join across rows in any font.

use std::fmt::Write as _;

use anyhow::{Context as _, Result};
use ratatui_core::style::{Color, Modifier};
use resvg::{tiny_skia, usvg};
use unicode_width::UnicodeWidthStr;

use crate::canvas::Canvas;

const FONT: f64 = 14.0;
const CELL_W: f64 = FONT * 0.6;
const CELL_H: f64 = FONT * 1.35;
const PAD_X: f64 = 18.0;
const PAD_TOP: f64 = 16.0;
const PAD_BOTTOM: f64 = 16.0;
const DIM: &str = r#" opacity="0.55""#;

const BG: &str = "#1d1f24";
const FG: &str = "#c9d1d9";
const BASIC: [&str; 16] = [
    "#2d3139", "#ff6b6b", "#4fd18b", "#f2c14e", "#58a6ff", "#d2a8ff", "#56d4dd", "#c9d1d9",
    "#6e7681", "#ff8787", "#7ee2a8", "#f7d87c", "#79c0ff", "#e2c5ff", "#7ee7ee", "#f0f6fc",
];
const FONTS: &str = "'FiraCode Nerd Font Mono', 'Fira Code', 'JetBrains Mono', SFMono-Regular, Menlo, Consolas, monospace";

#[derive(Clone, PartialEq)]
struct Look {
    fg: String,
    bg: Option<String>,
    bold: bool,
    dim: bool,
}

/// One column of a row; the column a wide symbol covers has an empty symbol.
struct Cell {
    symbol: String,
    width: usize,
    look: Look,
}

/// The (bottom, top) fractions of the cell a block element fills.
fn block(symbol: &str) -> Option<(f64, f64)> {
    let mut chars = symbol.chars();
    let (Some(c), None) = (chars.next(), chars.next()) else {
        return None;
    };
    match c {
        '▁'..='█' => Some((0.0, f64::from(u32::from(c) - 0x2580) / 8.0)),
        '▀' => Some((0.5, 1.0)),
        _ => None,
    }
}

/// Box drawing as (left, right, up, down) arms, a stroke width and a dash pattern.
fn line(symbol: &str) -> Option<([bool; 4], f64, Option<&'static str>)> {
    let (arms, stroke, dash) = match symbol {
        "─" => ("1100", 1.0, None),
        "━" => ("1100", 3.0, None),
        "│" => ("0011", 1.0, None),
        "┴" => ("1110", 1.0, None),
        "├" => ("0111", 1.0, None),
        "┤" => ("1011", 1.0, None),
        "╭" => ("0101", 1.0, None),
        "╮" => ("1001", 1.0, None),
        "╰" => ("0110", 1.0, None),
        "╯" => ("1010", 1.0, None),
        "┄" => ("1100", 1.0, Some("2 2")),
        "┈" => ("1100", 1.0, Some("1 2")),
        "┊" => ("0011", 1.0, Some("1 2")),
        "╌" => ("1100", 1.0, Some("3 2")),
        _ => return None,
    };
    let mut on = [false; 4];
    for (arm, bit) in on.iter_mut().zip(arms.bytes()) {
        *arm = bit == b'1';
    }
    Some((on, stroke, dash))
}

/// Symbols that monospace fonts often lack, drawn as shapes in the cell at (`x0`, `top`).
fn shape(symbol: &str, x0: f64, top: f64) -> Option<String> {
    let (w, h) = (CELL_W, CELL_H);
    let (cx, cy) = (x0 + w / 2.0, top + h * 0.55);
    let r = FONT * 0.26;
    let polygon = |points: &[(f64, f64)], filled: bool| {
        let points: Vec<String> = points
            .iter()
            .map(|(px, py)| format!("{px:.2},{py:.2}"))
            .collect();
        let paint = if filled {
            "fill=\"currentColor\""
        } else {
            "fill=\"none\" stroke=\"currentColor\" stroke-linejoin=\"round\""
        };
        format!(r#"<polygon points="{}" {paint}/>"#, points.join(" "))
    };
    let pie = |wedge: &str| {
        format!(
            r#"<circle cx="{cx:.2}" cy="{cy:.2}" r="{r:.2}" fill="none" stroke="currentColor"/>{wedge}"#
        )
    };
    let (y1, y2) = (cy - h * 0.2, cy + h * 0.2);
    let bar = [
        (x0 + 0.35 * w, y1),
        (x0 + 0.95 * w, y1),
        (x0 + 0.65 * w, y2),
        (x0 + 0.05 * w, y2),
    ];
    Some(match symbol {
        "○" => pie(""),
        "●" => format!(
            r#"<circle cx="{cx:.2}" cy="{cy:.2}" r="{:.2}" fill="currentColor"/>"#,
            r + 0.5
        ),
        "◔" => pie(&format!(
            r#"<path d="M{cx:.2} {cy:.2}V{:.2}A{r:.2} {r:.2} 0 0 1 {:.2} {cy:.2}Z" fill="currentColor"/>"#,
            cy - r,
            cx + r
        )),
        "◑" => pie(&format!(
            r#"<path d="M{cx:.2} {:.2}A{r:.2} {r:.2} 0 0 1 {cx:.2} {:.2}Z" fill="currentColor"/>"#,
            cy - r,
            cy + r
        )),
        "◕" => pie(&format!(
            r#"<path d="M{cx:.2} {cy:.2}V{:.2}A{r:.2} {r:.2} 0 1 1 {:.2} {cy:.2}Z" fill="currentColor"/>"#,
            cy - r,
            cx - r
        )),
        "▰" => polygon(&bar, true),
        "▱" => polygon(&bar, false),
        "▾" => polygon(
            &[
                (cx - 0.3 * w, cy - 0.12 * h),
                (cx + 0.3 * w, cy - 0.12 * h),
                (cx, cy + 0.12 * h),
            ],
            true,
        ),
        "◁" => polygon(
            &[
                (x0 + 0.15 * w, cy),
                (x0 + 0.85 * w, cy - 0.22 * h),
                (x0 + 0.85 * w, cy + 0.22 * h),
            ],
            false,
        ),
        "✓" => format!(
            r#"<path d="M{:.2} {:.2}L{:.2} {:.2}L{:.2} {:.2}" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/>"#,
            x0 + 0.12 * w,
            cy,
            x0 + 0.4 * w,
            cy + 0.2 * h,
            x0 + 0.9 * w,
            cy - 0.26 * h
        ),
        "⋯" => {
            let mut dots = String::new();
            for f in [0.2, 0.5, 0.8] {
                let _ = write!(
                    dots,
                    r#"<circle cx="{:.2}" cy="{cy:.2}" r="0.9" fill="currentColor"/>"#,
                    x0 + f * w
                );
            }
            dots
        }
        _ => return None,
    })
}

fn xterm(n: u8) -> String {
    match n {
        0..16 => BASIC[usize::from(n)].to_string(),
        16..232 => {
            let steps = [0, 95, 135, 175, 215, 255];
            let n = usize::from(n - 16);
            format!(
                "#{:02x}{:02x}{:02x}",
                steps[n / 36],
                steps[(n / 6) % 6],
                steps[n % 6]
            )
        }
        _ => {
            let v = 8 + (n - 232) * 10;
            format!("#{v:02x}{v:02x}{v:02x}")
        }
    }
}

fn hex(color: Color) -> Option<String> {
    let basic = |i: usize| Some(BASIC[i].to_string());
    match color {
        Color::Reset => None,
        Color::Black => basic(0),
        Color::Red => basic(1),
        Color::Green => basic(2),
        Color::Yellow => basic(3),
        Color::Blue => basic(4),
        Color::Magenta => basic(5),
        Color::Cyan => basic(6),
        Color::Gray => basic(7),
        Color::DarkGray => basic(8),
        Color::LightRed => basic(9),
        Color::LightGreen => basic(10),
        Color::LightYellow => basic(11),
        Color::LightBlue => basic(12),
        Color::LightMagenta => basic(13),
        Color::LightCyan => basic(14),
        Color::White => basic(15),
        Color::Indexed(n) => Some(xterm(n)),
        Color::Rgb(r, g, b) => Some(format!("#{r:02x}{g:02x}{b:02x}")),
    }
}

fn rows(canvas: &Canvas) -> Vec<Vec<Cell>> {
    (0..canvas.height())
        .map(|y| {
            let mut cells: Vec<Cell> = Vec::with_capacity(canvas.width());
            let mut x = 0;
            while x < canvas.width() {
                let (symbol, style) = canvas.cell(y, x);
                let mut fg = style.fg.and_then(hex).unwrap_or_else(|| FG.to_string());
                let mut bg = style.bg.and_then(hex);
                if style.add_modifier.contains(Modifier::REVERSED) {
                    (fg, bg) = (bg.unwrap_or_else(|| BG.to_string()), Some(fg));
                }
                let look = Look {
                    fg,
                    bg,
                    bold: style.add_modifier.contains(Modifier::BOLD),
                    dim: style.add_modifier.contains(Modifier::DIM),
                };
                let width = symbol.width().max(1);
                cells.push(Cell {
                    symbol: symbol.to_string(),
                    width,
                    look: look.clone(),
                });
                for _ in 1..width.min(canvas.width() - x) {
                    cells.push(Cell {
                        symbol: String::new(),
                        width: 0,
                        look: look.clone(),
                    });
                }
                x += width;
            }
            cells
        })
        .collect()
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#x27;"),
            _ => out.push(c),
        }
    }
    out
}

/// The canvas as an SVG document with `title` as its accessible name.
#[allow(clippy::cast_precision_loss)]
pub fn document(canvas: &Canvas, title: &str) -> String {
    let rows = rows(canvas);
    let col = |x: usize| PAD_X + x as f64 * CELL_W;
    let span = |n: usize| n as f64 * CELL_W;
    let width = PAD_X * 2.0 + span(canvas.width());
    let height = PAD_TOP + rows.len() as f64 * CELL_H + PAD_BOTTOM;
    let mut out = String::new();
    let _ = writeln!(
        out,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width:.0}" height="{height:.0}" viewBox="0 0 {width:.1} {height:.1}" role="img">"#
    );
    let _ = writeln!(out, "<title>{}</title>", escape(title));
    let _ = writeln!(
        out,
        r#"<rect width="100%" height="100%" rx="10" fill="{BG}"/>"#
    );
    let _ = writeln!(
        out,
        r#"<g font-family="{FONTS}" font-size="{FONT}" text-anchor="middle" xml:space="preserve">"#
    );
    for (y, cells) in rows.iter().enumerate() {
        let top = PAD_TOP + y as f64 * CELL_H;
        let mut x = 0;
        while x < cells.len() {
            let Some(bg) = &cells[x].look.bg else {
                x += 1;
                continue;
            };
            let start = x;
            while x < cells.len() && cells[x].look.bg.as_ref() == Some(bg) {
                x += 1;
            }
            let _ = writeln!(
                out,
                r#"<rect x="{:.2}" y="{top:.2}" width="{:.2}" height="{CELL_H:.2}" fill="{bg}"/>"#,
                col(start),
                span(x - start)
            );
        }
        let mut x = 0;
        while x < cells.len() {
            let cell = &cells[x];
            let look = &cell.look;
            let dim = if look.dim { DIM } else { "" };
            let fg = &look.fg;
            let same = |other: &Cell| other.symbol == cell.symbol && other.look == *look;
            if let Some((lo, hi)) = block(&cell.symbol) {
                let start = x;
                while x < cells.len() && same(&cells[x]) {
                    x += 1;
                }
                let _ = writeln!(
                    out,
                    r#"<rect x="{:.2}" y="{:.2}" width="{:.2}" height="{:.2}" fill="{fg}"{dim}/>"#,
                    col(start),
                    top + CELL_H * (1.0 - hi),
                    span(x - start),
                    CELL_H * (hi - lo)
                );
                continue;
            }
            if let Some(shape) = shape(&cell.symbol, col(x), top) {
                let _ = writeln!(out, r#"<g color="{fg}"{dim}>{shape}</g>"#);
                x += 1;
                continue;
            }
            if let Some((arms, stroke, dash)) = line(&cell.symbol) {
                let cy = top + CELL_H / 2.0;
                if dash.is_none() && arms == [true, true, false, false] {
                    let start = x;
                    while x < cells.len() && same(&cells[x]) {
                        x += 1;
                    }
                    let _ = writeln!(
                        out,
                        r#"<path d="M{:.2} {cy:.2}H{:.2}" stroke="{fg}" stroke-width="{stroke}" fill="none"{dim}/>"#,
                        col(start),
                        col(x)
                    );
                    continue;
                }
                let cx = col(x) + CELL_W / 2.0;
                let ends = [
                    (col(x), cy),
                    (col(x + 1), cy),
                    (cx, top),
                    (cx, top + CELL_H),
                ];
                let mut d = String::new();
                for (_, (ex, ey)) in arms.iter().zip(ends).filter(|(on, _)| **on) {
                    let _ = write!(d, "M{cx:.2} {cy:.2}L{ex:.2} {ey:.2}");
                }
                let dash = dash
                    .map(|pattern| format!(r#" stroke-dasharray="{pattern}""#))
                    .unwrap_or_default();
                let _ = writeln!(
                    out,
                    r#"<path d="{d}" stroke="{fg}" stroke-width="{stroke}" stroke-linecap="square" fill="none"{dash}{dim}/>"#
                );
                x += 1;
                continue;
            }
            if cell.symbol.is_empty() || cell.symbol == " " {
                x += 1;
                continue;
            }
            let mut glyphs = String::new();
            while x < cells.len()
                && cells[x].look == *look
                && cells[x].symbol != " "
                && block(&cells[x].symbol).is_none()
                && line(&cells[x].symbol).is_none()
                && shape(&cells[x].symbol, 0.0, 0.0).is_none()
            {
                let glyph = &cells[x];
                if !glyph.symbol.is_empty() {
                    let center = col(x) + span(glyph.width) / 2.0;
                    let _ = write!(
                        glyphs,
                        r#"<tspan x="{center:.1}">{}</tspan>"#,
                        escape(&glyph.symbol)
                    );
                }
                x += 1;
            }
            let bold = if look.bold {
                r#" font-weight="700""#
            } else {
                ""
            };
            let base = top + CELL_H * 0.75;
            let _ = writeln!(
                out,
                r#"<text y="{base:.2}" fill="{fg}"{bold}{dim}>{glyphs}</text>"#
            );
        }
    }
    out.push_str("</g></svg>\n");
    out
}

/// Rasterize an SVG to PNG at `scale` times its size, with the system's fonts.
pub fn png(svg: &str, scale: f32) -> Result<Vec<u8>> {
    let mut options = usvg::Options::default();
    options.fontdb_mut().load_system_fonts();
    let tree = usvg::Tree::from_str(svg, &options).context("could not read the drawing")?;
    let size = tree
        .size()
        .to_int_size()
        .scale_by(scale)
        .context("the drawing is empty")?;
    let mut pixmap =
        tiny_skia::Pixmap::new(size.width(), size.height()).context("the drawing is too large")?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    pixmap.encode_png().context("could not encode the drawing")
}

#[cfg(test)]
mod tests {
    use ratatui_core::style::Style;

    use super::*;

    fn canvas(text: &str, style: Style) -> Canvas {
        let mut cv = Canvas::new(10);
        let y = cv.row();
        cv.put(y, 0, text, style);
        cv
    }

    #[test]
    fn text_is_escaped_and_centered_in_its_cell() {
        let svg = document(&canvas("a<b", Style::new().fg(Color::Red)), "t & u");
        assert!(svg.contains("<title>t &amp; u</title>"));
        assert!(svg.contains(r##"fill="#ff6b6b""##));
        assert!(svg.contains(r#"<tspan x="22.2">a</tspan><tspan x="30.6">&lt;</tspan>"#));
    }

    #[test]
    fn blocks_become_one_rectangle_per_run() {
        let svg = document(&canvas("▄▄▄", Style::new()), "t");
        assert_eq!(svg.matches("<rect").count(), 2);
        assert!(svg.contains(r#"width="25.20" height="9.45""#));
    }

    #[test]
    fn horizontal_rules_become_one_stroke_and_dim_fades() {
        let svg = document(
            &canvas("────", Style::new().add_modifier(Modifier::DIM)),
            "t",
        );
        assert!(svg.contains(r#"<path d="M18.00 25.45H51.60""#));
        assert!(svg.contains(DIM));
    }

    #[test]
    fn reversed_cells_swap_colors() {
        let svg = document(
            &canvas(
                "x",
                Style::new()
                    .fg(Color::Blue)
                    .add_modifier(Modifier::REVERSED),
            ),
            "t",
        );
        assert!(svg.contains(r##"fill="#58a6ff"/>"##));
        assert!(svg.contains(&format!(r#" fill="{BG}"><tspan"#)));
    }

    #[test]
    fn glyphs_fonts_often_lack_become_shapes() {
        let svg = document(&canvas("▰▱◔⋯✓", Style::new().fg(Color::Green)), "t");
        assert!(!svg.contains("<tspan"));
        assert_eq!(svg.matches(r##"<g color="#4fd18b">"##).count(), 5);
        assert_eq!(svg.matches("<polygon").count(), 2);
    }

    #[test]
    fn rasterizes_to_png() {
        let png = png(&document(&canvas("ok", Style::new()), "t"), 1.0).unwrap();
        assert!(png.starts_with(b"\x89PNG"));
    }
}
