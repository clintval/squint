//! Drawings as SVG on a fixed character grid, styled like a terminal window, and as PNG.
//!
//! Text is drawn as glyph outlines from a bundled Fira Code, block elements as rectangles
//! and box drawing as strokes, so a drawing looks the same in every viewer, offline and
//! with no fonts installed. Colors are dark-theme attributes that a stylesheet swaps for
//! a light palette when the viewer prefers a light color scheme.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use anyhow::{Context as _, Result};
use ratatui_core::style::{Color, Modifier};
use resvg::{tiny_skia, usvg};
use ttf_parser::{Face, OutlineBuilder};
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
const FONTS: &str = "'Fira Code', 'FiraCode Nerd Font Mono', 'JetBrains Mono', SFMono-Regular, Menlo, Consolas, monospace";
const REGULAR: &[u8] = include_bytes!("../../assets/fonts/FiraCode-Regular.ttf");
const BOLD: &[u8] = include_bytes!("../../assets/fonts/FiraCode-Bold.ttf");

/// Light-theme counterparts of the dark palette, for text and strokes.
const LIGHT: [(&str, &str); 21] = [
    (BG, "#f6f8fa"),
    (FG, "#1f2328"),
    ("#2d3139", "#24292f"),
    ("#ff6b6b", "#cf222e"),
    ("#4fd18b", "#1a7f37"),
    ("#f2c14e", "#9a6700"),
    ("#58a6ff", "#0969da"),
    ("#d2a8ff", "#a626a4"),
    ("#56d4dd", "#1b7c83"),
    ("#6e7681", "#6e7781"),
    ("#ff8787", "#a40e26"),
    ("#7ee2a8", "#116329"),
    ("#f7d87c", "#7d4e00"),
    ("#79c0ff", "#0550ae"),
    ("#e2c5ff", "#6639ba"),
    ("#7ee7ee", "#0e6a70"),
    ("#f0f6fc", "#1f2328"),
    ("#ff87af", "#bf3989"),
    ("#ff8700", "#bc4c00"),
    ("#af87ff", "#8250df"),
    ("#c9d1d9", "#424a53"),
];

/// Light-theme backgrounds where they differ from the text color, so gray chips stay light.
const LIGHT_BACKGROUND: [(&str, &str); 2] = [("#6e7681", "#d0d7de"), ("#f0f6fc", "#f6f8fa")];

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Paint {
    Fill,
    Background,
    Stroke,
    Current,
}

/// Every color a drawing uses, each with a class that the light theme recolors.
#[derive(Default)]
struct Palette {
    classes: Vec<(Paint, String)>,
}

impl Palette {
    /// The attributes that paint with `color` in the dark theme and its class.
    fn paint(&mut self, paint: Paint, color: &str) -> String {
        let key = (paint, color.to_string());
        let index = self
            .classes
            .iter()
            .position(|k| *k == key)
            .unwrap_or_else(|| {
                self.classes.push(key);
                self.classes.len() - 1
            });
        let attribute = match paint {
            Paint::Fill | Paint::Background => "fill",
            Paint::Stroke => "stroke",
            Paint::Current => "color",
        };
        format!(r#"{attribute}="{color}" class="p{index}""#)
    }

    /// The stylesheet that swaps every color for its light counterpart.
    fn style(&self) -> String {
        let mut out = String::from("<style>@media (prefers-color-scheme: light){");
        for (index, (paint, color)) in self.classes.iter().enumerate() {
            let property = match paint {
                Paint::Fill | Paint::Background => "fill",
                Paint::Stroke => "stroke",
                Paint::Current => "color",
            };
            let _ = write!(out, ".p{index}{{{property}:{}}}", light(*paint, color));
        }
        out.push_str("}</style>\n");
        out
    }
}

/// The light-theme color for `color`, darkening colors outside the palette for contrast on white.
fn light(paint: Paint, color: &str) -> String {
    let table = if paint == Paint::Background {
        LIGHT_BACKGROUND
            .iter()
            .chain(LIGHT.iter())
            .find(|(dark, _)| *dark == color)
    } else {
        LIGHT.iter().find(|(dark, _)| *dark == color)
    };
    if let Some((_, light)) = table {
        return (*light).to_string();
    }
    let channel =
        |i: usize| u8::from_str_radix(color.get(i..i + 2).unwrap_or("80"), 16).unwrap_or(128);
    let darker = |v: u8| u16::from(v) * 3 / 5;
    format!(
        "#{:02x}{:02x}{:02x}",
        darker(channel(1)),
        darker(channel(3)),
        darker(channel(5))
    )
}

/// Glyph outlines from the bundled fonts, each defined once and placed with `<use>`.
struct Glyphs {
    faces: [Face<'static>; 2],
    defs: BTreeMap<String, String>,
}

impl Glyphs {
    fn new() -> Self {
        let face = |data| Face::parse(data, 0).expect("the bundled font is valid");
        Self {
            faces: [face(REGULAR), face(BOLD)],
            defs: BTreeMap::new(),
        }
    }

