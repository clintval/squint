//! Region queries on an indexed BAM or CRAM, completing each template from the index.
//!
//! Records overlapping the regions are grouped by name, then each template is
//! completed by looking up what its records point to: the mate at RNEXT and
//! PNEXT, the alignments in SA, and an unmapped mate placed at its partner's
//! position. Lookups repeat until nothing new turns up.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::path::Path;

use anyhow::{Context, Result, bail};
use noodles::core::Region;
use noodles::sam::alignment::io::Write as _;
use noodles::{bam, bgzf, cram, sam};

use crate::input::{Header, header_text, repository};
use crate::record::{Kind, Mate, Record, flags};
use crate::template::Template;

/// Rounds of lookups for one template; each round follows what the last one found.
const ROUNDS: usize = 4;

enum Reader {
    Bam(bam::io::IndexedReader<bgzf::io::Reader<File>>),
    Cram(Box<cram::io::IndexedReader<File>>),
}

/// An indexed BAM or CRAM that answers region queries with parsed records.
pub struct Fetcher {
    reader: Reader,
    header: sam::Header,
    cache: HashMap<(String, u64), Vec<Record>>,
}

/// One record's identity, to keep a record found twice only once.
type Key = (String, u16, Option<String>, u64);

fn key(r: &Record) -> Key {
    (r.name.clone(), r.flag, r.contig.clone(), r.pos)
}

/// Parse a samtools-style region such as `chr7`, `chr7:55,200,000` or `chr7:55200000-55202000`.
pub fn parse(text: &str) -> Result<Region> {
    text.replace(',', "")
        .parse::<Region>()
        .with_context(|| format!("{text:?} is not a region such as chr7:55200000-55202000"))
}

impl Fetcher {
    pub fn open(path: &Path, reference: Option<&Path>) -> Result<(Self, Header)> {
        if path == Path::new("-") {
            bail!("regions need an indexed BAM or CRAM file, not standard input");
        }
        let is_cram = {
            let mut magic = [0u8; 4];
            let mut file =
                File::open(path).with_context(|| format!("could not open {}", path.display()))?;
            std::io::Read::read_exact(&mut file, &mut magic).ok();
            &magic == b"CRAM"
        };
        let (reader, header) = if is_cram {
            let mut reader = cram::io::indexed_reader::Builder::default()
                .set_reference_sequence_repository(repository(reference)?)
                .build_from_path(path)
                .with_context(|| {
                    format!("could not open {} and its .crai index", path.display())
                })?;
            let header = reader
                .read_header()
                .context("could not read the CRAM header")?;
            (Reader::Cram(Box::new(reader)), header)
        } else {
            let mut reader = bam::io::indexed_reader::Builder::default()
                .build_from_path(path)
                .with_context(|| {
                    format!(
                        "could not open {} and its .bai or .csi index",
                        path.display()
                    )
                })?;
            let header = reader
                .read_header()
                .context("could not read the BAM header")?;
            (Reader::Bam(reader), header)
        };
        let parsed = Header::from_lines(header_text(&header)?.lines());
        Ok((
            Self {
                reader,
                header,
                cache: HashMap::new(),
            },
            parsed,
        ))
    }

    /// Every record overlapping `region`.
    pub fn query(&mut self, region: &Region) -> Result<Vec<Record>> {
        let mut writer = sam::io::Writer::new(Vec::new());
        let mut out = Vec::new();
        let header = &self.header;
        let mut push = |line: &[u8]| -> Result<()> {
            out.push(Record::parse(&String::from_utf8_lossy(line))?);
            Ok(())
        };
        match &mut self.reader {
            Reader::Bam(reader) => {
                for record in reader
                    .query(header, region)
                    .context("could not query the BAM")?
                    .records()
                {
                    let record = record.context("could not read a BAM record")?;
                    writer.get_mut().clear();
                    writer.write_alignment_record(header, &record)?;
                    push(writer.get_ref())?;
                }
            }
            Reader::Cram(reader) => {
                for record in reader
                    .query(header, region)
                    .context("could not query the CRAM")?
                    .records()
                {
                    let record = record.context(
                        "could not read a CRAM record; pass --reference when it needs one",
                    )?;
                    writer.get_mut().clear();
                    writer.write_alignment_record(header, &record)?;
                    push(writer.get_ref())?;
                }
            }
        }
        Ok(out)
    }

