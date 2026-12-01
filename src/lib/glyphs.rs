//! Colors, glyphs and number formats shared by every view.

use ratatui_core::style::{Color, Modifier, Style};

use crate::template::Orientation;

pub const SPARK: [&str; 8] = ["▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"];
pub const PINK: Color = Color::Indexed(211);
pub const ORANGE: Color = Color::Indexed(208);
pub const PURPLE: Color = Color::Indexed(141);

pub fn plain() -> Style {
    Style::new()
}

pub fn fg(color: Color) -> Style {
    Style::new().fg(color)
}

pub fn bold() -> Style {
    Style::new().add_modifier(Modifier::BOLD)
}

pub fn faint() -> Style {
    fg(Color::DarkGray)
}

pub fn dim(style: Style) -> Style {
    style.add_modifier(Modifier::DIM)
}

/// One of eight bar heights for `value` out of `top`.
pub fn spark(value: f64, top: f64) -> &'static str {
    let level = (value / top * 7.0).round().clamp(0.0, 7.0);
    // The level is clamped to 0..=7 just above.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    SPARK[level as usize]
}

/// A pie filled by MAPQ out of 60: ○ ◔ ◑ ◕ ●.
pub fn mapq_pie(mapq: u8) -> &'static str {
    match mapq {
        0 => "○",
        1..=14 => "◔",
        15..=29 => "◑",
        30..=59 => "◕",
        _ => "●",
    }
}

pub fn mapq_style(mapq: u8) -> Style {
    fg(match mapq {
        0..=9 => Color::Red,
        10..=29 => Color::Yellow,
        _ => Color::Green,
    })
}

/// Gray for good qualities; yellow and red for dips, absolute for short reads and
/// relative to the read's own median for noisier platforms.
pub fn qual_style(q: f64, median: f64) -> Style {
    if q < (10.0_f64).min(median - 12.0) {
        fg(Color::Red)
    } else if q < (20.0_f64).min(median - 6.0) {
        fg(Color::Yellow)
    } else {
        dim(faint())
    }
}

/// The median and the 95th percentile of a read's qualities, the latter at least Q20.
pub fn qual_stats(quals: &[u8]) -> (f64, f64) {
    if quals.is_empty() {
        return (37.0, 41.0);
    }
    let mut sorted = quals.to_vec();
    sorted.sort_unstable();
    let median = f64::from(sorted[sorted.len() / 2]);
    let p95 = f64::from(sorted[(sorted.len() * 95 / 100).saturating_sub(1)]);
    (median, p95.max(20.0))
}

pub fn base_style(base: u8) -> Style {
    let color = match base.to_ascii_uppercase() {
        b'A' => Color::Green,
        b'C' => Color::Blue,
        b'G' => ORANGE,
        b'T' => Color::Red,
        _ => Color::DarkGray,
    };
    fg(color).add_modifier(Modifier::BOLD)
}

pub fn orientation_color(orientation: Orientation) -> Color {
    match orientation {
        Orientation::Fr => Color::Blue,
        Orientation::Rf => Color::Yellow,
        Orientation::Ff | Orientation::Rr => Color::Magenta,
        Orientation::Inter => Color::Cyan,
        Orientation::Single
        | Orientation::Orphan
        | Orientation::Unknown
        | Orientation::Unmapped => Color::Gray,
    }
}

/// A strand arrow with a one-column tail, so forward and reverse fill the same two cells.
pub fn strand(reverse: bool) -> &'static str {
    if reverse { "◀─" } else { "─▶" }
}

/// A filled cell of `color` with text in the terminal's background color, readable in any theme.
pub fn chip(color: Color) -> Style {
    Style::new()
        .fg(color)
        .add_modifier(Modifier::BOLD | Modifier::REVERSED)
}

/// A contig as a chip: pink for chrX, blue for chrY, red for chrM, gray otherwise.
pub fn contig_chip(contig: &str) -> (String, Style) {
    let bare = contig.strip_prefix("chr").unwrap_or(contig);
    let style = match bare {
        "X" => chip(PINK),
        "Y" => chip(Color::Blue),
        "M" | "MT" => chip(Color::Red),
        _ => Style::new()
            .fg(Color::White)
            .bg(Color::DarkGray)
            .add_modifier(Modifier::BOLD),
    };
    (format!(" {contig} "), style)
}

/// A contig name as plain colored text, so a locus copies as `chr7:55,191,700`.
pub fn contig_style(contig: &str) -> Style {
    let bare = contig.strip_prefix("chr").unwrap_or(contig);
    match bare {
        "X" => bold().fg(PINK),
        "Y" => bold().fg(Color::Blue),
        "M" | "MT" => bold().fg(Color::Red),
        _ => bold(),
    }
}

/// 999, 1.2k, 12k.
pub fn compact(n: u64) -> String {
    match n {
        0..=999 => n.to_string(),
        1_000..=9_999 => {
            let tenths = (n + 50) / 100;
            if tenths.is_multiple_of(10) {
                format!("{}k", tenths / 10)
            } else {
                format!("{}.{}k", tenths / 10, tenths % 10)
            }
        }
        _ => format!("{}k", n / 1000),
    }
}

/// 55,191,700.
pub fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// 43 bp, 1.2 kb, 48 Mb.
pub fn human_bp(n: u64) -> String {
    // Display only: rounding to one decimal place is the intent.
    #[allow(clippy::cast_precision_loss)]
    let x = n as f64;
    for (unit, size) in [("Gb", 1e9), ("Mb", 1e6), ("kb", 1e3)] {
        if x >= size {
            let v = x / size;
            return if v >= 10.0 {
                format!("{v:.0}{unit}")
            } else {
                format!("{v:.1}{unit}")
            };
        }
    }
    format!("{n}bp")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_read_compactly() {
        assert_eq!(compact(640), "640");
        assert_eq!(compact(2100), "2.1k");
        assert_eq!(compact(6050), "6.1k");
        assert_eq!(compact(6000), "6k");
        assert_eq!(compact(12_190), "12k");
        assert_eq!(thousands(55_191_700), "55,191,700");
        assert_eq!(human_bp(43_230_000), "43Mb");
    }

    #[test]
    fn pies_fill_with_mapq() {
        assert_eq!([0, 3, 20, 41, 60].map(mapq_pie), ["○", "◔", "◑", "◕", "●"]);
    }
}
