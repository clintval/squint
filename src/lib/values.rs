//! Tag values drawn to fit a width: colored JSON, array sparklines, MD and SA strings.

use ratatui_core::style::{Color, Style};
use unicode_width::UnicodeWidthStr;

use crate::dictionary::Render;
use crate::glyphs::{
    SPARK, base_style, bold, compact, contig_chip, dim, faint, fg, plain, qual_stats, qual_style,
    spark, thousands,
};
use crate::record::Field;

pub type Spans = Vec<(String, Style)>;

/// Arrays this short are written out in full as JSON.
const SHORT_ARRAY: usize = 6;

/// Keys for arrays whose positions have a fixed meaning.
fn array_keys(tag: &str, len: usize) -> Option<Vec<&'static str>> {
    match (tag, len) {
        ("sn", 4) => Some(vec!["A", "C", "G", "T"]),
        _ => None,
    }
}

/// `field` drawn for a cell `width` columns wide.
pub fn value(field: &Field, render: Render, width: usize, accent: Color) -> Spans {
    let spans = match (field.kind, render) {
        (_, Render::Json) => json(&field.value),
        (_, Render::Md) => md(&field.value),
        (_, Render::Mod) if field.kind == 'Z' => modifications(&field.value),
        (_, Render::Sa) => sa(&field.value, accent),
        (_, Render::Hits) => hits(&field.value, accent),
        (_, r) if r.is_quality() => quals(&field.value, width),
        (_, r) if r.is_sequence() => seq(&field.value, Color::Green),
        ('B', _) => array(field, width),
        ('Z', _) if field.value.starts_with(['{', '[']) => json(&field.value),
        _ => vec![(field.value.clone(), plain())],
    };
    fit(spans, width)
}

/// Clip `spans` to `width` columns, ending with an ellipsis when cut.
pub fn fit(spans: Spans, width: usize) -> Spans {
    let total: usize = spans.iter().map(|(t, _)| t.width()).sum();
    if total <= width || width == 0 {
        return spans;
    }
    let mut out = Vec::new();
    let mut used = 0;
    for (text, style) in spans {
        let mut kept = String::new();
        for c in text.chars() {
            let w = c.to_string().width();
            if used + w + 1 > width {
                break;
            }
            kept.push(c);
            used += w;
        }
        let cut = kept.len() < text.len();
        if !kept.is_empty() {
            out.push((kept, style));
        }
        if cut {
            break;
        }
    }
    out.push(("…".to_string(), faint()));
    out
}

pub fn json(text: &str) -> Spans {
    match serde_json::from_str::<serde_json::Value>(text) {
        Ok(value) => {
            let mut out = Vec::new();
            json_value(&value, &mut out);
            out
        }
        Err(_) => vec![(text.to_string(), plain())],
    }
}

fn json_value(value: &serde_json::Value, out: &mut Spans) {
    let punct = faint();
    match value {
        serde_json::Value::Object(map) => {
            out.push(("{".into(), punct));
            for (i, (k, v)) in map.iter().enumerate() {
                if i > 0 {
                    out.push((", ".into(), punct));
                }
                out.push((format!("{k:?}"), bold().fg(Color::Blue)));
                out.push((": ".into(), punct));
                json_value(v, out);
            }
            out.push(("}".into(), punct));
        }
        serde_json::Value::Array(items) => {
            out.push(("[".into(), punct));
            for (i, v) in items.iter().enumerate() {
                if i > 0 {
                    out.push((", ".into(), punct));
                }
                json_value(v, out);
            }
            out.push(("]".into(), punct));
        }
        serde_json::Value::String(s) => out.push((format!("{s:?}"), fg(Color::Green))),
        serde_json::Value::Null => out.push(("null".into(), dim(faint()))),
        other => out.push((other.to_string(), plain())),
    }
}

/// The variable that sets the most lines a JSON value spreads over.
pub const JSON_LINES_VAR: &str = "SQUINT_JSON_LINES";

/// The most lines a JSON value spreads over before the rest is counted.
const JSON_LINES: usize = 40;

/// The JSON line limit from `value`, the variable's text, or the default.
fn json_limit(value: Option<&str>) -> usize {
    value
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(JSON_LINES)
}

/// `field` as indented JSON lines, when it is a JSON object or array too wide for `width` columns.
pub fn json_lines(field: &Field, render: Render, width: usize) -> Option<Vec<Spans>> {
    static LIMIT: std::sync::LazyLock<usize> =
        std::sync::LazyLock::new(|| json_limit(std::env::var(JSON_LINES_VAR).ok().as_deref()));
    json_lines_within(field, render, width, *LIMIT)
}

