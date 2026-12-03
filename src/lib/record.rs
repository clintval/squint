//! A SAM record as squint draws it, parsed leniently from one SAM text line.
//!
//! BAM and CRAM records are converted to SAM text by noodles first, so every
//! input format, including headerless SAM, ends up in this one model.

use std::collections::HashMap;
use std::fmt::Write as _;

use anyhow::{Context, Result, bail};

/// One CIGAR operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Match,
    Insertion,
    Deletion,
    Skip,
    SoftClip,
    HardClip,
    Pad,
    SeqMatch,
    SeqMismatch,
}

impl Op {
    fn parse(byte: u8) -> Option<Self> {
        Some(match byte {
            b'M' => Self::Match,
            b'I' => Self::Insertion,
            b'D' => Self::Deletion,
            b'N' => Self::Skip,
            b'S' => Self::SoftClip,
            b'H' => Self::HardClip,
            b'P' => Self::Pad,
            b'=' => Self::SeqMatch,
            b'X' => Self::SeqMismatch,
            _ => return None,
        })
    }

    pub fn symbol(self) -> char {
        match self {
            Self::Match => 'M',
            Self::Insertion => 'I',
            Self::Deletion => 'D',
            Self::Skip => 'N',
            Self::SoftClip => 'S',
            Self::HardClip => 'H',
            Self::Pad => 'P',
            Self::SeqMatch => '=',
            Self::SeqMismatch => 'X',
        }
    }

    pub fn consumes_reference(self) -> bool {
        matches!(
            self,
            Self::Match | Self::Deletion | Self::Skip | Self::SeqMatch | Self::SeqMismatch
        )
    }

    pub fn consumes_query(self) -> bool {
        matches!(
            self,
            Self::Match | Self::Insertion | Self::SoftClip | Self::SeqMatch | Self::SeqMismatch
        )
    }

    pub fn is_aligned(self) -> bool {
        matches!(self, Self::Match | Self::SeqMatch | Self::SeqMismatch)
    }

    pub fn is_clip(self) -> bool {
        matches!(self, Self::SoftClip | Self::HardClip)
    }
}

pub type Cigar = Vec<(u32, Op)>;

/// Parse a CIGAR string; `*` is an empty CIGAR.
pub fn parse_cigar(text: &str) -> Result<Cigar> {
    if text == "*" {
        return Ok(Vec::new());
    }
    let mut ops = Vec::new();
    let mut len: u32 = 0;
    let mut digits = false;
    for byte in text.bytes() {
        if byte.is_ascii_digit() {
            len = len
                .checked_mul(10)
                .and_then(|n| n.checked_add(u32::from(byte - b'0')))
                .context("CIGAR operation length overflows")?;
            digits = true;
        } else {
            let Some(op) = Op::parse(byte) else {
                bail!("a CIGAR holds lengths and MIDNSHP=X, not {text:?}");
            };
            if !digits {
                bail!("a CIGAR operation needs a length, in {text:?}");
            }
            ops.push((len, op));
            len = 0;
            digits = false;
        }
    }
    if digits {
        bail!("a CIGAR ends with an operation, not a number, in {text:?}");
    }
    Ok(ops)
}

/// Reference bases a CIGAR covers.
pub fn reference_span(cigar: &[(u32, Op)]) -> u64 {
    cigar
        .iter()
        .filter(|(_, op)| op.consumes_reference())
        .map(|(n, _)| u64::from(*n))
        .sum()
}

pub mod flags {
    pub const PAIRED: u16 = 0x1;
    pub const PROPER_PAIR: u16 = 0x2;
    pub const UNMAPPED: u16 = 0x4;
    pub const MATE_UNMAPPED: u16 = 0x8;
    pub const REVERSE: u16 = 0x10;
    pub const MATE_REVERSE: u16 = 0x20;
    pub const FIRST: u16 = 0x40;
    pub const LAST: u16 = 0x80;
    pub const SECONDARY: u16 = 0x100;
    pub const QC_FAIL: u16 = 0x200;
    pub const DUPLICATE: u16 = 0x400;
    pub const SUPPLEMENTARY: u16 = 0x800;

