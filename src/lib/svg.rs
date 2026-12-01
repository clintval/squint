//! Templates as SVG, in the style of the unmux README diagrams.
//!
//! The same layout as the terminal view, drawn with sub-pixel precision:
//! bars for aligned bases, I-beams for insertions, thin red lines for
//! deletions, dashed and dotted stubs for soft and hard clips, a quality trace
//! under each read and MAPQ as a pie.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use crate::glyphs::{compact, human_bp, thousands};
use crate::layout::{Panel, Placed, SV_MIN, extent, panels, tick_step};
use crate::record::{Kind, Mate, Op, Record};
use crate::template::{Orientation, Template};
use crate::view::Options;

const W: f64 = 820.0;
const W_PX: usize = 820;
const LEFT: usize = 120;
const RIGHT: usize = 90;
const LANE: f64 = 32.0;
const STRIP: f64 = 9.0;

/// Which colors to draw with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum Theme {
    /// Light, switching to dark when the viewer prefers it.
    Auto,
    Light,
    Dark,
}

const LIGHT: &str = r"
    text { font-family: Helvetica, Arial, sans-serif; }
    .head { fill: #57606a; font-size: 13px; font-weight: 700; }
    .ink { fill: #57606a; font-size: 12px; }
    .tick { fill: #8c8b86; font-family: ui-monospace, SFMono-Regular, Menlo, monospace; font-size: 10px; }
    .axis { stroke: #8c8b86; stroke-width: 1; fill: none; }
    .base { font-family: ui-monospace, SFMono-Regular, Menlo, monospace; font-size: 11px; font-weight: 700; }
    .fr { fill: #2a78d6; } .fr-text { fill: #2a78d6; } .fr-line { stroke: #2a78d6; fill: none; stroke-width: 1.5; }
    .rf { fill: #bf8700; } .rf-text { fill: #bf8700; } .rf-line { stroke: #bf8700; fill: none; stroke-width: 1.5; }
    .tandem { fill: #8250df; } .tandem-text { fill: #8250df; } .tandem-line { stroke: #8250df; fill: none; stroke-width: 1.5; }
    .inter { fill: #1b7c83; } .inter-text { fill: #1b7c83; } .inter-line { stroke: #1b7c83; fill: none; stroke-width: 1.5; }
    .single { fill: #57606a; } .single-text { fill: #57606a; } .single-line { stroke: #57606a; fill: none; stroke-width: 1.5; }
    .sec { fill: #8c8b86; fill-opacity: 0.5; } .sec-line { stroke: #8c8b86; fill: none; stroke-width: 1.5; }
    .clip { fill-opacity: 0.08; stroke-dasharray: 2 2; stroke-width: 1; }
    .hardclip { fill: none; stroke: #8c8b86; stroke-width: 1; stroke-dasharray: 1 2; }
    .skip { stroke-dasharray: 3 3; stroke-width: 1; }
    .deletion { stroke: #cf222e; stroke-width: 1.5; fill: none; }
    .del-text { fill: #cf222e; font-weight: 700; }
    .ghost { fill: none; stroke-dasharray: 4 3; stroke-width: 1.2; }
    .overlap { fill: #2a78d6; fill-opacity: 0.07; }
    .ins { stroke: #8250df; stroke-width: 2; fill: none; }
    .ins-text { fill: #8250df; font-size: 10px; font-weight: 700; }
    .qual { fill: none; stroke: #8c8b86; stroke-width: 0.8; }
    .diff { fill: #cf222e; }
    .meth { fill: #cf222e; } .unmeth { fill: #0969da; }
    .pie-ring { fill: none; stroke-width: 1.2; }
    .mq-hi { fill: #1a7f37; } .mq-mid { fill: #bf8700; } .mq-lo { fill: #cf222e; }
    .mq-hi-ring { stroke: #1a7f37; } .mq-mid-ring { stroke: #bf8700; } .mq-lo-ring { stroke: #cf222e; }
    .mm-A { fill: #1a7f37; } .mm-C { fill: #0969da; } .mm-G { fill: #bc4c00; } .mm-T { fill: #cf222e; } .mm-N { fill: #8c8b86; }
    .chip-x { fill: #ff87af; } .chip-y { fill: #0969da; } .chip-m { fill: #cf222e; } .chip-n { fill: #d0d7de; }
    .chip-text { fill: #ffffff; font-size: 11px; font-weight: 700; }
    .chip-n-text { fill: #57606a; font-size: 11px; font-weight: 700; }
    .seq { fill: #2a78d6; } .bc { fill: #12875c; } .umi { fill: #8250df; }
";

const DARK: &str = r"
      .head, .ink { fill: #c9d1d9; }
      .tick { fill: #8b949e; }
      .axis { stroke: #8b949e; }
      .fr { fill: #388bfd; } .fr-text { fill: #79c0ff; } .fr-line { stroke: #79c0ff; }
      .rf { fill: #d29922; } .rf-text { fill: #e3b341; } .rf-line { stroke: #e3b341; }
      .tandem { fill: #8957e5; } .tandem-text { fill: #d2a8ff; } .tandem-line { stroke: #d2a8ff; }
      .inter { fill: #39c5cf; } .inter-text { fill: #56d4dd; } .inter-line { stroke: #56d4dd; }
      .single { fill: #8b949e; } .single-text { fill: #c9d1d9; } .single-line { stroke: #c9d1d9; }
      .overlap { fill: #388bfd; fill-opacity: 0.12; }
      .ins { stroke: #d2a8ff; } .ins-text { fill: #d2a8ff; }
      .deletion { stroke: #ff7b72; } .del-text { fill: #ff7b72; }
      .qual { stroke: #8b949e; }
      .diff, .meth { fill: #ff7b72; } .unmeth { fill: #79c0ff; }
      .mq-hi { fill: #3fb950; } .mq-mid { fill: #d29922; } .mq-lo { fill: #ff7b72; }
      .mq-hi-ring { stroke: #3fb950; } .mq-mid-ring { stroke: #d29922; } .mq-lo-ring { stroke: #ff7b72; }
      .mm-A { fill: #3fb950; } .mm-C { fill: #79c0ff; } .mm-G { fill: #ffa657; } .mm-T { fill: #ff7b72; }
      .chip-y { fill: #388bfd; } .chip-m { fill: #da3633; } .chip-n { fill: #30363d; } .chip-n-text { fill: #c9d1d9; }
      .seq { fill: #79c0ff; } .bc { fill: #56d364; } .umi { fill: #d2a8ff; }
";

fn style(theme: Theme) -> String {
    match theme {
        Theme::Auto => {
            format!(
                "<style>{LIGHT}    @media (prefers-color-scheme: dark) {{{DARK}    }}\n</style>"
            )
        }
        Theme::Light => format!("<style>{LIGHT}</style>"),
        Theme::Dark => format!("<style>{LIGHT}{DARK}</style>"),
    }
}

fn background(theme: Theme) -> &'static str {
    match theme {
        Theme::Dark => "#0d1117",
        _ => "#ffffff",
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn signed(n: u64) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

// Coordinates are far below 2^52, so float conversion is exact enough for drawing.
#[allow(clippy::cast_precision_loss)]
fn x_of(p: &Panel, pos: f64) -> f64 {
    p.x0 as f64 + (pos - p.lo as f64) / (p.hi - p.lo + 1) as f64 * (p.x1 - p.x0 + 1) as f64
}

#[allow(clippy::cast_precision_loss)]
fn px(p: &Panel, pos: i64) -> f64 {
    x_of(p, pos as f64)
}

fn class_of(orientation: Orientation) -> &'static str {
    match orientation {
        Orientation::Fr => "fr",
        Orientation::Rf => "rf",
        Orientation::Ff | Orientation::Rr => "tandem",
        Orientation::Inter => "inter",
        Orientation::Single
        | Orientation::Orphan
        | Orientation::Unknown
        | Orientation::Unmapped => "single",
    }
}

fn chip_class(contig: &str) -> (&'static str, &'static str) {
    match contig.strip_prefix("chr").unwrap_or(contig) {
        "X" => ("chip-x", "chip-text"),
        "Y" => ("chip-y", "chip-text"),
        "M" | "MT" => ("chip-m", "chip-text"),
        _ => ("chip-n", "chip-n-text"),
    }
}

/// One template drawn as SVG elements, and its height.
struct Drawing {
    body: String,
    height: f64,
}

/// Height of the name and summary line atop each drawing.
const HEAD: f64 = 24.0;

/// A standalone SVG of `templates`, stacked top to bottom.
pub fn document(templates: &[Template], opts: &Options, theme: Theme) -> String {
    render(templates, opts, theme, true)
}

/// A template's drawing without its name and summary line, for under a text title.
pub fn untitled(template: &Template, opts: &Options, theme: Theme) -> String {
    render(std::slice::from_ref(template), opts, theme, false)
}

fn render(templates: &[Template], opts: &Options, theme: Theme, titled: bool) -> String {
    let drawings: Vec<Drawing> = templates
        .iter()
        .map(|t| {
            let d = drawing(t, opts, !titled);
            if titled || t.is_unmapped() {
                return d;
            }
            Drawing {
                body: format!(r#"<g transform="translate(0,-{HEAD})">{}</g>"#, d.body),
                height: d.height - HEAD,
            }
        })
        .collect();
    let height: f64 = drawings.iter().map(|d| d.height).sum::<f64>().max(1.0);
    let mut out = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{W}" height="{height:.0}" viewBox="0 0 {W} {height:.0}" role="img">"#
    );
    let names: Vec<&str> = templates.iter().map(|t| t.name.as_str()).collect();
    let _ = write!(
        out,
        "<title>{}</title>{}",
        escape(&names.join(", ")),
        style(theme)
    );
    // Inline images stay transparent so the terminal's own background shows through.
    if theme != Theme::Auto && titled {
        let _ = write!(
            out,
            r#"<rect width="100%" height="100%" fill="{}"/>"#,
            background(theme)
        );
    }
    let mut y = 0.0;
    for d in drawings {
        let _ = write!(out, r#"<g transform="translate(0,{y:.0})">{}</g>"#, d.body);
        y += d.height;
    }
    out.push_str("</svg>\n");
    out
}

/// One template's drawing; `inline` leaves out the MAPQ column, which the text rows below repeat.
fn drawing(t: &Template, opts: &Options, inline: bool) -> Drawing {
    if t.is_unmapped() {
        return card(t, opts);
    }
    let orientation = t.orientation();
    let cls = class_of(orientation);
    let right = if inline { 24 } else { RIGHT };
    let plot_w = W_PX - LEFT - right;
    let placed: Vec<Placed> = t
        .records
        .iter()
        .filter(|r| r.is_mapped())
        .map(|r| Placed::new(r, opts.mods.as_deref()))
        .collect();
    let mut spans: Vec<(String, i64, i64)> = placed
        .iter()
        .map(|p| {
            let (lo, hi) = extent(p.record);
            (p.contig().to_string(), lo, hi)
        })
        .collect();
    for ph in &t.phantoms {
        spans.push((ph.contig.clone(), signed(ph.pos), signed(ph.end())));
    }
    let panels = panels(&spans, LEFT, plot_w);

    let mut back = String::new();
    let mut s = String::new();
    header(&mut s, t, orientation, cls);
    let ay = 40.0;
    axis(&mut s, &panels, ay);

    let mut lanes: BTreeMap<(bool, usize, Mate), Vec<&Placed>> = BTreeMap::new();
    for (i, p) in placed.iter().enumerate() {
        let secondary = p.record.kind() == Kind::Secondary;
        let key = (secondary, if secondary { i } else { 0 }, p.record.mate());
        lanes.entry(key).or_default().push(p);
    }
    for ph in &t.phantoms {
        lanes.entry((false, 0, ph.mate)).or_default();
    }
    let mut y = 76.0;
    let mut lane_ys: Vec<(Mate, f64)> = Vec::new();
    for ((secondary, _, mate), members) in &lanes {
        let in_panel: Vec<(&Placed, &Panel)> = members
            .iter()
            .filter_map(|p| p.panel(&panels).map(|panel| (*p, panel)))
            .collect();
        if !*secondary && in_panel.len() > 1 {
            y += 14.0;
        }
        let _ = write!(
            s,
            r#"<text class="head" x="{}" y="{}" text-anchor="end">{}</text>"#,
            LEFT - 40,
            y + 5.0,
            mate.label()
        );
        let ghost =
            !*secondary && in_panel.is_empty() && t.phantoms.iter().any(|ph| ph.mate == *mate);
        if *secondary || ghost {
            let _ = write!(
                s,
                r#"<text class="ink" x="{}" y="{}" text-anchor="end">{}</text>"#,
                LEFT - 40,
                y + 15.0,
                if ghost { "mate" } else { "secondary" }
            );
        }
        if !*secondary {
            lane_ys.push((*mate, y));
            junction(&mut s, &in_panel, y, cls);
        }
        let mut strips = 0.0;
        for (k, (p, panel)) in in_panel.iter().enumerate() {
            let kc = if *secondary { "sec" } else { cls };
            strips = f64::max(strips, alignment(&mut s, p, panel, y, kc, opts, k == 0));
        }
        for ph in t
            .phantoms
            .iter()
            .filter(|ph| ph.mate == *mate && !*secondary)
        {
            if let Some(panel) = panels
                .iter()
                .find(|p| p.contains(&ph.contig, signed(ph.pos)))
            {
                let (x0, x1) = (px(panel, signed(ph.pos)), px(panel, signed(ph.end()) + 1));
                let (tip, tail, dx) = if ph.reverse {
                    (x0, x1, 6.0)
                } else {
                    (x1, x0, -6.0)
                };
                let _ = write!(
                    s,
                    r#"<path class="ghost {cls}-line" d="M{tail:.1} {y} H{:.1}"/><path class="{cls}-line" fill="none" stroke-width="1.2" d="M{:.1} {:.1} L{tip:.1} {y} L{:.1} {:.1}"/>"#,
                    tip + dx,
                    tip + dx,
                    y - 4.0,
                    tip + dx,
                    y + 4.0
                );
            }
        }
        let shown = if inline { 0 } else { in_panel.len() };
        for (k, (p, _)) in in_panel.iter().take(shown).enumerate() {
            // Lanes hold a handful of alignments.
            #[allow(clippy::cast_precision_loss)]
            let gx = (W_PX - RIGHT + 20) as f64 + k as f64 * if shown > 2 { 16.0 } else { 34.0 };
            pie(&mut s, gx, y, p.record.mapq, shown <= 2);
        }
        y += LANE + strips;
    }
    if orientation == Orientation::Fr {
        overlap(&mut back, &mut s, t, &panels, &lane_ys, cls);
    }
    if !inline {
        let _ = write!(
            s,
            r#"<text class="ink" x="{}" y="{}">MAPQ</text>"#,
            W_PX - RIGHT + 20,
            ay + 16.0
        );
    }
    Drawing {
        body: back + &s,
        height: y - LANE + 30.0,
    }
}

fn plural(n: usize, word: &str) -> String {
    if n == 1 {
        format!("1 {word}")
    } else {
        format!("{n} {word}s")
    }
}

fn header(s: &mut String, t: &Template, orientation: Orientation, cls: &str) {
    let mut right = format!(
        r#"<tspan class="{cls}-text" font-weight="700">{}</tspan>"#,
        orientation.label()
    );
    if let Some((size, from_tlen)) = t.insert_size() {
        let _ = write!(
            right,
            "  ·  {} bp insert{}",
            thousands(size),
            if from_tlen { " (TLEN)" } else { "" }
        );
    }
    let _ = write!(right, "  ·  {}", plural(t.records.len(), "record"));
    let _ = write!(
        s,
        r#"<text class="head" x="16" y="18">{}</text><text class="ink" x="{}" y="18" text-anchor="end">{right}</text>"#,
        escape(&t.name),
        W - 16.0
    );
}

// Panel widths and label lengths are small; float math only places text.
#[allow(clippy::cast_precision_loss)]
fn axis(s: &mut String, panels: &[Panel], ay: f64) {
    for (i, p) in panels.iter().enumerate() {
        let (x0, x1) = (p.x0 as f64, p.x1 as f64 + 1.0);
        let gap = |a: &Panel, b: &Panel| f64::midpoint(a.x1 as f64 + 1.0, b.x0 as f64);
        let from = i.checked_sub(1).map_or(x0, |j| gap(&panels[j], p) + 3.0);
        let to = panels.get(i + 1).map_or(x1, |next| gap(p, next) - 3.0);
        let _ = write!(s, r#"<path class="axis" d="M{from:.1} {ay} H{to:.1}"/>"#);
        let step = tick_step(p.bases_per_col(), 60);
        let mut tick = (p.lo.div_euclid(step) + 1) * step;
        let (mut anchor, mut last_right) = (None, f64::MIN);
        let mut labels = String::new();
        while tick < p.hi {
            let x = px(p, tick);
            let _ = write!(s, r#"<path class="axis" d="M{x:.1} {ay} V{}"/>"#, ay + 5.0);
            let text = match anchor {
                None => thousands(u64::try_from(tick).unwrap_or(0)),
                Some(a) => format!("+{}", thousands(u64::try_from(tick - a).unwrap_or(0))),
            };
            let half = text.len() as f64 * 3.1;
            let floor = if i == 0 { x0 - 40.0 } else { x0 - 4.0 };
            if x - half > (last_right + 8.0).max(floor) && x + half < x1 + 4.0 {
                let _ = write!(labels, r#"<tspan x="{x:.1}">{text}</tspan>"#);
                anchor.get_or_insert(tick);
                last_right = x + half;
            }
            tick += step;
        }
        if labels.is_empty() {
            let mid = i64::midpoint(p.lo, p.hi);
            let text = thousands(u64::try_from(mid).unwrap_or(0));
            if text.len() as f64 * 6.2 < x1 - x0 {
                let _ = write!(labels, r#"<tspan x="{:.1}">{text}</tspan>"#, px(p, mid));
            }
        }
        let _ = write!(
            s,
            r#"<text class="tick" y="{}" text-anchor="middle">{labels}</text>"#,
            ay - 5.0
        );
        let (chip, text_class) = chip_class(&p.contig);
        let chip_w = 9.0 + 7.0 * p.contig.len() as f64;
        let _ = write!(
            s,
            r#"<rect class="{chip}" x="{x0:.1}" y="{}" width="{chip_w:.0}" height="15" rx="7.5"/><text class="{text_class}" x="{:.1}" y="{}" text-anchor="middle">{}</text>"#,
            ay + 4.0,
            x0 + chip_w / 2.0,
            ay + 15.0,
            escape(&p.contig)
        );
        if let Some(next) = panels.get(i + 1) {
            let bx = f64::midpoint(x1, next.x0 as f64);
            let _ = write!(
                s,
                r#"<path class="axis" d="M{:.1} {} l6 -8 M{:.1} {} l6 -8"/>"#,
                bx - 6.0,
                ay + 4.0,
                bx,
                ay + 4.0
            );
            if next.contig == p.contig {
                let gap = human_bp(u64::try_from(next.lo - p.hi).unwrap_or(0));
                let _ = write!(
                    s,
                    r#"<text class="tick" x="{bx:.1}" y="{}" text-anchor="middle">{gap}</text>"#,
                    ay - 5.0
                );
            }
        }
    }
}

/// Draw one alignment on a lane centered at `y`; returns the height of its strips.
fn alignment(
    s: &mut String,
    p: &Placed,
    panel: &Panel,
    y: f64,
    kc: &str,
    opts: &Options,
    label_strips: bool,
) -> f64 {
    let record = p.record;
    let (dense, big) = (p.is_dense(panel), panel.big_deletion());
    // Past a few bases per pixel, text labels on 1 bp events only clutter the bar.
    let labels = panel.bases_per_col() <= 2.5;
    let worth_label = |len: u64| labels || len >= 10;
    let mut run: Option<(f64, f64)> = None;
    let flush = |s: &mut String, run: &mut Option<(f64, f64)>| {
        if let Some((a, b)) = run.take() {
            let _ = write!(
                s,
                r#"<rect class="{kc}" x="{a:.1}" y="{:.1}" width="{:.1}" height="12"/>"#,
                y - 6.0,
                b - a
            );
        }
    };
    for seg in &p.segments {
        let (x0, x1) = (px(panel, seg.r0), px(panel, seg.r1 + 1));
        let merged = seg.op == Op::Match || (seg.op == Op::Deletion && dense && seg.len < big);
        if merged {
            run = Some((run.map_or(x0, |r| r.0), x1));
            continue;
        }
        if seg.op == Op::Insertion && dense && seg.len < SV_MIN {
            continue;
        }
        flush(s, &mut run);
        let shown = u64::try_from(seg.r1 - seg.r0 + 1).unwrap_or(0);
        match seg.op {
            Op::SoftClip => {
                let _ = write!(
                    s,
                    r#"<rect class="clip {kc}-line" x="{x0:.1}" y="{:.1}" width="{:.1}" height="11"/>"#,
                    y - 5.5,
                    x1 - x0
                );
                if seg.len > shown {
                    let _ = write!(
                        s,
                        r#"<text class="tick" x="{:.1}" y="{:.1}" text-anchor="middle">{}</text>"#,
                        f64::midpoint(x0, x1),
                        y + 3.5,
                        compact(seg.len)
                    );
                }
            }
            Op::HardClip => {
                let _ = write!(
                    s,
                    r#"<rect class="hardclip" x="{x0:.1}" y="{:.1}" width="{:.1}" height="11"/><text class="tick" x="{:.1}" y="{:.1}" text-anchor="middle">{}</text>"#,
                    y - 5.5,
                    x1 - x0,
                    f64::midpoint(x0, x1),
                    y + 3.5,
                    compact(seg.len)
                );
            }
            Op::Deletion => {
                let _ = write!(s, r#"<path class="deletion" d="M{x0:.1} {y} H{x1:.1}"/>"#);
                if worth_label(seg.len) {
                    let _ = write!(
                        s,
                        r#"<text class="tick del-text" x="{:.1}" y="{:.1}" text-anchor="middle">{}</text>"#,
                        f64::midpoint(x0, x1),
                        y - 9.0,
                        compact(seg.len)
                    );
                }
            }
            Op::Skip => {
                let _ = write!(
                    s,
                    r#"<path class="{kc}-line skip" d="M{x0:.1} {y} H{x1:.1}"/>"#
                );
            }
            Op::Insertion => {
                let _ = write!(
                    s,
                    r#"<path class="ins" d="M{x0:.1} {:.1} V{:.1} M{:.1} {:.1} h6 M{:.1} {:.1} h6"/>"#,
                    y - 9.0,
                    y + 9.0,
                    x0 - 3.0,
                    y - 9.0,
                    x0 - 3.0,
                    y + 9.0
                );
                if worth_label(seg.len) {
                    let _ = write!(
                        s,
                        r#"<text class="ins-text" x="{x0:.1}" y="{:.1}" text-anchor="middle">{}</text>"#,
                        y - 12.0,
                        compact(seg.len)
                    );
                }
            }
            _ => {}
        }
    }
    flush(s, &mut run);
    let (lo, hi) = (
        px(panel, signed(record.pos)),
        px(panel, signed(record.end()) + 1),
    );
    if record.is_reverse() {
        let _ = write!(
            s,
            r#"<path class="{kc}" d="M{lo:.1} {:.1} l-7 6 l7 6 z"/>"#,
            y - 6.0
        );
    } else {
        let _ = write!(
            s,
            r#"<path class="{kc}" d="M{hi:.1} {:.1} l7 6 l-7 6 z"/>"#,
            y - 6.0
        );
    }
    if !dense {
        for &(pos, base) in &p.mismatches {
            let b = char::from(base);
            let b = if "ACGT".contains(b) { b } else { 'N' };
            let (a, z) = (px(panel, signed(pos)), px(panel, signed(pos) + 1));
            let _ = write!(
                s,
                r#"<rect class="mm-{b}" x="{:.1}" y="{:.1}" width="{:.1}" height="12"/>"#,
                a - 0.5,
                y - 6.0,
                (z - a).max(2.0)
            );
            if labels {
                let _ = write!(
                    s,
                    r#"<text class="base mm-{b}" x="{:.1}" y="{:.1}" text-anchor="middle">{b}</text>"#,
                    f64::midpoint(a, z),
                    y - 9.0
                );
            }
        }
    }
    let mut bins: BTreeMap<i64, u8> = BTreeMap::new();
    for seg in p
        .segments
        .iter()
        .filter(|g| matches!(g.op, Op::Match | Op::SoftClip))
    {
        for (i, r) in (seg.r0..=seg.r1).enumerate() {
            if let Some(&q) = record.qual.get(seg.q0 + i) {
                // Half-pixel bins of a drawing a few hundred pixels wide.
                #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
                let bin = (x_of(panel, r as f64 + 0.5) * 2.0) as i64;
                let e = bins.entry(bin).or_insert(q);
                *e = (*e).min(q);
            }
        }
    }
    if !bins.is_empty() {
        let (_, top) = crate::glyphs::qual_stats(&record.qual);
        // Bins and qualities are small numbers.
        #[allow(clippy::cast_precision_loss)]
        let points: Vec<String> = bins
            .iter()
            .map(|(b, q)| {
                format!(
                    "{:.1},{:.1}",
                    *b as f64 / 2.0,
                    y + 17.0 - (f64::from(*q) / top).min(1.0) * 8.0
                )
            })
            .collect();
        let _ = write!(
            s,
            r#"<polyline class="qual" points="{}"/>"#,
            points.join(" ")
        );
    }
    let mut strip_y = y + 21.0;
    let mods = p.mod_columns(panel);
    if label_strips && (dense || !mods.is_empty()) {
        let _ = write!(
            s,
            r#"<text class="tick" x="{}" y="{:.1}" text-anchor="end">qual</text>"#,
            LEFT - 40,
            y + 17.0
        );
    }
    if dense {
        if label_strips {
            let _ = write!(
                s,
                r#"<text class="tick" x="{}" y="{:.1}" text-anchor="end">diff</text>"#,
                LEFT - 40,
                strip_y + 6.0
            );
        }
        for (c, rate) in p.divergence(panel) {
            let _ = write!(
                s,
                r#"<rect class="diff" x="{c}" y="{strip_y:.1}" width="1.2" height="6" fill-opacity="{:.2}"/>"#,
                (rate / 0.15).min(1.0)
            );
        }
        strip_y += STRIP;
    }
    for (label, columns) in &mods {
        if label_strips {
            let _ = write!(
                s,
                r#"<text class="tick" x="{}" y="{:.1}" text-anchor="end">{}</text>"#,
                LEFT - 40,
                strip_y + 6.0,
                escape(label)
            );
        }
        for (c, prob) in columns {
            let class = if *prob >= opts.mod_threshold {
                "meth"
            } else {
                "unmeth"
            };
            let _ = write!(
                s,
                r#"<rect class="{class}" x="{c}" y="{strip_y:.1}" width="1.2" height="6"/>"#
            );
        }
        strip_y += STRIP;
    }
    strip_y - (y + 21.0)
}

fn pie(s: &mut String, gx: f64, y: f64, mapq: u8, number: bool) {
    let class = match mapq {
        0..=9 => "mq-lo",
        10..=29 => "mq-mid",
        _ => "mq-hi",
    };
    let (cx, r) = (gx + 6.0, 6.0);
    let frac = f64::from(mapq.min(60)) / 60.0;
    let _ = write!(
        s,
        r#"<circle class="pie-ring {class}-ring" cx="{cx}" cy="{y}" r="{r}"/>"#
    );
    if frac >= 1.0 {
        let _ = write!(s, r#"<circle class="{class}" cx="{cx}" cy="{y}" r="{r}"/>"#);
    } else if frac > 0.0 {
        let angle = frac * std::f64::consts::TAU;
        let (ex, ey) = (cx + r * angle.sin(), y - r * angle.cos());
        let _ = write!(
            s,
            r#"<path class="{class}" d="M{cx} {y} V{} A{r} {r} 0 {} 1 {ex:.2} {ey:.2} Z"/>"#,
            y - r,
            i32::from(frac > 0.5)
        );
    }
    if number {
        let _ = write!(
            s,
            r#"<text class="tick" x="{}" y="{:.1}">{mapq}</text>"#,
            gx + 15.0,
            y + 3.5
        );
    }
}

fn overlap(
    back: &mut String,
    s: &mut String,
    t: &Template,
    panels: &[Panel],
    lane_ys: &[(Mate, f64)],
    cls: &str,
) {
    let (Some(a), Some(b)) = (t.primary(Mate::R1), t.primary(Mate::R2)) else {
        return;
    };
    if !(a.is_mapped() && b.is_mapped()) || a.contig != b.contig {
        return;
    }
    let (lo, hi) = (a.pos.max(b.pos), a.end().min(b.end()));
    if hi <= lo {
        return;
    }
    let Some(p) = panels
        .iter()
        .find(|p| p.contains(a.contig.as_deref().unwrap_or("*"), signed(lo)))
    else {
        return;
    };
    let ys: Vec<f64> = lane_ys.iter().map(|(_, y)| *y).collect();
    let (Some(&y0), Some(&y1)) = (ys.first(), ys.last()) else {
        return;
    };
    let (x0, x1) = (px(p, signed(lo)), px(p, signed(hi) + 1));
    let _ = write!(
        back,
        r#"<rect class="overlap" x="{x0:.1}" y="{:.1}" width="{:.1}" height="{:.1}" rx="3"/>"#,
        y0 - 9.0,
        x1 - x0,
        y1 - y0 + 28.0
    );
    let _ = write!(
        s,
        r#"<path class="{cls}-line" d="M{x0:.1} {:.1} v-4 H{x1:.1} v4"/><text class="ink" x="{:.1}" y="{:.1}"><tspan class="{cls}-text" font-weight="700">{} bp</tspan> overlap</text>"#,
        y0 - 10.0,
        x1 + 6.0,
        y0 - 10.0,
        thousands(hi - lo + 1)
    );
}

fn junction(s: &mut String, parts: &[(&Placed, &Panel)], y: f64, cls: &str) {
    let mut parts: Vec<&(&Placed, &Panel)> = parts
        .iter()
        .filter(|(p, _)| p.record.kind() != Kind::Secondary)
        .collect();
    if parts.len() < 2 {
        return;
    }
    parts.sort_by_key(|(p, _)| p.record.query_span().0);
    for pair in parts.windows(2) {
        let ((pa, panel_a), (pb, panel_b)) = (pair[0], pair[1]);
        let (a, b): (&Record, &Record) = (pa.record, pb.record);
        let leave = if a.is_reverse() { a.pos } else { a.end() };
        let enter = if b.is_reverse() { b.end() } else { b.pos };
        let (xa, xb) = (px(panel_a, signed(leave)), px(panel_b, signed(enter)));
        let (x0, x1) = (xa.min(xb), xa.max(xb));
        let a_contig = a.contig.as_deref().unwrap_or("*");
        let b_contig = b.contig.as_deref().unwrap_or("*");
        let label = if a_contig == b_contig {
            human_bp(enter.abs_diff(leave))
        } else {
            format!("{a_contig} → {b_contig}")
        };
        let _ = write!(
            s,
            r#"<path class="{cls}-line" d="M{x0:.1} {:.1} v-4 H{x1:.1} v4" stroke-opacity="0.6"/><text class="ink" x="{:.1}" y="{:.1}" text-anchor="middle">{}</text>"#,
            y - 10.0,
            f64::midpoint(x0, x1),
            y - 17.0,
            escape(&label)
        );
    }
}

/// Unmapped templates: each read's bases with a quality trace, then its tags,
/// sequences colored and quality tags drawn as traces under them.
// Lengths and positions are small; float math only places glyphs.
#[allow(clippy::cast_precision_loss)]
fn card(t: &Template, opts: &Options) -> Drawing {
    let mut s = String::new();
    let _ = write!(
        s,
        r#"<text class="head" x="16" y="18">{}</text><text class="ink" x="{}" y="18" text-anchor="end">unmapped  ·  {}</text>"#,
        escape(&t.name),
        W - 16.0,
        plural(t.records.len(), "record")
    );
    let pitch = 7.4;
    let x0 = LEFT as f64;
    let room = 90;
    let mut y = 48.0;
    let bases = |s: &mut String, seq: &[u8], y: f64, class: &str| {
        let shown: Vec<(usize, u8)> = if seq.len() <= room {
            seq.iter().copied().enumerate().collect()
        } else {
            let k = room / 2 - 6;
            seq[..k]
                .iter()
                .copied()
                .enumerate()
                .chain(
                    seq[seq.len() - k..]
                        .iter()
                        .copied()
                        .enumerate()
                        .map(|(i, b)| (i + room - k, b)),
                )
                .collect()
        };
        for (i, b) in shown {
            if b == b'-' || b == b' ' {
                continue;
            }
            let _ = write!(
                s,
                r#"<text class="base {class}" x="{:.1}" y="{y:.1}" text-anchor="middle">{}</text>"#,
                x0 + i as f64 * pitch + pitch / 2.0,
                char::from(b)
            );
        }
        if seq.len() > room {
            let _ = write!(
                s,
                r#"<text class="tick" x="{:.1}" y="{y:.1}" text-anchor="middle">… {} bp …</text>"#,
                x0 + room as f64 * pitch / 2.0,
                thousands(seq.len() as u64)
            );
        }
    };
    let trace = |s: &mut String, quals: &[Option<u8>], y: f64| {
        let present: Vec<u8> = quals.iter().flatten().copied().collect();
        let (_, top) = crate::glyphs::qual_stats(&present);
        let cols = quals.len().min(room);
        let mut run: Vec<String> = Vec::new();
        let flush = |s: &mut String, run: &mut Vec<String>| {
            if run.len() > 1 {
                let _ = write!(s, r#"<polyline class="qual" points="{}"/>"#, run.join(" "));
            }
            run.clear();
        };
        for (j, (a, b)) in crate::values::bins(quals.len(), cols).enumerate() {
            let chunk: Vec<u8> = quals[a..b].iter().flatten().copied().collect();
            if chunk.is_empty() {
                flush(s, &mut run);
                continue;
            }
            let q = crate::layout::summarize(&chunk);
            run.push(format!(
                "{:.1},{:.1}",
                x0 + j as f64 * pitch + pitch / 2.0,
                y - (q / top).min(1.0) * 8.0
            ));
        }
        flush(s, &mut run);
    };
    for r in &t.records {
        let _ = write!(
            s,
            r#"<text class="head" x="{}" y="{:.1}" text-anchor="end">{}</text>"#,
            LEFT - 40,
            y + 4.0,
            crate::view::record_label(r)
        );
        bases(&mut s, &r.seq, y + 4.0, "seq");
        if !r.qual.is_empty() {
            let quals: Vec<Option<u8>> = r.qual.iter().map(|q| Some(*q)).collect();
            trace(&mut s, &quals, y + 16.0);
        }
        y += 34.0;
        let mut skip: Vec<String> = Vec::new();
        for f in &r.fields {
            if skip.contains(&f.tag) {
                continue;
            }
            let (label, render) = opts.label(&f.tag, f.kind);
            let _ = write!(
                s,
                r#"<text class="ink" x="{}" y="{y:.1}" text-anchor="end" font-weight="700">{}</text><text class="tick" x="{}" y="{y:.1}" text-anchor="end">{}</text>"#,
                LEFT - 40,
                escape(&f.tag),
                W - 16.0,
                escape(&label)
            );
            if render.is_sequence() {
                let class = if label.contains("UMI") { "umi" } else { "bc" };
                bases(&mut s, f.value.as_bytes(), y, class);
                let pair = opts
                    .dictionary()
                    .lookup(&f.tag, f.kind, &opts.programs)
                    .and_then(|e| e.entry.pair.clone());
                if let Some(qfield) = pair.as_deref().and_then(|q| r.field(q)) {
                    let quals: Vec<Option<u8>> = qfield
                        .value
                        .bytes()
                        .map(|b| (b != b' ').then(|| b.saturating_sub(33)))
                        .collect();
                    trace(&mut s, &quals, y + 12.0);
                    let _ = write!(
                        s,
                        r#"<text class="tick" x="{}" y="{:.1}" text-anchor="end">{}</text>"#,
                        LEFT - 40,
                        y + 12.0,
                        escape(&qfield.tag)
                    );
                    skip.push(qfield.tag.clone());
                    y += 14.0;
                }
            } else {
                let room = 78usize.saturating_sub(label.chars().count() * 6 / 5);
                let text: String = f.value.chars().take(room).collect();
                let more = if f.value.chars().count() > room {
                    "…"
                } else {
                    ""
                };
                let _ = write!(
                    s,
                    r#"<text class="tick" x="{x0:.1}" y="{y:.1}">{}{more}</text>"#,
                    escape(&text)
                );
            }
            y += 16.0;
        }
        y += 10.0;
    }
    Drawing {
        body: s,
        height: y + 10.0,
    }
}

/// Rasterize an SVG to PNG at `scale` times its size.
pub fn png(svg: &str, scale: f32) -> anyhow::Result<Vec<u8>> {
    use anyhow::Context as _;
    use resvg::{tiny_skia, usvg};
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