fn json_lines_within(
    field: &Field,
    render: Render,
    width: usize,
    limit: usize,
) -> Option<Vec<Spans>> {
    let value = match (field.kind, render) {
        ('B', Render::Other) => short_array(field)?,
        ('Z', Render::Other) if field.value.starts_with(['{', '[']) => {
            serde_json::from_str(&field.value).ok()?
        }
        (_, Render::Json) => serde_json::from_str(&field.value).ok()?,
        _ => return None,
    };
    let mut flat = Vec::new();
    json_value(&value, &mut flat);
    if limit < 2 || !(value.is_object() || value.is_array()) || spans_width(&flat) <= width {
        return None;
    }
    let mut lines = Vec::new();
    pretty(&value, 0, Vec::new(), "", width, &mut lines);
    if lines.len() > limit {
        let more = lines.len() - (limit - 1);
        lines.truncate(limit - 1);
        lines.push(vec![(format!("… {more} more lines"), faint())]);
    }
    Some(lines.into_iter().map(|line| fit(line, width)).collect())
}

fn spans_width(spans: &Spans) -> usize {
    spans.iter().map(|(t, _)| t.width()).sum()
}

/// Push `value` as lines indented by `indent`, the first after `lead`, each kept on
/// one line when it fits.
fn pretty(
    value: &serde_json::Value,
    indent: usize,
    lead: Spans,
    end: &str,
    width: usize,
    lines: &mut Vec<Spans>,
) {
    let punct = faint();
    let mut line = lead;
    let mut flat = Vec::new();
    json_value(value, &mut flat);
    let children: Vec<(Option<&String>, &serde_json::Value)> = match value {
        serde_json::Value::Object(map) => map.iter().map(|(k, v)| (Some(k), v)).collect(),
        serde_json::Value::Array(items) => items.iter().map(|v| (None, v)).collect(),
        _ => Vec::new(),
    };
    if children.is_empty() || spans_width(&line) + spans_width(&flat) + end.len() <= width {
        line.extend(flat);
        line.push((end.to_string(), punct));
        lines.push(line);
        return;
    }
    let (open, close) = if value.is_object() {
        ("{", "}")
    } else {
        ("[", "]")
    };
    line.push((open.to_string(), punct));
    lines.push(line);
    let pad = " ".repeat(indent + 2);
    for (i, (key, child)) in children.iter().enumerate() {
        let mut lead = vec![(pad.clone(), plain())];
        if let Some(key) = key {
            lead.push((format!("{key:?}"), bold().fg(Color::Blue)));
            lead.push((": ".into(), punct));
        }
        let comma = if i + 1 < children.len() { "," } else { "" };
        pretty(child, indent + 2, lead, comma, width, lines);
    }
    lines.push(vec![
        (" ".repeat(indent), plain()),
        (format!("{close}{end}"), punct),
    ]);
}

fn number(n: f64) -> serde_json::Value {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        // Whole and well inside i64, so the conversion is exact.
        #[allow(clippy::cast_possible_truncation)]
        serde_json::Value::from(n as i64)
    } else {
        serde_json::Value::from((n * 100.0).round() / 100.0)
    }
}

/// A short array as JSON, keyed when its positions have a fixed meaning.
fn short_array(field: &Field) -> Option<serde_json::Value> {
    let nums = field.array();
    if nums.len() > SHORT_ARRAY {
        return None;
    }
    Some(match array_keys(&field.tag, nums.len()) {
        Some(keys) => serde_json::Value::Object(
            keys.into_iter()
                .zip(&nums)
                .map(|(k, &n)| (k.to_string(), number(n)))
                .collect(),
        ),
        None => serde_json::Value::Array(nums.iter().map(|&n| number(n)).collect()),
    })
}

fn array(field: &Field, width: usize) -> Spans {
    if let Some(value) = short_array(field) {
        let mut out = Vec::new();
        json_value(&value, &mut out);
        return out;
    }
    let nums = field.array();
    let mut out = vec![(format!("{}× ", thousands_short(nums.len())), faint())];
    let room = width.saturating_sub(out[0].0.width()).max(1);
    let (lo, hi) = nums
        .iter()
        .fold((f64::MAX, f64::MIN), |(lo, hi), &n| (lo.min(n), hi.max(n)));
    let bars: String = bins(nums.len(), room)
        .map(|(a, b)| {
            // Bins are non-empty by construction.
            #[allow(clippy::cast_precision_loss)]
            let mean = nums[a..b].iter().sum::<f64>() / (b - a) as f64;
            if hi > lo {
                spark(mean - lo, hi - lo)
            } else {
                SPARK[0]
            }
        })
        .collect();
    out.push((bars, fg(Color::Cyan)));
    out
}