    fn scale(face: &Face) -> f64 {
        FONT / f64::from(face.units_per_em())
    }

    /// A `<use>` of `symbol` centered in `width` pixels from `x0` on `baseline`, empty for
    /// a blank glyph, or `None` when the font lacks it.
    fn place(
        &mut self,
        symbol: &str,
        bold: bool,
        x0: f64,
        width: f64,
        baseline: f64,
    ) -> Option<String> {
        let mut chars = symbol.chars();
        let (Some(c), None) = (chars.next(), chars.next()) else {
            return None;
        };
        let face = &self.faces[usize::from(bold)];
        let id = face.glyph_index(c)?;
        let name = format!("{}{}", if bold { 'b' } else { 'r' }, id.0);
        let d = self.defs.entry(name.clone()).or_insert_with(|| {
            let mut outline = Outline(String::new());
            face.outline_glyph(id, &mut outline);
            outline.0
        });
        if d.is_empty() {
            return Some(String::new());
        }
        let advance = f64::from(face.glyph_hor_advance(id).unwrap_or(0)) * Self::scale(face);
        let x = x0 + (width - advance) / 2.0;
        Some(format!(
            r##"<use href="#{name}" x="{x:.2}" y="{baseline:.2}"/>"##
        ))
    }

    /// The `<defs>` holding every outline placed so far.
    fn defs(&self) -> String {
        let mut out = String::from("<defs>");
        for (name, d) in self.defs.iter().filter(|(_, d)| !d.is_empty()) {
            let face = &self.faces[usize::from(name.starts_with('b'))];
            let scale = Self::scale(face);
            let _ = write!(
                out,
                r#"<path id="{name}" transform="scale({scale} -{scale})" d="{d}"/>"#
            );
        }
        out.push_str("</defs>\n");
        out
    }
}

/// A glyph outline as SVG path data in font units.
struct Outline(String);

impl OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        let _ = write!(self.0, "M{x:.0} {y:.0}");
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let _ = write!(self.0, "L{x:.0} {y:.0}");
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let _ = write!(self.0, "Q{x1:.0} {y1:.0} {x:.0} {y:.0}");
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let _ = write!(self.0, "C{x1:.0} {y1:.0} {x2:.0} {y2:.0} {x:.0} {y:.0}");
    }

