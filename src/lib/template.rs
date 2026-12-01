//! Group a record stream into templates, streaming.
//!
//! Records sharing a name are grouped only when they arrive next to each
//! other, so memory holds one template at a time and nothing is reordered
//! across templates. A mate that is not in the group is drawn from the mate
//! fields instead (RNEXT, PNEXT and the MC tag).

use anyhow::Result;

use crate::record::{Kind, Mate, Record, flags, parse_cigar, reference_span};

/// The most records held for one name before the group is drawn anyway.
pub const MAX_RECORDS: usize = 10_000;

/// How a template's mates face each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Orientation {
    Fr,
    Rf,
    Ff,
    Rr,
    /// Mates aligned to different contigs.
    Inter,
    Single,
    /// Paired, but the mate is unmapped.
    Orphan,
    /// Paired, but where the mates sit cannot be told from these records.
    Unknown,
    Unmapped,
}

impl Orientation {
    pub fn label(self) -> &'static str {
        match self {
            Self::Fr => "FR",
            Self::Rf => "RF",
            Self::Ff => "FF",
            Self::Rr => "RR",
            Self::Inter => "inter",
            Self::Single => "single",
            Self::Orphan => "orphan",
            Self::Unknown => "?",
            Self::Unmapped => "unmapped",
        }
    }
}

/// A mate known only from the mate fields of the record that is present.
#[derive(Clone, Debug, PartialEq)]
pub struct Phantom {
    pub mate: Mate,
    pub contig: String,
    pub pos: u64,
    pub span: u64,
    pub reverse: bool,
    /// The mate's MAPQ, from the MQ tag of the record that is present.
    pub mapq: Option<u8>,
}

impl Phantom {
    pub fn end(&self) -> u64 {
        self.pos + self.span.max(1) - 1
    }
}

#[derive(Clone, Debug)]
pub struct Template {
    pub name: String,
    /// Records in drawing order: R1 then R2, primary then supplementary, secondaries last.
    pub records: Vec<Record>,
    pub phantoms: Vec<Phantom>,
}

impl Template {
    pub fn new(name: String, mut records: Vec<Record>) -> Self {
        records.sort_by_key(|r| (r.kind() == Kind::Secondary, r.mate(), r.kind()));
        let phantoms = phantoms(&records);
        Self {
            name,
            records,
            phantoms,
        }
    }

    pub fn primary(&self, mate: Mate) -> Option<&Record> {
        self.records
            .iter()
            .find(|r| r.mate() == mate && r.kind() == Kind::Primary)
    }

    pub fn is_unmapped(&self) -> bool {
        self.records.iter().all(|r| !r.is_mapped())
    }

    pub fn is_paired(&self) -> bool {
        self.records.iter().any(|r| r.has(flags::PAIRED))
    }

    pub fn orientation(&self) -> Orientation {
        if self.is_unmapped() {
            return Orientation::Unmapped;
        }
        if !self.is_paired() {
            return Orientation::Single;
        }
        let ends = mate_ends(self);
        let [Some(a), Some(b)] = ends else {
            let orphan = self
                .records
                .iter()
                .any(|r| r.has(flags::MATE_UNMAPPED) || (r.has(flags::PAIRED) && !r.is_mapped()));
            return if orphan {
                Orientation::Orphan
            } else {
                Orientation::Unknown
            };
        };
        if a.contig != b.contig {
            return Orientation::Inter;
        }
        match (a.reverse, b.reverse) {
            (false, false) => Orientation::Ff,
            (true, true) => Orientation::Rr,
            _ => {
                let (forward, reverse) = if a.reverse { (&b, &a) } else { (&a, &b) };
                if forward.pos <= reverse.last {
                    Orientation::Fr
                } else {
                    Orientation::Rf
                }
            }
        }
    }