    /// Records with `name` overlapping one position, cached by position.
    fn at(&mut self, contig: &str, pos: u64, name: &str) -> Result<Vec<Record>> {
        let locus = (contig.to_string(), pos);
        if !self.cache.contains_key(&locus) {
            let records = match parse(&format!("{contig}:{pos}-{pos}")) {
                Ok(region)
                    if self
                        .header
                        .reference_sequences()
                        .contains_key(contig.as_bytes()) =>
                {
                    self.query(&region)?
                }
                _ => Vec::new(),
            };
            self.cache.insert(locus.clone(), records);
        }
        Ok(self.cache[&locus]
            .iter()
            .filter(|r| r.name == name)
            .cloned()
            .collect())
    }

    /// Add what `records` point to but do not yet hold: mates, SA alignments and placed unmapped mates.
    fn complete(&mut self, name: &str, records: &mut Vec<Record>) -> Result<()> {
        let mut seen: HashSet<Key> = records.iter().map(key).collect();
        for _ in 0..ROUNDS {
            let mut wanted: Vec<(String, u64)> = Vec::new();
            let has_primary = |records: &[Record], mate: Mate| {
                records
                    .iter()
                    .any(|r| r.mate() == mate && r.kind() == Kind::Primary)
            };
            for r in records.iter() {
                let other = match r.mate() {
                    Mate::R1 => Some(Mate::R2),
                    Mate::R2 => Some(Mate::R1),
                    Mate::Single => None,
                };
                if let Some(other) = other
                    && !has_primary(records, other)
                {
                    if r.has(flags::MATE_UNMAPPED) {
                        if let Some(contig) = &r.contig {
                            wanted.push((contig.clone(), r.pos));
                        }
                    } else if let Some(contig) = &r.mate_contig
                        && r.mate_pos > 0
                    {
                        wanted.push((contig.clone(), r.mate_pos));
                    }
                }
                if let Some(sa) = r.field("SA") {
                    for part in sa.value.split(';').filter(|p| !p.is_empty()) {
                        let cols: Vec<&str> = part.split(',').collect();
                        if let (Some(contig), Some(Ok(pos))) =
                            (cols.first(), cols.get(1).map(|p| p.parse::<u64>()))
                            && !records
                                .iter()
                                .any(|r| r.contig.as_deref() == Some(*contig) && r.pos == pos)
                        {
                            wanted.push(((*contig).to_string(), pos));
                        }
                    }
                }
            }
            let mut added = false;
            for (contig, pos) in wanted {
                for record in self.at(&contig, pos, name)? {
                    if seen.insert(key(&record)) {
                        records.push(record);
                        added = true;
                    }
                }
            }
            if !added {
                break;
            }
        }
        Ok(())
    }
}

/// Every template with a record in `regions`, in the order they first appear, each completed from the index.
pub fn templates(fetcher: &mut Fetcher, regions: &[String]) -> Result<Vec<Template>> {
    let mut order: Vec<String> = Vec::new();
    let mut groups: HashMap<String, Vec<Record>> = HashMap::new();
    let mut seen: HashSet<Key> = HashSet::new();
    for text in regions {
        let region = parse(text)?;
        for record in fetcher.query(&region)? {
            if !seen.insert(key(&record)) {
                continue;
            }
            if !groups.contains_key(&record.name) {
                order.push(record.name.clone());
            }
            groups.entry(record.name.clone()).or_default().push(record);
        }
    }
    let mut out = Vec::with_capacity(order.len());
    for name in order {
        let mut records = groups.remove(&name).unwrap_or_default();
        fetcher.complete(&name, &mut records)?;
        out.push(Template::new(name, records));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regions_read_like_samtools() {
        assert_eq!(
            parse("chr7:55,200,000-55,202,000").unwrap().to_string(),
            "chr7:55200000-55202000"
        );
        assert_eq!(parse("chr7").unwrap().name(), b"chr7");
        assert!(parse("chr7:abc").is_err());
    }
}