    /// Every flag bit with the word squint prints for it.
    pub const WORDS: [(u16, &str); 12] = [
        (PAIRED, "paired"),
        (PROPER_PAIR, "proper"),
        (UNMAPPED, "unmapped"),
        (MATE_UNMAPPED, "mate unmapped"),
        (REVERSE, "reverse"),
        (MATE_REVERSE, "mate reverse"),
        (FIRST, "first"),
        (LAST, "last"),
        (SECONDARY, "secondary"),
        (QC_FAIL, "qcfail"),
        (DUPLICATE, "dup"),
        (SUPPLEMENTARY, "supplementary"),
    ];
}

/// An auxiliary field: its two-character tag, SAM type letter and value text.
///
/// Array values keep their subtype, as in `C,1,2,3` for a `B:C` array.
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub tag: String,
    pub kind: char,
    pub value: String,
}

impl Field {
    /// The numbers of a `B` array, without its subtype.
    pub fn array(&self) -> Vec<f64> {
        if self.kind != 'B' {
            return Vec::new();
        }
        self.value
            .split(',')
            .skip(1)
            .filter_map(|n| n.trim().parse().ok())
            .collect()
    }

    /// The subtype letter of a `B` array.
    pub fn array_subtype(&self) -> Option<char> {
        (self.kind == 'B')
            .then(|| self.value.chars().next())
            .flatten()
    }
}

/// Which mate a record is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Mate {
    R1,
    R2,
    Single,
}

impl Mate {
    pub fn label(self) -> &'static str {
        match self {
            Self::R1 => "R1",
            Self::R2 => "R2",
            Self::Single => "read",
        }
    }
}

/// Whether a record is the primary, a supplementary or a secondary alignment.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Primary,
    Supplementary,
    Secondary,
}

#[derive(Clone, Debug)]
pub struct Record {
    pub name: String,
    pub flag: u16,
    pub contig: Option<String>,
    /// 1-based leftmost position, or 0 when unplaced.
    pub pos: u64,
    pub mapq: u8,
    pub cigar: Cigar,
    pub mate_contig: Option<String>,
    pub mate_pos: u64,
    pub tlen: i64,
    pub seq: Vec<u8>,
    /// Phred scores, or empty when QUAL is `*`.
    pub qual: Vec<u8>,
    pub fields: Vec<Field>,
}

impl Record {
    /// Parse one SAM text line; a header is not needed.
    pub fn parse(line: &str) -> Result<Self> {
        let cols: Vec<&str> = line.trim_end_matches(['\n', '\r']).split('\t').collect();
        if cols.len() < 11 {
            bail!(
                "a SAM record has at least 11 tab-separated columns, this line has {}",
                cols.len()
            );
        }
        let optional = |text: &str| (text != "*").then(|| text.to_string());
        let contig = optional(cols[2]);
        let mate_contig = match cols[6] {
            "=" => contig.clone(),
            other => optional(other),
        };
        let seq = if cols[9] == "*" {
            Vec::new()
        } else {
            cols[9].as_bytes().to_ascii_uppercase()
        };
        let qual = if cols[10] == "*" {
            Vec::new()
        } else {
            cols[10].bytes().map(|b| b.saturating_sub(33)).collect()
        };
        let mut fields = Vec::new();
        for text in &cols[11..] {
            let mut parts = text.splitn(3, ':');
            let (Some(tag), Some(kind), Some(value)) = (parts.next(), parts.next(), parts.next())
            else {
                bail!("an optional field is TAG:TYPE:VALUE, not {text:?}");
            };
            fields.push(Field {
                tag: tag.to_string(),
                kind: kind.chars().next().unwrap_or('Z'),
                value: value.to_string(),
            });
        }
        Ok(Self {
            name: cols[0].to_string(),
            flag: cols[1]
                .parse()
                .with_context(|| format!("FLAG is a number, not {:?}", cols[1]))?,
            contig,
            pos: cols[3]
                .parse()
                .with_context(|| format!("POS is a number, not {:?}", cols[3]))?,
            mapq: cols[4]
                .parse()
                .with_context(|| format!("MAPQ is a number, not {:?}", cols[4]))?,
            cigar: parse_cigar(cols[5])?,
            mate_contig,
            mate_pos: cols[7]
                .parse()
                .with_context(|| format!("PNEXT is a number, not {:?}", cols[7]))?,
            tlen: cols[8]
                .parse()
                .with_context(|| format!("TLEN is a number, not {:?}", cols[8]))?,
            seq,
            qual,
            fields,
        })
    }