    /// The outer aligned span of both mates on one contig, and whether it came from TLEN.
    ///
    /// When both primaries are present the span is computed; with only one, |TLEN| is used.
    pub fn insert_size(&self) -> Option<(u64, bool)> {
        if !self.is_paired() {
            return None;
        }
        match (self.primary(Mate::R1), self.primary(Mate::R2)) {
            (Some(a), Some(b)) if a.is_mapped() && b.is_mapped() => {
                (a.contig == b.contig).then(|| (a.end().max(b.end()) - a.pos.min(b.pos) + 1, false))
            }
            _ => {
                let record = self
                    .records
                    .iter()
                    .find(|r| r.kind() == Kind::Primary && r.is_mapped() && r.tlen != 0)?;
                Some((record.tlen.unsigned_abs(), true))
            }
        }
    }
}

struct End {
    contig: String,
    pos: u64,
    last: u64,
    reverse: bool,
}

/// Where each mate's primary alignment sits: from its record, from the SA tag
/// of one of its supplementary records, or from its mate's fields.
fn mate_ends(t: &Template) -> [Option<End>; 2] {
    [Mate::R1, Mate::R2].map(|mate| {
        if let Some(r) = t.primary(mate).filter(|r| r.is_mapped()) {
            return Some(End {
                contig: r.contig.clone()?,
                pos: r.pos,
                last: r.end(),
                reverse: r.is_reverse(),
            });
        }
        let from_sa = t
            .records
            .iter()
            .filter(|r| r.mate() == mate && r.kind() == Kind::Supplementary)
            .find_map(|r| primary_from_sa(&r.field("SA")?.value));
        if from_sa.is_some() {
            return from_sa;
        }
        t.phantoms.iter().find(|p| p.mate == mate).map(|p| End {
            contig: p.contig.clone(),
            pos: p.pos,
            last: p.end(),
            reverse: p.reverse,
        })
    })
}

/// The first SA entry of a supplementary record, which is its primary alignment.
fn primary_from_sa(sa: &str) -> Option<End> {
    let cols: Vec<&str> = sa.split(';').next()?.split(',').collect();
    let [contig, pos, strand, cigar, ..] = cols[..] else {
        return None;
    };
    let pos: u64 = pos.parse().ok()?;
    let span = reference_span(&parse_cigar(cigar).ok()?);
    Some(End {
        contig: contig.to_string(),
        pos,
        last: pos + span.max(1) - 1,
        reverse: strand == "-",
    })
}

fn phantoms(records: &[Record]) -> Vec<Phantom> {
    let mut out = Vec::new();
    for mate in [Mate::R1, Mate::R2] {
        let other = if mate == Mate::R1 { Mate::R2 } else { Mate::R1 };
        let present = records
            .iter()
            .any(|r| r.mate() == other && r.kind() == Kind::Primary);
        // A supplementary record's mate fields also point at the mate's primary.
        let of_mate = |kind: Kind| {
            records
                .iter()
                .find(|r| r.mate() == mate && r.kind() == kind && r.is_mapped())
        };
        let Some(source) = of_mate(Kind::Primary).or_else(|| of_mate(Kind::Supplementary)) else {
            continue;
        };
        if present
            || !source.has(flags::PAIRED)
            || source.has(flags::MATE_UNMAPPED)
            || source.mate_pos == 0
        {
            continue;
        }
        let Some(contig) = source.mate_contig.clone() else {
            continue;
        };
        let span = source
            .field("MC")
            .and_then(|mc| parse_cigar(&mc.value).ok())
            .map_or(source.seq.len() as u64, |cigar| reference_span(&cigar));
        out.push(Phantom {
            mate: other,
            contig,
            pos: source.mate_pos,
            span: span.max(1),
            reverse: source.has(flags::MATE_REVERSE),
            mapq: source.int_field("MQ").and_then(|mq| u8::try_from(mq).ok()),
        });
    }
    out
}

/// Stream templates from records, grouping neighbors that share a name.
pub struct Templates<I> {
    records: I,
    pending: Option<Record>,
    done: bool,
}

impl<I: Iterator<Item = Result<Record>>> Templates<I> {
    pub fn new(records: I) -> Self {
        Self {
            records,
            pending: None,
            done: false,
        }
    }
}

