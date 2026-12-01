//! One line per template: upper half blocks for R1, lower half blocks for R2.

use std::collections::{BTreeMap, BTreeSet};

use unicode_width::UnicodeWidthStr;

use crate::canvas::Canvas;
use crate::glyphs::{
    bold, contig_style, dim, faint, fg, human_bp, mapq_pie, mapq_style, orientation_color,
    thousands,
};
use crate::layout::{Panel, extent, panels, segments};
use crate::record::{Kind, Mate, Op, flags};
use crate::template::{Orientation, Template};
use crate::view::Options;
use ratatui_core::style::Color;

const NAME: usize = 21;
const GLYPH: usize = 34;

pub fn header(width: usize) -> Canvas {
    let mut cv = Canvas::new(width);
    let y = cv.row();
    for (x, text) in [
        (0, "template"),
        (NAME + 1, "orient"),
        (NAME + 8, "insert"),
        (NAME + 16, "R1 ▀  R2 ▄  both █"),
        (NAME + 18 + GLYPH, "MAPQ"),
        (NAME + 25 + GLYPH, "where"),
    ] {
        cv.put(y, x, text, dim(faint()));
    }
    cv
}

fn short_name(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    if chars.len() <= NAME {
        return name.to_string();
    }
    let head: String = chars[..7].iter().collect();
    let tail: String = chars[chars.len() - (NAME - 8)..].iter().collect();
    format!("{head}…{tail}")
}