    /// The record as one SAM text line, without its newline.
    pub fn to_sam(&self) -> String {
        let star = |text: String| {
            if text.is_empty() {
                "*".to_string()
            } else {
                text
            }
        };
        let mut cigar = String::new();
        for (n, op) in &self.cigar {
            let _ = write!(cigar, "{n}{}", op.symbol());
        }
        let mate = match (&self.mate_contig, &self.contig) {
            (Some(m), Some(c)) if m == c => "=".to_string(),
            (Some(m), _) => m.clone(),
            (None, _) => "*".to_string(),
        };
        let qual: String = self.qual.iter().map(|q| char::from(q + 33)).collect();
        let mut line = [
            self.name.clone(),
            self.flag.to_string(),
            self.contig.clone().unwrap_or_else(|| "*".into()),
            self.pos.to_string(),
            self.mapq.to_string(),
            star(cigar),
            mate,
            self.mate_pos.to_string(),
            self.tlen.to_string(),
            star(String::from_utf8_lossy(&self.seq).into_owned()),
            star(qual),
        ]
        .join("\t");
        for f in &self.fields {
            let _ = write!(line, "\t{}:{}:{}", f.tag, f.kind, f.value);
        }
        line
    }

    pub fn has(&self, bit: u16) -> bool {
        self.flag & bit != 0
    }

    pub fn is_mapped(&self) -> bool {
        !self.has(flags::UNMAPPED)
            && self.contig.is_some()
            && self.pos > 0
            && !self.cigar.is_empty()
    }

    pub fn is_reverse(&self) -> bool {
        self.has(flags::REVERSE)
    }

    pub fn mate(&self) -> Mate {
        if !self.has(flags::PAIRED) {
            Mate::Single
        } else if self.has(flags::LAST) && !self.has(flags::FIRST) {
            Mate::R2
        } else {
            Mate::R1
        }
    }

    pub fn kind(&self) -> Kind {
        if self.has(flags::SECONDARY) {
            Kind::Secondary
        } else if self.has(flags::SUPPLEMENTARY) {
            Kind::Supplementary
        } else {
            Kind::Primary
        }
    }

    /// The last reference position covered, 1-based and inclusive.
    pub fn end(&self) -> u64 {
        self.pos + reference_span(&self.cigar).max(1) - 1
    }

    /// Read length counting hard-clipped bases.
    pub fn query_len(&self) -> u64 {
        self.cigar
            .iter()
            .filter(|(_, op)| op.consumes_query() || *op == Op::HardClip)
            .map(|(n, _)| u64::from(*n))
            .sum()
    }

    /// The aligned interval of the read in the order it was sequenced, hard clips included.
    pub fn query_span(&self) -> (u64, u64) {
        let lead: u64 = self
            .cigar
            .iter()
            .take_while(|(_, op)| op.is_clip())
            .map(|(n, _)| u64::from(*n))
            .sum();
        let aligned: u64 = self
            .cigar
            .iter()
            .filter(|(_, op)| op.is_aligned() || *op == Op::Insertion)
            .map(|(n, _)| u64::from(*n))
            .sum();
        let (lo, hi) = (lead, lead + aligned);
        if self.is_reverse() {
            (self.query_len() - hi, self.query_len() - lo)
        } else {
            (lo, hi)
        }
    }

    pub fn field(&self, tag: &str) -> Option<&Field> {
        self.fields.iter().find(|f| f.tag == tag)
    }

    pub fn int_field(&self, tag: &str) -> Option<i64> {
        self.field(tag).and_then(|f| f.value.parse().ok())
    }

    /// Mismatched reference positions and their read bases, from the MD tag or `X` operations.
    pub fn mismatches(&self) -> Vec<(u64, u8)> {
        let Some(md) = self.field("MD") else {
            return self.sequence_mismatches();
        };
        self.md_mismatches(&md.value)
            .into_iter()
            .map(|(pos, base, _)| (pos, base))
            .collect()
    }

