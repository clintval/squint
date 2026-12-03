//! A growable grid of styled terminal cells, written out as ANSI, plain text or SVG.
//!
//! Cells live in a ratatui buffer, which handles wide characters and clipping.

use std::fmt::Write as _;

use ratatui_core::buffer::Buffer;
use ratatui_core::layout::Rect;
use ratatui_core::style::{Color, Modifier, Style};
use unicode_width::UnicodeWidthStr;

pub struct Canvas {
    buffer: Buffer,
    /// Hyperlinks as (row, first column, last column, URL).
    links: Vec<(usize, usize, usize, String)>,
}

impl Canvas {
    pub fn new(width: usize) -> Self {
        let width = u16::try_from(width).unwrap_or(u16::MAX);
        Self {
            buffer: Buffer::empty(Rect::new(0, 0, width, 0)),
            links: Vec::new(),
        }
    }

    pub fn width(&self) -> usize {
        usize::from(self.buffer.area.width)
    }

    pub fn height(&self) -> usize {
        usize::from(self.buffer.area.height)
    }

    /// Add an empty row at the bottom and return its index.
    pub fn row(&mut self) -> usize {
        let area = self.buffer.area;
        self.buffer
            .resize(Rect::new(0, 0, area.width, area.height.saturating_add(1)));
        self.height() - 1
    }

    /// Write `text` at (`x`, `y`) and return the column after it; text past the right edge is clipped.
    pub fn put(&mut self, y: usize, x: usize, text: &str, style: Style) -> usize {
        let (Ok(x16), Ok(y16)) = (u16::try_from(x), u16::try_from(y)) else {
            return x;
        };
        if y >= self.height() || x >= self.width() {
            return x + text.width();
        }
        self.buffer.set_string(x16, y16, text, style);
        x + text.width()
    }

    /// Make columns `x0` through `x1` of row `y` a hyperlink to `url`.
    pub fn link(&mut self, y: usize, x0: usize, x1: usize, url: String) {
        if x0 <= x1 && x1 < self.width() {
            self.links.push((y, x0, x1, url));
        }
    }

    pub fn symbol(&self, y: usize, x: usize) -> &str {
        match (u16::try_from(x), u16::try_from(y)) {
            (Ok(x), Ok(y)) => self.buffer.cell((x, y)).map_or(" ", |c| c.symbol()),
            _ => " ",
        }
    }

    /// The symbol and style at (`x`, `y`), or a blank cell outside the canvas.
    pub fn cell(&self, y: usize, x: usize) -> (&str, Style) {
        match (u16::try_from(x), u16::try_from(y)) {
            (Ok(x), Ok(y)) => self
                .buffer
                .cell((x, y))
                .map_or((" ", Style::new()), |c| (c.symbol(), c.style())),
            _ => (" ", Style::new()),
        }
    }

    /// Append every row of `other`, clipped or padded to this canvas's width.
    pub fn append(&mut self, other: &Canvas) {
        let offset = self.height();
        for (y, x0, x1, url) in &other.links {
            self.links.push((y + offset, *x0, *x1, url.clone()));
        }
        for y in 0..other.height() {
            let row = self.row();
            for x in 0..other.width().min(self.width()) {
                let (Ok(x16), Ok(y16), Ok(row16)) =
                    (u16::try_from(x), u16::try_from(y), u16::try_from(row))
                else {
                    continue;
                };
                if let Some(cell) = other.buffer.cell((x16, y16)) {
                    self.buffer[(x16, row16)] = cell.clone();
                }
            }
        }
    }

    /// The rows as text, with ANSI styles when `color` is on and OSC 8 hyperlinks
    /// wherever links were made; trailing spaces are dropped.
    pub fn render(&self, color: bool) -> String {
        let mut out = String::new();
        for y in 0..self.buffer.area.height {
            let row = usize::from(y);
            let mut line = String::new();
            let mut plain_len = 0;
            let mut current = Style::default();
            let mut x = 0;
            while x < self.buffer.area.width {
                let cell = &self.buffer[(x, y)];
                let symbol = cell.symbol();
                let style = cell.style();
                let link = self
                    .links
                    .iter()
                    .find(|(ly, x0, x1, _)| *ly == row && (*x0..=*x1).contains(&usize::from(x)));
                if let Some((_, x0, _, url)) = link
                    && *x0 == usize::from(x)
                {
                    let _ = write!(line, "\x1b]8;;{url}\x1b\\");
                }
                if color && style != current {
                    line.push_str(&sgr(style));
                    current = style;
                }
                line.push_str(symbol);
                if symbol != " "
                    || style.bg.is_some_and(|bg| bg != Color::Reset)
                    || style.add_modifier.contains(Modifier::REVERSED)
                {
                    plain_len = line.len();
                }
                if let Some((_, _, x1, _)) = link
                    && *x1 == usize::from(x)
                {
                    line.push_str("\x1b]8;;\x1b\\");
                    plain_len = line.len();
                }
                x += u16::try_from(symbol.width().max(1)).unwrap_or(1);
            }
            line.truncate(plain_len);
            out.push_str(&line);
            if color {
                out.push_str("\x1b[0m");
            }
            out.push('\n');
        }
        out
    }
}

fn sgr(style: Style) -> String {
    let mut codes = vec!["0".to_string()];
    let modifier = style.add_modifier;
    if modifier.contains(Modifier::BOLD) {
        codes.push("1".into());
    }
    if modifier.contains(Modifier::DIM) {
        codes.push("2".into());
    }
    if modifier.contains(Modifier::ITALIC) {
        codes.push("3".into());
    }
    if modifier.contains(Modifier::REVERSED) {
        codes.push("7".into());
    }
    if let Some(fg) = style.fg {
        codes.extend(color_code(fg, false));
    }
    if let Some(bg) = style.bg {
        codes.extend(color_code(bg, true));
    }
    let mut out = String::from("\x1b[");
    let _ = write!(out, "{}m", codes.join(";"));
    out
}

fn color_code(color: Color, background: bool) -> Option<String> {
    let base = if background { 10 } else { 0 };
    let ansi = |n: u8| Some((u16::from(n) + base).to_string());
    match color {
        Color::Reset => None,
        Color::Black => ansi(30),
        Color::Red => ansi(31),
        Color::Green => ansi(32),
        Color::Yellow => ansi(33),
        Color::Blue => ansi(34),
        Color::Magenta => ansi(35),
        Color::Cyan => ansi(36),
        Color::Gray => ansi(37),
        Color::DarkGray => ansi(90),
        Color::LightRed => ansi(91),
        Color::LightGreen => ansi(92),
        Color::LightYellow => ansi(93),
        Color::LightBlue => ansi(94),
        Color::LightMagenta => ansi(95),
        Color::LightCyan => ansi(96),
        Color::White => ansi(97),
        Color::Indexed(n) => Some(format!("{};5;{n}", if background { 48 } else { 38 })),
        Color::Rgb(r, g, b) => Some(format!(
            "{};2;{r};{g};{b}",
            if background { 48 } else { 38 }
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_output_has_no_escapes_or_trailing_space() {
        let mut cv = Canvas::new(10);
        let y = cv.row();
        cv.put(y, 1, "▶ ok", Style::new().fg(Color::Blue));
        assert_eq!(cv.render(false), " ▶ ok\n");
        assert!(cv.render(true).contains("\x1b[0;34m"));
    }

    #[test]
    fn text_past_the_edge_is_clipped() {
        let mut cv = Canvas::new(4);
        let y = cv.row();
        cv.put(y, 2, "abcdef", Style::new());
        assert_eq!(cv.render(false), "  ab\n");
    }
}
