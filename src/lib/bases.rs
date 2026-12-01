//! Base by base: each read's bases at their reference positions, wrapped to the width.
//!
//! Matching bases are dim in the template's color, so mismatches, indels and
//! clips stand out. No reference is needed: where a read matches, its base is
//! the reference base.

use std::collections::{BTreeMap, HashSet};

use ratatui_core::style::Color;

use crate::canvas::Canvas;
use crate::frame::divider;
use crate::glyphs::{
    PURPLE, base_style, bold, dim, faint, fg, qual_stats, qual_style, spark, thousands,
};
use crate::record::{Kind, Op, Record};
use crate::template::Template;
use crate::view::record_label;

/// Left margin for read labels, matching the lanes above.
const X0: usize = 11;
/// Alignments closer than this on one contig wrap together.
const JOIN: u64 = 300;
/// Reference bases shown either side of the alignments.
const PAD: u64 = 5;

/// What a read shows at one reference position.
#[derive(Clone, Copy)]
enum Cell {
    Base {
        base: u8,
        qual: Option<u8>,
        mismatch: bool,
        clipped: bool,
    },
    Deleted,
    Skipped,
}

struct Lane<'a> {
    record: &'a Record,
    cells: BTreeMap<u64, Cell>,
    /// Inserted bases, keyed by the reference position they precede.
    insertions: BTreeMap<u64, Vec<u8>>,
}

fn lane(record: &Record) -> Lane<'_> {
    let mismatches: HashSet<u64> = record
        .mismatches()
        .into_iter()
        .map(|(pos, _)| pos)
        .collect();
    let mut cells = BTreeMap::new();
    let mut insertions = BTreeMap::new();
    let (mut r, mut q) = (record.pos, 0usize);
    let base_at = |q: usize| record.seq.get(q).copied();
    let qual_at = |q: usize| record.qual.get(q).copied();
    let leading_clip = record
        .cigar
        .iter()
        .take_while(|(_, op)| matches!(op, Op::HardClip | Op::SoftClip))
        .filter(|(_, op)| *op == Op::SoftClip)
        .map(|(n, _)| u64::from(*n))
        .sum::<u64>();
    let mut seen_aligned = false;
    for &(n, op) in &record.cigar {
        let n64 = u64::from(n);
        let n_us = usize::try_from(n).unwrap_or(0);
        match op {
            Op::SoftClip => {
                let start = if seen_aligned {
                    r
                } else {
                    r.saturating_sub(leading_clip)
                };
                for i in 0..n_us {
                    let pos = start + i as u64;
                    if let (Some(base), true) = (base_at(q + i), pos > 0) {
                        cells.insert(
                            pos,
                            Cell::Base {
                                base,
                                qual: qual_at(q + i),
                                mismatch: false,
                                clipped: true,
                            },
                        );
                    }
                }
                q += n_us;
            }
            Op::Match | Op::SeqMatch | Op::SeqMismatch => {
                seen_aligned = true;
                for i in 0..n_us {
                    let pos = r + i as u64;
                    let base = base_at(q + i).unwrap_or(b'=');
                    let mismatch = mismatches.contains(&pos) || op == Op::SeqMismatch;
                    cells.insert(
                        pos,
                        Cell::Base {
                            base,
                            qual: qual_at(q + i),
                            mismatch,
                            clipped: false,
                        },
                    );
                }
                r += n64;
                q += n_us;
            }
            Op::Insertion => {
                let bases: Vec<u8> = (q..q + n_us).filter_map(base_at).collect();
                insertions.insert(r, bases);
                q += n_us;
            }
            Op::Deletion => {
                for pos in r..r + n64 {
                    cells.insert(pos, Cell::Deleted);
                }
                r += n64;
            }
            Op::Skip => {
                for pos in r..r + n64 {
                    cells.insert(pos, Cell::Skipped);
                }
                r += n64;
            }
            Op::HardClip | Op::Pad => {}
        }
    }
    Lane {
        record,
        cells,
        insertions,
    }
}

/// Stretches of one contig to draw, each `(contig, first, last)`, joining nearby alignments.
fn stretches(records: &[&Record]) -> Vec<(String, u64, u64)> {
    let mut spans: Vec<(String, u64, u64)> = records
        .iter()
        .filter_map(|r| Some((r.contig.clone()?, r.pos, r.end())))
        .collect();
    spans.sort();
    let mut out: Vec<(String, u64, u64)> = Vec::new();
    for (contig, lo, hi) in spans {
        match out.last_mut() {
            Some(last) if last.0 == contig && lo <= last.2 + JOIN => last.2 = last.2.max(hi),
            _ => out.push((contig, lo, hi)),
        }
    }
    for s in &mut out {
        s.1 = s.1.saturating_sub(PAD).max(1);
        s.2 += PAD;
    }
    out
}

