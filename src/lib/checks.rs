//! Data integrity checks on a template, in the spirit of Picard's `ValidateSamFile`.

use std::collections::HashMap;
use std::hash::BuildHasher;

use crate::glyphs::thousands;
use crate::record::{Kind, Mate, Op, Record, flags, parse_cigar};
use crate::template::Template;
use crate::view::record_label;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub severity: Severity,
    /// The record it concerns, as labeled in the records section.
    pub record: String,
    pub message: String,
}

/// Every problem found in `t`, errors first; `lengths` holds contig lengths from `@SQ`.
pub fn check<S: BuildHasher>(t: &Template, lengths: &HashMap<String, u64, S>) -> Vec<Problem> {
    let mut out = Vec::new();
    for r in &t.records {
        let mut add = |severity, message: String| {
            out.push(Problem {
                severity,
                record: record_label(r),
                message,
            });
        };
        record(r, lengths, &mut add);
    }
    mates(t, &mut out);
    out.sort_by(|a, b| (a.severity, &a.record).cmp(&(b.severity, &b.record)));
    out
}

fn query_len(cigar: &[(u32, Op)]) -> u64 {
    cigar
        .iter()
        .filter(|(_, op)| {
            matches!(
                op,
                Op::Match | Op::Insertion | Op::SoftClip | Op::SeqMatch | Op::SeqMismatch
            )
        })
        .map(|(n, _)| u64::from(*n))
        .sum()
}

/// Reference bases MD accounts for, and the mismatches and deleted bases it lists.
fn md_counts(md: &str) -> Option<(u64, u64, u64)> {
    let (mut span, mut mismatches, mut deleted) = (0, 0, 0);
    let mut number = String::new();
    let mut in_deletion = false;
    for c in md.chars() {
        if c.is_ascii_digit() {
            number.push(c);
            in_deletion = false;
            continue;
        }
        if !number.is_empty() {
            span += number.parse::<u64>().ok()?;
            number.clear();
        }
        match c {
            '^' => in_deletion = true,
            c if c.is_ascii_alphabetic() => {
                span += 1;
                if in_deletion {
                    deleted += 1;
                } else {
                    mismatches += 1;
                }
            }
            _ => return None,
        }
    }
    if !number.is_empty() {
        span += number.parse::<u64>().ok()?;
    }
    Some((span, mismatches, deleted))
}

fn record<S: BuildHasher>(
    r: &Record,
    lengths: &HashMap<String, u64, S>,
    add: &mut impl FnMut(Severity, String),
) {
    use Severity::{Error, Warning};
    let mapped = !r.has(flags::UNMAPPED);
    if !r.seq.is_empty() && !r.cigar.is_empty() && query_len(&r.cigar) != r.seq.len() as u64 {
        add(
            Error,
            format!(
                "SEQ has {} bases but the CIGAR reads {}",
                r.seq.len(),
                query_len(&r.cigar)
            ),
        );
    }
    if !r.qual.is_empty() && r.qual.len() != r.seq.len() {
        add(
            Error,
            format!("QUAL has {} scores for {} bases", r.qual.len(), r.seq.len()),
        );
    }
    if mapped && r.cigar.is_empty() {
        add(Error, "mapped, but the CIGAR is *".into());
    }
    if mapped && (r.contig.is_none() || r.pos == 0) {
        add(Error, "mapped, but RNAME or POS is unset".into());
    }
    // 255 means MAPQ is unavailable, as PacBio writes for unaligned reads.
    if !mapped && r.mapq != 0 && r.mapq != 255 {
        add(Warning, format!("unmapped, but MAPQ is {}", r.mapq));
    }
    let mate_bits = flags::PROPER_PAIR
        | flags::MATE_UNMAPPED
        | flags::MATE_REVERSE
        | flags::FIRST
        | flags::LAST;
    if !r.has(flags::PAIRED) && r.flag & mate_bits != 0 {
        add(Error, "not paired, but has mate flags set".into());
    }
    if r.has(flags::PAIRED) && r.has(flags::FIRST) == r.has(flags::LAST) {
        add(
            Warning,
            "paired, but not exactly one of first and last".into(),
        );
    }
    if r.has(flags::PROPER_PAIR) && r.has(flags::MATE_UNMAPPED) {
        add(Error, "proper pair, but the mate is unmapped".into());
    }
    if r.has(flags::PROPER_PAIR) && mapped && r.mate_contig.is_some() && r.mate_contig != r.contig {
        add(
            Warning,
            "proper pair, but the mate is on another contig".into(),
        );
    }
    if r.has(flags::SECONDARY) && r.has(flags::SUPPLEMENTARY) {
        add(Warning, "both secondary and supplementary".into());
    }
    if r.kind() == Kind::Supplementary && r.field("SA").is_none() {
        add(Warning, "supplementary, but has no SA tag".into());
    }
    cigar(r, add);
    if let (Some(contig), true) = (&r.contig, mapped && !r.cigar.is_empty())
        && let Some(&length) = lengths.get(contig)
        && r.end() > length
    {
        add(
            Error,
            format!(
                "ends at {} past the end of {contig} ({})",
                thousands(r.end()),
                thousands(length)
            ),
        );
    }
    if let Some(md) = r.field("MD").filter(|_| mapped && !r.cigar.is_empty()) {
        let span: u64 = r
            .cigar
            .iter()
            .filter(|(_, op)| {
                matches!(
                    op,
                    Op::Match | Op::Deletion | Op::SeqMatch | Op::SeqMismatch
                )
            })
            .map(|(n, _)| u64::from(*n))
            .sum();
        match md_counts(&md.value) {
            None => add(Error, format!("MD {} is malformed", md.value)),
            Some((md_span, mismatches, deleted)) => {
                if md_span != span {
                    add(
                        Error,
                        format!("MD covers {md_span} reference bases but the CIGAR {span}"),
                    );
                }
                let inserted: u64 = r
                    .cigar
                    .iter()
                    .filter(|(_, op)| *op == Op::Insertion)
                    .map(|(n, _)| u64::from(*n))
                    .sum();
                let expected = mismatches + deleted + inserted;
                if let Some(nm) = r.int_field("NM")
                    && u64::try_from(nm).ok() != Some(expected)
                {
                    add(
                        Error,
                        format!("NM is {nm}, but MD and the CIGAR give {expected}"),
                    );
                }
            }
        }
    }
}