    fn close(&mut self) {
        self.0.push('Z');
    }
}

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
        "╰" | "└" => ("0110", 1.0, None),
        "╯" | "┘" => ("1010", 1.0, None),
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
        "▷" => polygon(
            &[
                (x0 + 0.85 * w, cy),
                (x0 + 0.15 * w, cy - 0.22 * h),
                (x0 + 0.15 * w, cy + 0.22 * h),
            ],
            false,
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
    let mut glyphs = Glyphs::new();
    let mut palette = Palette::default();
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
    let style_at = out.len();
    let _ = writeln!(
        out,
        r#"<rect width="100%" height="100%" rx="10" {}/>"#,
        palette.paint(Paint::Background, BG)
    );
    let defs_at = out.len();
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
                r#"<rect x="{:.2}" y="{top:.2}" width="{:.2}" height="{CELL_H:.2}" {}/>"#,
                col(start),
                span(x - start),
                palette.paint(Paint::Background, bg)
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
                    r#"<rect x="{:.2}" y="{:.2}" width="{:.2}" height="{:.2}" {}{dim}/>"#,
                    col(start),
                    top + CELL_H * (1.0 - hi),
                    span(x - start),
                    CELL_H * (hi - lo),
                    palette.paint(Paint::Fill, fg)
                );
                continue;
            }
            if let Some(shape) = shape(&cell.symbol, col(x), top) {
                let paint = palette.paint(Paint::Current, fg);
                let _ = writeln!(out, "<g {paint}{dim}>{shape}</g>");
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
                        r#"<path d="M{:.2} {cy:.2}H{:.2}" {} stroke-width="{stroke}" fill="none"{dim}/>"#,
                        col(start),
                        col(x),
                        palette.paint(Paint::Stroke, fg)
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
                let paint = palette.paint(Paint::Stroke, fg);
                let _ = writeln!(
                    out,
                    r#"<path d="{d}" {paint} stroke-width="{stroke}" stroke-linecap="square" fill="none"{dash}{dim}/>"#
                );
                x += 1;
                continue;
            }
            if cell.symbol.is_empty() || cell.symbol == " " {
                x += 1;
                continue;
            }
            let base = top + CELL_H * 0.75;
            let mut uses = String::new();
            let mut missing = String::new();
            while x < cells.len()
                && cells[x].look == *look
                && cells[x].symbol != " "
                && block(&cells[x].symbol).is_none()
                && line(&cells[x].symbol).is_none()
                && shape(&cells[x].symbol, 0.0, 0.0).is_none()
            {
                let glyph = &cells[x];
                if !glyph.symbol.is_empty() {
                    let width = span(glyph.width);
                    if let Some(placed) =
                        glyphs.place(&glyph.symbol, look.bold, col(x), width, base)
                    {
                        uses.push_str(&placed);
                    } else {
                        let center = col(x) + width / 2.0;
                        let _ = write!(
                            missing,
                            r#"<tspan x="{center:.1}">{}</tspan>"#,
                            escape(&glyph.symbol)
                        );
                    }
                }
                x += 1;
            }
            if !uses.is_empty() {
                let paint = palette.paint(Paint::Fill, fg);
                let _ = writeln!(out, "<g {paint}{dim}>{uses}</g>");
            }
            if !missing.is_empty() {
                let bold = if look.bold {
                    r#" font-weight="700""#
                } else {
                    ""
                };
                let _ = writeln!(
                    out,
                    r#"<text y="{base:.2}" {}{bold}{dim}>{missing}</text>"#,
                    palette.paint(Paint::Fill, fg)
                );
            }
        }
    }
    out.push_str("</g></svg>\n");
    out.insert_str(defs_at, &glyphs.defs());
    out.insert_str(style_at, &palette.style());
    out
}

/// Rasterize an SVG to PNG at `scale` times its size.
pub fn png(svg: &str, scale: f32) -> Result<Vec<u8>> {
    pixmap(svg, scale)?
        .encode_png()
        .context("could not encode the drawing")
}