    /// The reference base under each mismatch, which only MD records.
    pub fn mismatch_references(&self) -> HashMap<u64, u8> {
        self.field("MD")
            .map(|md| {
                self.md_mismatches(&md.value)
                    .into_iter()
                    .map(|(pos, _, reference)| (pos, reference))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Each MD mismatch as its reference position, read base and reference base.
    fn md_mismatches(&self, md: &str) -> Vec<(u64, u8, u8)> {
        let reference_offsets = md_mismatch_offsets(md);
        let mut out = Vec::with_capacity(reference_offsets.len());
        let mut wanted = reference_offsets.into_iter().peekable();
        let (mut aligned_ref, mut ref_pos, mut query) = (0u64, self.pos, 0usize);
        for &(n, op) in &self.cigar {
            let n = u64::from(n);
            if op.is_aligned() {
                while let Some(&(offset, reference)) = wanted.peek() {
                    if offset >= aligned_ref + n {
                        break;
                    }
                    let i = offset - aligned_ref;
                    let base = self
                        .seq
                        .get(query + usize::try_from(i).unwrap_or(usize::MAX))
                        .copied()
                        .unwrap_or(b'N');
                    out.push((ref_pos + i, base, reference));
                    wanted.next();
                }
            }
            if op.consumes_reference() && op != Op::Skip {
                aligned_ref += n;
            }
            if op.consumes_reference() {
                ref_pos += n;
            }
            if op.consumes_query() {
                query += usize::try_from(n).unwrap_or(usize::MAX);
            }
        }
        out
    }
}

impl Record {
    /// Mismatches spelled out by `X` operations, as minimap2 and pbmm2 write with `--eqx`.
    fn sequence_mismatches(&self) -> Vec<(u64, u8)> {
        let (mut ref_pos, mut query) = (self.pos, 0usize);
        let mut out = Vec::new();
        for &(n, op) in &self.cigar {
            if op == Op::SeqMismatch {
                for i in 0..n {
                    let base = self.seq.get(query + i as usize).copied().unwrap_or(b'N');
                    out.push((ref_pos + u64::from(i), base));
                }
            }
            if op.consumes_reference() {
                ref_pos += u64::from(n);
            }
            if op.consumes_query() {
                query += n as usize;
            }
        }
        out
    }
}

/// Offsets of mismatched bases along the MD string's reference walk, deletions included.
fn md_mismatch_offsets(md: &str) -> Vec<(u64, u8)> {
    let (mut offset, mut number, mut deleted) = (0u64, 0u64, false);
    let mut out = Vec::new();
    for byte in md.bytes() {
        match byte {
            b'0'..=b'9' => {
                number = number * 10 + u64::from(byte - b'0');
                deleted = false;
            }
            b'^' => {
                offset += number;
                number = 0;
                deleted = true;
            }
            _ => {
                offset += number;
                number = 0;
                if !deleted {
                    out.push((offset, byte.to_ascii_uppercase()));
                }
                offset += 1;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAIR_R1: &str = "q1\t99\tchr7\t100\t60\t2S8M1I4M\t=\t120\t40\tAAGGGGGGGGCTTTT\tIIIIIIIIIIIIIII\tMD:Z:3A8\tNM:i:2";

    #[test]
    fn parses_a_headerless_line() {
        let r = Record::parse(PAIR_R1).unwrap();
        assert_eq!(r.name, "q1");
        assert_eq!(r.contig.as_deref(), Some("chr7"));
        assert_eq!(r.mate_contig.as_deref(), Some("chr7"));
        assert_eq!(r.mate(), Mate::R1);
        assert_eq!(r.kind(), Kind::Primary);
        assert_eq!(r.end(), 111);
        assert_eq!(r.qual[0], 40);
        assert_eq!(r.int_field("NM"), Some(2));
    }

    #[test]
    fn mismatches_follow_the_md_walk() {
        let r = Record::parse(PAIR_R1).unwrap();
        assert_eq!(r.mismatches(), vec![(103, b'G')]);
    }

    #[test]
    fn x_operations_are_mismatches_without_md() {
        let r = Record::parse("q\t0\tchr1\t100\t60\t3=1X2=\t*\t0\t0\tACGTAC\t*").unwrap();
        assert_eq!(r.mismatches(), vec![(103, b'T')]);
    }

    #[test]
    fn md_deletions_are_not_mismatches() {
        assert_eq!(md_mismatch_offsets("70^GT50G29"), vec![(122, b'G')]);
        assert_eq!(md_mismatch_offsets("0A10"), vec![(0, b'A')]);
    }

    #[test]
    fn query_span_counts_hard_clips_in_sequencing_order() {
        let r = Record::parse("q\t2064\tchr4\t10\t41\t50M100H\t*\t0\t0\t*\t*").unwrap();
        assert_eq!(r.query_len(), 150);
        assert_eq!(r.query_span(), (100, 150));
    }

    #[test]
    fn rejects_bad_cigars() {
        assert!(parse_cigar("10Q").is_err());
        assert!(parse_cigar("M").is_err());
        assert!(parse_cigar("10").is_err());
    }
}