fn cigar(r: &Record, add: &mut impl FnMut(Severity, String)) {
    let ops: Vec<Op> = r.cigar.iter().map(|(_, op)| *op).collect();
    let Some(inner) = ops.iter().position(|op| *op != Op::HardClip).map(|a| {
        (
            a,
            ops.iter().rposition(|op| *op != Op::HardClip).unwrap_or(a),
        )
    }) else {
        return;
    };
    let (a, b) = inner;
    if ops[a..=b].contains(&Op::HardClip) {
        add(
            Severity::Error,
            "the CIGAR has a hard clip inside it".into(),
        );
    }
    let aligned = ops[a..=b]
        .iter()
        .position(|op| *op != Op::SoftClip)
        .map(|i| {
            (
                a + i,
                b - ops[a..=b]
                    .iter()
                    .rev()
                    .position(|op| *op != Op::SoftClip)
                    .unwrap_or(0),
            )
        });
    if let Some((c, d)) = aligned {
        if ops[c..=d].contains(&Op::SoftClip) {
            add(
                Severity::Error,
                "the CIGAR has a soft clip inside it".into(),
            );
        }
        if matches!(ops[c], Op::Deletion | Op::Skip) || matches!(ops[d], Op::Deletion | Op::Skip) {
            add(
                Severity::Warning,
                "the CIGAR starts or ends with a deletion or skip".into(),
            );
        }
    }
}