fn pixmap(svg: &str, scale: f32) -> Result<tiny_skia::Pixmap> {
    let tree = usvg::Tree::from_str(svg, &usvg::Options::default())
        .context("could not read the drawing")?;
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
    Ok(pixmap)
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
    fn text_is_drawn_as_outlines_defined_once() {
        let svg = document(&canvas("a<a", Style::new().fg(Color::Red)), "t & u");
        assert!(svg.contains("<title>t &amp; u</title>"));
        assert!(!svg.contains("<text"));
        assert_eq!(svg.matches("<use ").count(), 3);
        assert_eq!(svg.matches("<path id=").count(), 2);
        assert!(svg.contains(r##"<g fill="#ff6b6b" class="p1"><use href="#r"##));
    }

    #[test]
    fn bold_text_uses_the_bold_outlines() {
        let svg = document(&canvas("a", Style::new().add_modifier(Modifier::BOLD)), "t");
        assert!(svg.contains(r##"<use href="#b"##));
    }

    #[test]
    fn glyphs_the_font_lacks_fall_back_to_text() {
        let svg = document(&canvas("aア", Style::new()), "t");
        assert_eq!(svg.matches("<use ").count(), 1);
        assert!(svg.contains(">ア</tspan>"));
    }

    #[test]
    fn output_is_deterministic() {
        let draw = || document(&canvas("zebra ▰ ok", Style::new()), "t");
        assert_eq!(draw(), draw());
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
        assert!(svg.contains(r##"fill="#58a6ff" class="p1"/>"##));
        assert!(svg.contains(&format!(r#"<g fill="{BG}" class="p2"><use "#)));
    }

    #[test]
    fn glyphs_fonts_often_lack_become_shapes() {
        let svg = document(&canvas("▰▱◔⋯✓", Style::new().fg(Color::Green)), "t");
        assert!(!svg.contains("<tspan"));
        assert_eq!(
            svg.matches(r##"<g color="#4fd18b" class="p1">"##).count(),
            5
        );
        assert_eq!(svg.matches("<polygon").count(), 2);
    }

    #[test]
    fn a_light_color_scheme_swaps_every_color() {
        let svg = document(&canvas("ok", Style::new().fg(Color::Red)), "t");
        assert!(svg.contains(
            "<style>@media (prefers-color-scheme: light){.p0{fill:#f6f8fa}.p1{fill:#cf222e}}</style>"
        ));
        assert!(svg.contains(&format!(
            r#"<rect width="100%" height="100%" rx="10" fill="{BG}" class="p0"/>"#
        )));
    }

    #[test]
    fn gray_backgrounds_stay_light_while_gray_text_stays_readable() {
        let mut cv = Canvas::new(10);
        let y = cv.row();
        cv.put(y, 0, "a", Style::new().fg(Color::DarkGray));
        cv.put(y, 2, "b", Style::new().fg(Color::White).bg(Color::DarkGray));
        let svg = document(&cv, "t");
        assert!(svg.contains("{fill:#6e7781}"));
        assert!(svg.contains("{fill:#d0d7de}"));
    }

    #[test]
    fn colors_outside_the_palette_darken_in_the_light_theme() {
        assert_eq!(light(Paint::Fill, "#ffffff"), "#999999");
        assert_eq!(light(Paint::Background, "#6e7681"), "#d0d7de");
    }

    #[test]
    fn static_renderers_keep_the_dark_theme() {
        let svg = document(&canvas("ok", Style::new()), "t");
        let pixmap = pixmap(&svg, 1.0).unwrap();
        let pixel = pixmap.pixel(20, 6).unwrap();
        assert_eq!(
            (pixel.red(), pixel.green(), pixel.blue()),
            (0x1d, 0x1f, 0x24)
        );
    }

    #[test]
    fn rasterizes_to_png() {
        let png = png(&document(&canvas("ok", Style::new()), "t"), 1.0).unwrap();
        assert!(png.starts_with(b"\x89PNG"));
    }

    #[test]
    fn text_is_rasterized_without_any_installed_fonts() {
        let ink = |text: &str| {
            let svg = document(&canvas(text, Style::new().fg(Color::White)), "t");
            pixmap(&svg, 1.0)
                .unwrap()
                .pixels()
                .iter()
                .filter(|p| p.red() > 100)
                .count()
        };
        assert_eq!(ink(" "), 0);
        assert!(ink("W") > 20);
    }
}