/// An axis under labels: a tick at every tenth base, labeled where the labels fit,
/// the first in full and the rest as offsets from it.
fn ruler(cv: &mut Canvas, contig: &str, lo: u64, hi: u64, first: bool) {
    let (labels, axis) = (cv.row(), cv.row());
    if first {
        cv.put(labels, 2, contig, bold());
    }
    let span = usize::try_from(hi - lo).unwrap_or(0) + 1;
    cv.put(axis, X0, &"─".repeat(span), faint());
    let mut anchor: Option<u64> = None;
    let mut free = X0;
    for pos in (lo..=hi).filter(|p| p % 10 == 0) {
        let x = X0 + usize::try_from(pos - lo).unwrap_or(0);
        cv.put(axis, x, "┴", faint());
        let text = match anchor {
            None => thousands(pos),
            Some(a) => format!("+{}", pos - a),
        };
        let start = x.saturating_sub(text.len() / 2).max(X0);
        if start >= free && start + text.len() <= cv.width().saturating_sub(2) {
            let style = if anchor.is_none() {
                bold().fg(Color::DarkGray)
            } else {
                faint()
            };
            free = cv.put(labels, start, &text, style) + 2;
            anchor.get_or_insert(pos);
        }
    }
}

/// The bases section of a template: every primary and supplementary alignment, base by base.
pub fn section(cv: &mut Canvas, t: &Template, color: Color) {
    let records: Vec<&Record> = t
        .records
        .iter()
        .filter(|r| r.is_mapped() && r.kind() != Kind::Secondary)
        .collect();
    if records.is_empty() {
        return;
    }
    let lanes: Vec<Lane> = records.iter().map(|r| lane(r)).collect();
    let cols = cv.width().saturating_sub(X0 + 2).max(10) as u64;
    divider(cv, "bases");
    for (contig, lo, hi) in stretches(&records) {
        let mut start = lo;
        while start <= hi {
            let end = (start + cols - 1).min(hi);
            ruler(cv, &contig, start, end, start == lo);
            for l in lanes.iter().filter(|l| {
                l.record.contig.as_deref() == Some(contig.as_str())
                    && l.cells.range(start..=end).next().is_some()
            }) {
                draw(cv, l, start, end, color);
            }
            start = end + 1;
        }
    }
}

fn draw(cv: &mut Canvas, l: &Lane, start: u64, end: u64, color: Color) {
    let col = |pos: u64| X0 + usize::try_from(pos - start).unwrap_or(0);
    let inserted: Vec<(&u64, &Vec<u8>)> = l.insertions.range(start..=end).collect();
    if !inserted.is_empty() {
        let y = cv.row();
        let mut free = 0;
        for (pos, bases) in inserted {
            let x = col(*pos);
            let x = cv.put(y, x.max(free), "▾", bold().fg(PURPLE));
            let text = String::from_utf8_lossy(bases).into_owned();
            free = cv.put(y, x, &text, fg(PURPLE)) + 1;
        }
    }
    let y = cv.row();
    let secondary_style = |s| {
        if l.record.kind() == Kind::Supplementary {
            dim(s)
        } else {
            s
        }
    };
    cv.put(y, 2, &record_label(l.record), secondary_style(bold()));
    let (median, top) = qual_stats(&l.record.qual);
    let has_quals = !l.record.qual.is_empty();
    let q_row = has_quals.then(|| cv.row());
    for (&pos, cell) in l.cells.range(start..=end) {
        let x = col(pos);
        match *cell {
            Cell::Base {
                base,
                qual,
                mismatch,
                clipped,
            } => {
                let (text, style) = if clipped {
                    (
                        char::from(base.to_ascii_lowercase()).to_string(),
                        dim(faint()),
                    )
                } else if mismatch {
                    (char::from(base).to_string(), base_style(base))
                } else {
                    (char::from(base).to_string(), dim(fg(color)))
                };
                cv.put(y, x, &text, style);
                if let (Some(row), Some(q)) = (q_row, qual) {
                    let style = if clipped {
                        dim(faint())
                    } else {
                        qual_style(f64::from(q), median)
                    };
                    cv.put(row, x, spark(f64::from(q), top), style);
                }
            }
            Cell::Deleted => {
                cv.put(y, x, "─", bold().fg(Color::Red));
            }
            Cell::Skipped => {
                cv.put(y, x, "┄", faint());
            }
        }
    }
    let arrow = if l.record.is_reverse() { "◀" } else { "▶" };
    cv.put(y, X0 - 2, arrow, fg(color));
}