fn thousands_short(n: usize) -> String {
    compact(n as u64)
}

/// Split `len` items into at most `count` contiguous, non-empty bins.
pub fn bins(len: usize, count: usize) -> impl Iterator<Item = (usize, usize)> {
    let count = count.min(len).max(1);
    (0..count).map(move |j| {
        (
            j * len / count,
            ((j + 1) * len / count).max(j * len / count + 1),
        )
    })
}

/// MM as each modification and how many bases it calls, as in `C+m? ×550`.
fn modifications(text: &str) -> Spans {
    let mut out = Vec::new();
    for group in text.split(';').filter(|g| !g.is_empty()) {
        let mut parts = group.split(',');
        let head = parts.next().unwrap_or_default();
        if !out.is_empty() {
            out.push(("  ".into(), plain()));
        }
        out.push((head.to_string(), plain()));
        out.push((format!(" ×{}", parts.count()), faint()));
    }
    out
}

fn md(text: &str) -> Spans {
    let mut out = Vec::new();
    let mut deleted = false;
    for c in text.chars() {
        deleted = c == '^' || (deleted && c.is_ascii_alphabetic());
        let style = if deleted {
            bold().fg(Color::Red)
        } else if c.is_ascii_alphabetic() {
            base_style(u8::try_from(c).unwrap_or(b'N'))
        } else {
            plain()
        };
        out.push((c.to_string(), style));
    }
    out
}

fn sa(text: &str, accent: Color) -> Spans {
    let mut out = Vec::new();
    for (i, part) in text.split(';').filter(|p| !p.is_empty()).enumerate() {
        let cols: Vec<&str> = part.split(',').collect();
        if cols.len() < 6 {
            return vec![(text.to_string(), plain())];
        }
        if i > 0 {
            out.push(("  ".into(), plain()));
        }
        out.push((if cols[2] == "-" { "◀" } else { "▶" }.into(), fg(accent)));
        let (chip, style) = contig_chip(cols[0]);
        out.push((chip.trim().to_string(), style));
        let pos = cols[1]
            .parse::<u64>()
            .map_or(cols[1].to_string(), thousands);
        out.push((format!(":{pos}"), plain()));
    }
    out
}

/// Alternative hits, `chr,±pos,CIGAR,NM` with XB's score and MAPQ after, led by their count.
fn hits(text: &str, accent: Color) -> Spans {
    let parts: Vec<Vec<&str>> = text
        .split(';')
        .filter(|p| !p.is_empty())
        .map(|p| p.split(',').collect())
        .collect();
    if parts.iter().any(|cols| cols.len() < 4) {
        return vec![(text.to_string(), plain())];
    }
    let mut out = vec![(format!("{}× ", parts.len()), faint())];
    for (i, cols) in parts.iter().enumerate() {
        if i > 0 {
            out.push(("  ".into(), plain()));
        }
        let (reverse, pos) = match cols[1].strip_prefix('-') {
            Some(pos) => (true, pos),
            None => (false, cols[1].trim_start_matches('+')),
        };
        out.push((if reverse { "◀" } else { "▶" }.into(), fg(accent)));
        let (chip, style) = contig_chip(cols[0]);
        out.push((chip.trim().to_string(), style));
        let pos = pos.parse::<u64>().map_or(pos.to_string(), thousands);
        out.push((format!(":{pos}"), plain()));
        out.push((format!(" NM{}", cols[3]), faint()));
        if let Some(score) = cols.get(4) {
            out.push((format!(" AS{score}"), faint()));
        }
    }
    out
}

pub fn seq(text: &str, color: Color) -> Spans {
    text.chars()
        .map(|c| {
            let style = if c.is_ascii_alphabetic() {
                fg(color)
            } else {
                dim(faint())
            };
            (c.to_string(), style)
        })
        .collect()
}