impl<I: Iterator<Item = Result<Record>>> Iterator for Templates<I> {
    type Item = Result<Template>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        let first = match self.pending.take() {
            Some(record) => record,
            None => match self.records.next()? {
                Ok(record) => record,
                Err(e) => {
                    self.done = true;
                    return Some(Err(e));
                }
            },
        };
        let name = first.name.clone();
        let mut group = vec![first];
        loop {
            match self.records.next() {
                None => break,
                Some(Err(e)) => {
                    self.done = true;
                    return Some(Err(e));
                }
                Some(Ok(record)) if record.name == name && group.len() < MAX_RECORDS => {
                    group.push(record);
                }
                Some(Ok(record)) => {
                    self.pending = Some(record);
                    break;
                }
            }
        }
        Some(Ok(Template::new(name, group)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(line: &str) -> Result<Record> {
        Record::parse(line)
    }

    const R1: &str = "q1\t99\tchr7\t100\t60\t50M\t=\t130\t80\t*\t*";
    const R2: &str = "q1\t147\tchr7\t130\t60\t50M\t=\t100\t-80\t*\t*";

    #[test]
    fn groups_only_neighbors_with_the_same_name() {
        let lines = [R1, "q2\t4\t*\t0\t0\t*\t*\t0\t0\tACGT\tIIII", R2];
        let templates: Vec<Template> = Templates::new(lines.into_iter().map(rec))
            .collect::<Result<_>>()
            .unwrap();
        let sizes: Vec<usize> = templates.iter().map(|t| t.records.len()).collect();
        assert_eq!(sizes, vec![1, 1, 1]);
    }

    #[test]
    fn a_full_pair_is_fr_with_a_computed_insert() {
        let t = Template::new("q1".into(), vec![rec(R2).unwrap(), rec(R1).unwrap()]);
        assert_eq!(t.records[0].mate(), Mate::R1);
        assert_eq!(t.orientation(), Orientation::Fr);
        assert_eq!(t.insert_size(), Some((80, false)));
        assert_eq!(t.phantoms, vec![]);
    }

    #[test]
    fn a_lone_mate_gets_a_phantom_and_tlen() {
        let line = "q1\t99\tchrM\t3107\t60\t151M\t=\t3301\t345\t*\t*\tMC:Z:151M";
        let t = Template::new("q1".into(), vec![rec(line).unwrap()]);
        assert_eq!(
            t.phantoms,
            vec![Phantom {
                mate: Mate::R2,
                contig: "chrM".into(),
                pos: 3301,
                span: 151,
                reverse: true,
                mapq: None,
            }]
        );
        assert_eq!(t.orientation(), Orientation::Fr);
        assert_eq!(t.insert_size(), Some((345, true)));
    }

    #[test]
    fn a_lone_supplementary_is_placed_by_its_sa_tag() {
        let line = "q\t2161\tchr1\t100\t60\t28H45M68H\tchr13\t500\t0\t*\t*\tSA:Z:chr10,2800690,-,68S73M,60,0;\tMC:Z:141M";
        let t = Template::new("q".into(), vec![rec(line).unwrap()]);
        assert_eq!(t.orientation(), Orientation::Inter);
        assert_eq!(t.phantoms.len(), 1);
    }

    #[test]
    fn a_mate_unmapped_read_is_an_orphan() {
        let line = "q\t73\tchr1\t100\t60\t50M\t=\t100\t0\t*\t*";
        let t = Template::new("q".into(), vec![rec(line).unwrap()]);
        assert_eq!(t.orientation(), Orientation::Orphan);
    }

    #[test]
    fn outward_mates_are_rf() {
        let a = "q\t83\tchr1\t100\t60\t50M\t=\t400\t350\t*\t*";
        let b = "q\t163\tchr1\t400\t60\t50M\t=\t100\t-350\t*\t*";
        let t = Template::new("q".into(), vec![rec(a).unwrap(), rec(b).unwrap()]);
        assert_eq!(t.orientation(), Orientation::Rf);
    }
}