/// Whether the mates' records agree about each other.
fn mates(t: &Template, out: &mut Vec<Problem>) {
    for mate in [Mate::R1, Mate::R2] {
        let primaries = t
            .records
            .iter()
            .filter(|r| r.mate() == mate && r.kind() == Kind::Primary && r.has(flags::PAIRED))
            .count();
        if primaries > 1 {
            out.push(Problem {
                severity: Severity::Error,
                record: mate.label().into(),
                message: format!("{primaries} primary records"),
            });
        }
    }
    let (Some(a), Some(b)) = (t.primary(Mate::R1), t.primary(Mate::R2)) else {
        return;
    };
    for (r, m) in [(a, b), (b, a)] {
        let mut add = |severity, message: String| {
            out.push(Problem {
                severity,
                record: record_label(r),
                message,
            });
        };
        let other = m.mate().label();
        if r.has(flags::MATE_UNMAPPED) == m.is_mapped() {
            add(
                Severity::Error,
                format!("mate unmapped flag disagrees with {other}"),
            );
        }
        if m.is_mapped() && (r.mate_contig != m.contig || r.mate_pos != m.pos) {
            add(
                Severity::Error,
                format!(
                    "mate position is {}:{}, but {other} is at {}:{}",
                    r.mate_contig.as_deref().unwrap_or("*"),
                    thousands(r.mate_pos),
                    m.contig.as_deref().unwrap_or("*"),
                    thousands(m.pos)
                ),
            );
        }
        if m.is_mapped() && r.has(flags::MATE_REVERSE) != m.is_reverse() {
            add(
                Severity::Error,
                format!("mate reverse flag disagrees with {other}"),
            );
        }
        if let Some(mc) = r.field("MC")
            && m.is_mapped()
            && parse_cigar(&mc.value).ok().as_deref() != Some(m.cigar.as_slice())
        {
            add(
                Severity::Error,
                format!("MC is {}, but {other}'s CIGAR differs", mc.value),
            );
        }
        if let Some(mq) = r.int_field("MQ")
            && i64::from(m.mapq) != mq
        {
            add(
                Severity::Error,
                format!("MQ is {mq}, but {other}'s MAPQ is {}", m.mapq),
            );
        }
        if r.has(flags::PROPER_PAIR) != m.has(flags::PROPER_PAIR) {
            add(
                Severity::Warning,
                format!("proper pair flag disagrees with {other}"),
            );
        }
        if r.has(flags::DUPLICATE) != m.has(flags::DUPLICATE) {
            add(
                Severity::Warning,
                format!("duplicate flag disagrees with {other}"),
            );
        }
    }
    // TLEN signs are undefined when both mates start at the same position.
    let mirrored = a.tlen == -b.tlen || (a.pos == b.pos && a.tlen.abs() == b.tlen.abs());
    if !mirrored {
        out.push(Problem {
            severity: Severity::Error,
            record: "R1 R2".into(),
            message: format!("TLEN {} and {} do not mirror each other", a.tlen, b.tlen),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn template(lines: &[&str]) -> Template {
        let records = lines.iter().map(|l| Record::parse(l).unwrap()).collect();
        Template::new("q".into(), records)
    }

    fn messages(t: &Template) -> Vec<String> {
        check(t, &HashMap::new())
            .into_iter()
            .map(|p| format!("{} {}", p.record, p.message))
            .collect()
    }

    #[test]
    fn a_clean_pair_has_no_problems() {
        let t = template(&[
            "q\t99\tchr7\t100\t60\t4M\t=\t130\t34\tACGT\tIIII\tMC:Z:4M\tMQ:i:60\tNM:i:1\tMD:Z:1A2",
            "q\t147\tchr7\t130\t60\t4M\t=\t100\t-34\tACGT\tIIII\tMC:Z:4M\tMQ:i:60",
        ]);
        assert_eq!(messages(&t), Vec::<String>::new());
    }

    #[test]
    fn disagreements_are_reported() {
        let t = template(&[
            "q\t99\tchr7\t100\t60\t5M\t=\t131\t34\tACGT\tIII\tMC:Z:3M\tNM:i:0\tMD:Z:1A2",
            "q\t147\tchr7\t130\t30\t4M\t=\t100\t-30\tACGT\tIIII",
        ]);
        let got = messages(&t);
        for expected in [
            "R1 SEQ has 4 bases but the CIGAR reads 5",
            "R1 QUAL has 3 scores for 4 bases",
            "R1 MD covers 4 reference bases but the CIGAR 5",
            "R1 NM is 0, but MD and the CIGAR give 1",
            "R1 mate position is chr7:131, but R2 is at chr7:130",
            "R1 MC is 3M, but R2's CIGAR differs",
            "R1 R2 TLEN 34 and -30 do not mirror each other",
        ] {
            assert!(
                got.iter().any(|g| g == expected),
                "{expected} not in {got:#?}"
            );
        }
    }

    #[test]
    fn reads_past_the_contig_end_are_errors() {
        let t = template(&["q\t0\tchrM\t16565\t60\t10M\t*\t0\t0\t*\t*"]);
        let lengths = HashMap::from([("chrM".to_string(), 16_569)]);
        let got = check(&t, &lengths);
        assert_eq!(
            got[0].message,
            "ends at 16,574 past the end of chrM (16,569)"
        );
    }
}