pub fn line(t: &Template, opts: &Options) -> Canvas {
    let width = opts.width;
    let mut cv = Canvas::new(width);
    let y = cv.row();
    let orientation = t.orientation();
    let color = orientation_color(orientation);
    cv.put(y, 0, &short_name(&t.name), bold());
    let label = if orientation == Orientation::Unmapped {
        "none"
    } else {
        orientation.label()
    };
    cv.put(y, NAME + 1, label, bold().fg(color));
    let insert = t.insert_size().map_or("·".to_string(), |(n, _)| {
        if n < 100_000 {
            thousands(n)
        } else {
            human_bp(n)
        }
    });
    cv.put(
        y,
        (NAME + 14).saturating_sub(insert.chars().count()),
        &insert,
        faint(),
    );
    let gx = NAME + 16;
    let shown: Vec<_> = t
        .records
        .iter()
        .filter(|r| r.is_mapped() && r.kind() != Kind::Secondary)
        .collect();
    if shown.is_empty() {
        cv.put(y, gx, "░░░░░░░░  ░░░░░░░░", dim(faint()));
    } else {
        let mut spans: Vec<(String, i64, i64)> = shown
            .iter()
            .map(|r| {
                let (lo, hi) = extent(r);
                (r.contig.clone().unwrap_or_default(), lo, hi)
            })
            .collect();
        for ph in &t.phantoms {
            spans.push((
                ph.contig.clone(),
                i64::try_from(ph.pos).unwrap_or(0),
                i64::try_from(ph.end()).unwrap_or(0),
            ));
        }
        let ps = panels(&spans, gx, GLYPH);
        let mut solid: BTreeMap<usize, BTreeSet<Mate>> = BTreeMap::new();
        let mut faint_cells: BTreeMap<usize, BTreeSet<Mate>> = BTreeMap::new();
        let mut skipped: BTreeSet<usize> = BTreeSet::new();
        let find = |contig: &str, pos: i64| -> Option<&Panel> {
            ps.iter().find(|p| p.contains(contig, pos))
        };
        for r in &shown {
            let Some(p) = find(
                r.contig.as_deref().unwrap_or(""),
                i64::try_from(r.pos).unwrap_or(0),
            ) else {
                continue;
            };
            let target = if r.kind() == Kind::Supplementary {
                &mut faint_cells
            } else {
                &mut solid
            };
            for s in segments(r) {
                match s.op {
                    Op::Match | Op::Deletion => {
                        for c in p.col(s.r0)..=p.col(s.r1) {
                            target.entry(c).or_default().insert(r.mate());
                        }
                    }
                    Op::Skip => {
                        skipped.extend(p.col(s.r0)..=p.col(s.r1));
                        let glyph = if r.mate() == Mate::R2 { "▁" } else { "▔" };
                        for c in p.col(s.r0)..=p.col(s.r1) {
                            cv.put(y, c, glyph, dim(fg(color)));
                        }
                    }
                    _ => {}
                }
            }
        }
        for ph in &t.phantoms {
            if let Some(p) = find(&ph.contig, i64::try_from(ph.pos).unwrap_or(0)) {
                let (lo, hi) = (
                    i64::try_from(ph.pos).unwrap_or(0),
                    i64::try_from(ph.end()).unwrap_or(0),
                );
                for c in p.col(lo)..=p.col(hi) {
                    faint_cells.entry(c).or_default().insert(ph.mate);
                }
            }
        }
        let columns: BTreeSet<usize> = solid.keys().chain(faint_cells.keys()).copied().collect();
        let mates: BTreeSet<Mate> = solid
            .values()
            .chain(faint_cells.values())
            .flatten()
            .copied()
            .collect();
        if mates.contains(&Mate::R1) && mates.contains(&Mate::R2) {
            let breaks: BTreeSet<usize> = ps[..ps.len() - 1]
                .iter()
                .flat_map(|p| p.x1 + 3..p.x1 + 5)
                .collect();
            if let (Some(&lo), Some(&hi)) = (columns.first(), columns.last()) {
                for c in lo..hi {
                    if !columns.contains(&c) && !skipped.contains(&c) && !breaks.contains(&c) {
                        cv.put(y, c, "─", dim(fg(color)));
                    }
                }
            }
        }
        for c in columns {
            let mates = solid
                .get(&c)
                .or_else(|| faint_cells.get(&c))
                .cloned()
                .unwrap_or_default();
            let glyph = if mates.len() > 1 {
                "█"
            } else if mates.contains(&Mate::R2) {
                "▄"
            } else {
                "▀"
            };
            let style = if solid.contains_key(&c) {
                fg(color)
            } else {
                dim(fg(color))
            };
            cv.put(y, c, glyph, style);
        }
        for p in &ps[..ps.len() - 1] {
            cv.put(y, p.x1 + 3, "╱╱", faint());
        }
    }
    let mut x = NAME + 18 + GLYPH;
    for r in &shown {
        let style = mapq_style(r.mapq);
        let style = if r.kind() == Kind::Supplementary {
            dim(style)
        } else {
            style
        };
        x = cv.put(y, x, mapq_pie(r.mapq), style);
    }
    let problems = crate::checks::check(t, &opts.lengths);
    if !problems.is_empty() {
        let color = if problems
            .iter()
            .any(|p| p.severity == crate::checks::Severity::Error)
        {
            Color::Red
        } else {
            Color::Yellow
        };
        cv.put(y, NAME + 17 + GLYPH, "!", bold().fg(color));
    }
    if t.records.iter().any(|r| r.has(flags::DUPLICATE)) {
        cv.put(y, NAME + 21 + GLYPH, "DUP", bold().fg(Color::Yellow));
    }
    let mut x = NAME + 25 + GLYPH;
    let mut contigs: Vec<&str> = Vec::new();
    for r in &shown {
        let c = r.contig.as_deref().unwrap_or("*");
        if !contigs.contains(&c) {
            contigs.push(c);
        }
    }
    for c in &contigs {
        x = cv.put(y, x, c, contig_style(c)) + 1;
    }
    let mut last = x.saturating_sub(2);
    if contigs.len() == 1 {
        let start = shown.iter().map(|r| r.pos).min().unwrap_or(0);
        last = cv.put(
            y,
            x.saturating_sub(1),
            &format!(":{}", thousands(start)),
            faint(),
        ) - 1;
    }
    if let Some(igv) = &opts.igv {
        let loci = crate::igv::loci(t);
        if !loci.is_empty() {
            let url = igv.url_many(&loci);
            let name = short_name(&t.name);
            cv.link(y, 0, name.width().saturating_sub(1), url.clone());
            let start = NAME + 25 + GLYPH;
            if last > start {
                cv.link(y, start, last.min(cv.width() - 1), url);
            }
        }
    }
    cv
}