/// A Phred string as a sparkline, one cell per base when it fits, binned otherwise.
/// Spaces between joined quality strings stay as gaps.
pub fn quals(text: &str, width: usize) -> Spans {
    let scores: Vec<Option<u8>> = text
        .bytes()
        .map(|b| (b != b' ').then(|| b.saturating_sub(33)))
        .collect();
    let present: Vec<u8> = scores.iter().flatten().copied().collect();
    let (median, top) = qual_stats(&present);
    bins(scores.len(), width.max(1))
        .map(|(a, b)| {
            let chunk: Vec<u8> = scores[a..b].iter().flatten().copied().collect();
            if chunk.is_empty() {
                return (" ".to_string(), plain());
            }
            let q = crate::layout::summarize(&chunk);
            (spark(q, top).to_string(), qual_style(q, median))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(spans: &Spans) -> String {
        spans.iter().map(|(t, _)| t.as_str()).collect()
    }

    fn field(tag: &str, kind: char, value: &str) -> Field {
        Field {
            tag: tag.into(),
            kind,
            value: value.into(),
        }
    }

    #[test]
    fn short_arrays_are_json() {
        let sn = field("sn", 'B', "f,11.6925,18.1477,4.9055,8.01976");
        assert_eq!(
            text(&value(&sn, Render::Other, 80, Color::Blue)),
            r#"{"A": 11.69, "C": 18.15, "G": 4.91, "T": 8.02}"#
        );
        let bx = field("bx", 'B', "i,21,20");
        assert_eq!(
            text(&value(&bx, Render::Other, 80, Color::Blue)),
            "[21, 20]"
        );
    }

    #[test]
    fn wide_json_spreads_over_indented_lines() {
        let zs = field(
            "ZS",
            'Z',
            r#"{"v":1,"outcome":"assigned","barcodes":["ACGT","TTAG"],"sub":{"a":null,"b":[1,2]}}"#,
        );
        assert!(json_lines(&zs, Render::Json, 200).is_none());
        let lines: Vec<String> = json_lines(&zs, Render::Json, 40)
            .unwrap()
            .iter()
            .map(text)
            .collect();
        assert_eq!(
            lines,
            [
                "{",
                r#"  "v": 1,"#,
                r#"  "outcome": "assigned","#,
                r#"  "barcodes": ["ACGT", "TTAG"],"#,
                r#"  "sub": {"a": null, "b": [1, 2]}"#,
                "}",
            ]
        );
        let long = format!(
            "[{}]",
            (0..40)
                .map(|i| format!("\"read{i:02}\""))
                .collect::<Vec<_>>()
                .join(",")
        );
        let lines: Vec<String> = json_lines(&field("XJ", 'Z', &long), Render::Other, 20)
            .unwrap()
            .iter()
            .map(text)
            .collect();
        assert_eq!(lines.len(), 40);
        assert_eq!(lines[38], r#"  "read37","#);
        assert_eq!(lines[39], "… 3 more lines");
        assert!(
            json_lines(
                &field("XP", 'Z', "plain text that is long"),
                Render::Other,
                5
            )
            .is_none()
        );
        let lines = json_lines_within(&field("XJ", 'Z', &long), Render::Other, 20, 3).unwrap();
        assert_eq!(text(&lines[2]), "… 40 more lines");
        assert!(json_lines_within(&zs, Render::Json, 40, 1).is_none());
        assert_eq!(json_limit(Some(" 30 ")), 30);
        assert_eq!(json_limit(Some("lots")), JSON_LINES);
        assert_eq!(json_limit(None), JSON_LINES);
        let sn = field("sn", 'B', "f,13.96,20.3,14.1,9.8");
        let lines: Vec<String> = json_lines(&sn, Render::Other, 20)
            .unwrap()
            .iter()
            .map(text)
            .collect();
        assert_eq!(lines[1], r#"  "A": 13.96,"#);
        assert!(json_lines(&sn, Render::Other, 60).is_none());
    }

    #[test]
    fn json_tags_keep_their_order() {
        let zs = field(
            "ZS",
            'Z',
            r#"{"v":1,"outcome":"assigned","sub_sample":null}"#,
        );
        assert_eq!(
            text(&value(&zs, Render::Json, 80, Color::Blue)),
            r#"{"v": 1, "outcome": "assigned", "sub_sample": null}"#
        );
    }

    #[test]
    fn modification_calls_are_counted() {
        let mm = field("MM", 'Z', "C+h?,4,1,11;C+m?,4,1,11,0;");
        assert_eq!(
            text(&value(&mm, Render::Mod, 80, Color::Blue)),
            "C+h? ×3  C+m? ×4"
        );
    }

    #[test]
    fn alternative_hits_are_counted_and_placed() {
        let xa = field("XA", 'Z', "chr8,+42659,100M,1;chrX,-1234,50M50S,2;");
        assert_eq!(
            text(&value(&xa, Render::Hits, 80, Color::Blue)),
            "2× ▶chr8:42,659 NM1  ◀chrX:1,234 NM2"
        );
    }

    #[test]
    fn long_values_end_with_an_ellipsis() {
        let rg = field("RG", 'Z', "abcdefghij");
        assert_eq!(text(&value(&rg, Render::Other, 5, Color::Blue)), "abcd…");
    }

    #[test]
    fn joined_qualities_keep_their_gaps() {
        assert_eq!(text(&quals("II I", 80)).chars().nth(2), Some(' '));
    }
}
