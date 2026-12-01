//! The rounded box around each template, with a title, a summary and section dividers.

use unicode_width::UnicodeWidthStr;

use crate::canvas::Canvas;
use crate::glyphs::{bold, faint};
use crate::values::Spans;

/// Draw the box from row `top` to row `bottom`, keeping divider rows intact.
pub fn frame(cv: &mut Canvas, top: usize, bottom: usize, title: &Spans, summary: &Spans) {
    let w = cv.width();
    let line = faint();
    rule(cv, top, title, summary);
    cv.put(top, 0, "╭", line);
    cv.put(top, w.saturating_sub(1), "╮", line);
    for y in top + 1..bottom {
        if cv.symbol(y, 0) == "├" {
            continue;
        }
        cv.put(y, 0, "│", line);
        cv.put(y, w.saturating_sub(1), "│", line);
    }
    cv.put(
        bottom,
        0,
        &format!("╰{}╯", "─".repeat(w.saturating_sub(2))),
        line,
    );
}

/// A full-width line on row `top` broken by `title` at the left and `summary` at the right.
pub fn rule(cv: &mut Canvas, top: usize, title: &Spans, summary: &Spans) {
    let w = cv.width();
    let line = faint();
    cv.put(top, 0, &"─".repeat(w), line);
    let mut x = cv.put(top, 2, " ", line);
    for (text, style) in title {
        x = cv.put(top, x, text, *style);
    }
    cv.put(top, x, " ", line);
    let summary_width: usize = summary.iter().map(|(t, _)| t.width()).sum::<usize>() + 2;
    let mut x = cv.put(top, w.saturating_sub(summary_width + 2), " ", line);
    for (text, style) in summary {
        x = cv.put(top, x, text, *style);
    }
    cv.put(top, x, " ", line);
}

/// A divider row named `label`, added at the bottom; `boxed` joins it to the frame's sides.
pub fn divider(cv: &mut Canvas, label: &str, boxed: bool) {
    let y = cv.row();
    let w = cv.width();
    let line = if boxed {
        format!("├{}┤", "─".repeat(w.saturating_sub(2)))
    } else {
        "─".repeat(w)
    };
    cv.put(y, 0, &line, faint());
    if !label.is_empty() {
        cv.put(
            y,
            2,
            &format!(" {label} "),
            bold().fg(ratatui_core::style::Color::DarkGray),
        );
    }
}

/// Write spans from (`x`, `y`) and return the column after them.
pub fn spans(cv: &mut Canvas, y: usize, mut x: usize, spans: &Spans) -> usize {
    for (text, style) in spans {
        x = cv.put(y, x, text, *style);
    }
    x
}
