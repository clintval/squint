//! Open SAM, BAM or CRAM from a path or standard input and stream its records.
//!
//! The format is sniffed from the first bytes, so a pipe needs no flag. Every
//! format becomes SAM text before parsing, which keeps headerless SAM working.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read};
use std::path::Path;
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, sync_channel};
use std::thread;

use anyhow::{Context, Result, bail};
use noodles::core::region::Interval;
use noodles::fasta::repository::{Adapter, Sequence, adapters::IndexedReader};
use noodles::sam::alignment::io::Write as _;
use noodles::{bam, cram, fasta, sam};

use crate::record::Record;

const BGZF_MAGIC: [u8; 2] = [0x1f, 0x8b];
const CRAM_MAGIC: &[u8; 4] = b"CRAM";

/// The input's header and a stream of its records.
pub struct Input {
    pub header: Header,
    records: Box<dyn Iterator<Item = Result<Record>>>,
}

impl Iterator for Input {
    type Item = Result<Record>;

    fn next(&mut self) -> Option<Self::Item> {
        self.records.next()
    }
}

/// What squint reads from a SAM header.
#[derive(Clone, Debug, Default)]
pub struct Header {
    /// Program names from `@PG` ID and PN values, lowercase and without `.1`-style suffixes.
    pub programs: Vec<String>,
    /// Contig lengths from `@SQ` SN and LN values.
    pub lengths: HashMap<String, u64>,
    /// Genome assemblies from `@SQ` AS values, such as `GRCh38`.
    pub assemblies: Vec<String>,
    /// Every header line, newline-terminated.
    pub text: String,
    /// The `@PG` lines as written.
    pub programs_lines: Vec<String>,
    /// Whether `@HD` says records are in template-coordinate order, as fgbio and samtools write.
    pub template_coordinate: bool,
}

impl Header {
    pub fn from_lines<'a>(lines: impl IntoIterator<Item = &'a str>) -> Self {
        let mut programs = Vec::new();
        let mut lengths = HashMap::new();
        let mut assemblies: Vec<String> = Vec::new();
        let mut programs_lines = Vec::new();
        let mut template_coordinate = false;
        let mut text = String::new();
        for line in lines {
            text.push_str(line);
            text.push('\n');
            if line.starts_with("@HD") {
                template_coordinate = line
                    .split('\t')
                    .any(|f| f.starts_with("SS:") && f.ends_with("template-coordinate"));
                continue;
            }
            if line.starts_with("@SQ") {
                let value = |key: &str| {
                    line.split('\t')
                        .find_map(|f| f.strip_prefix(key).and_then(|v| v.strip_prefix(':')))
                };
                if let (Some(name), Some(length)) =
                    (value("SN"), value("LN").and_then(|v| v.parse().ok()))
                {
                    lengths.insert(name.to_string(), length);
                }
                if let Some(assembly) = value("AS").filter(|a| !assemblies.iter().any(|x| x == a)) {
                    assemblies.push(assembly.to_string());
                }
                continue;
            }
            if !line.starts_with("@PG") {
                continue;
            }
            programs_lines.push(line.to_string());
            for field in line.split('\t').skip(1) {
                let Some((key, value)) = field.split_once(':') else {
                    continue;
                };
                if key == "ID" || key == "PN" {
                    let name = value.to_ascii_lowercase();
                    let base = name
                        .rsplit_once(['.', '-'])
                        .filter(|(_, suffix)| suffix.chars().all(|c| c.is_ascii_digit()))
                        .map_or(name.clone(), |(base, _)| base.to_string());
                    let stem = name
                        .split(['-', '.'])
                        .next()
                        .unwrap_or_default()
                        .to_string();
                    for candidate in [name, base, stem] {
                        if !programs.contains(&candidate) {
                            programs.push(candidate);
                        }
                    }
                }
            }
        }
        Self {
            programs,
            lengths,
            assemblies,
            text,
            programs_lines,
            template_coordinate,
        }
    }
}

/// Open `path`, or standard input when it is `-`.
pub fn open(path: &Path, reference: Option<&Path>) -> Result<Input> {
    let source: Box<dyn Read + Send> = if path == Path::new("-") {
        Box::new(io::stdin())
    } else {
        Box::new(File::open(path).with_context(|| format!("could not open {}", path.display()))?)
    };
    let mut reader = BufReader::with_capacity(1 << 16, source);
    let head = reader
        .fill_buf()
        .context("could not read the input")?
        .to_vec();
    if head.starts_with(CRAM_MAGIC) {
        open_cram(reader, reference)
    } else if head.starts_with(&BGZF_MAGIC) {
        open_bam(reader)
    } else {
        open_sam(reader)
    }
}

fn open_sam(reader: BufReader<Box<dyn Read + Send>>) -> Result<Input> {
    let mut lines = reader.lines();
    let mut header_lines = Vec::new();
    let mut first = None;
    for line in lines.by_ref() {
        let line = line.context("could not read a SAM line")?;
        if line.starts_with('@') {
            header_lines.push(line);
        } else if !line.trim().is_empty() {
            first = Some(line);
            break;
        }
    }
    let header = Header::from_lines(header_lines.iter().map(String::as_str));
    let rest = lines.filter_map(|line| match line {
        Ok(line) if line.trim().is_empty() || line.starts_with('@') => None,
        Ok(line) => Some(Record::parse(&line)),
        Err(e) => Some(Err(e).context("could not read a SAM line")),
    });
    let records = first
        .map(|line| Record::parse(&line))
        .into_iter()
        .chain(rest);
    Ok(Input {
        header,
        records: Box::new(records),
    })
}

fn open_bam(reader: BufReader<Box<dyn Read + Send>>) -> Result<Input> {
    let mut reader = bam::io::Reader::new(reader);
    let header = reader
        .read_header()
        .context("could not read the BAM header")?;
    let parsed = Header::from_lines(header_text(&header)?.lines());
    let mut writer = sam::io::Writer::new(Vec::new());
    let mut record = bam::Record::default();
    let records = std::iter::from_fn(move || match reader.read_record(&mut record) {
        Ok(0) => None,
        Ok(_) => {
            writer.get_mut().clear();
            Some(
                writer
                    .write_alignment_record(&header, &record)
                    .context("could not convert a BAM record to SAM")
                    .and_then(|()| Record::parse(&String::from_utf8_lossy(writer.get_ref()))),
            )
        }
        Err(e) => Some(Err(e).context("could not read a BAM record")),
    });
    Ok(Input {
        header: parsed,
        records: Box::new(records),
    })
}

/// A FASTA that keeps each contig read whole, which every slice of name-grouped reads needs again.
struct KeepWhole<A> {
    fasta: A,
    contigs: Mutex<HashMap<Vec<u8>, Sequence>>,
}

impl<A: Adapter> Adapter for KeepWhole<A> {
    fn get(&self, name: &[u8]) -> io::Result<Option<Sequence>> {
        let mut contigs = self
            .contigs
            .lock()
            .map_err(|e| io::Error::other(e.to_string()))?;
        if let Some(contig) = contigs.get(name) {
            return Ok(Some(contig.clone()));
        }
        let contig = self.fasta.get(name)?;
        if let Some(contig) = &contig {
            contigs.insert(name.to_vec(), contig.clone());
        }
        Ok(contig)
    }

    fn get_interval(&self, name: &[u8], interval: Interval) -> io::Result<Option<Sequence>> {
        self.fasta.get_interval(name, interval)
    }
}

/// The reference sequences a CRAM is decoded against, from an indexed FASTA.
pub fn repository(reference: Option<&Path>) -> Result<fasta::Repository> {
    Ok(match reference {
        Some(path) => {
            let fasta = fasta::io::indexed_reader::Builder::default()
                .build_from_path(path)
                .with_context(|| format!("could not open the indexed FASTA {}", path.display()))?;
            fasta::Repository::new(KeepWhole {
                fasta: IndexedReader::new(fasta),
                contigs: Mutex::default(),
            })
        }
        None => fasta::Repository::default(),
    })
}

fn open_cram(reader: BufReader<Box<dyn Read + Send>>, reference: Option<&Path>) -> Result<Input> {
    let mut reader = cram::io::reader::Builder::default()
        .set_reference_sequence_repository(repository(reference)?)
        .build_from_reader(reader);
    let header = reader
        .read_header()
        .context("could not read the CRAM header")?;
    let parsed = Header::from_lines(header_text(&header)?.lines());
    let (sender, receiver) = sync_channel::<Result<String>>(256);
    thread::spawn(move || {
        let mut writer = sam::io::Writer::new(Vec::new());
        for record in reader.records(&header) {
            let line = record
                .context("could not read a CRAM record; pass --reference when it needs one")
                .and_then(|record| {
                    writer.get_mut().clear();
                    writer
                        .write_alignment_record(&header, &record)
                        .context("could not convert a CRAM record to SAM")?;
                    Ok(String::from_utf8_lossy(writer.get_ref()).into_owned())
                });
            let failed = line.is_err();
            if sender.send(line).is_err() || failed {
                break;
            }
        }
    });
    Ok(Input {
        header: parsed,
        records: Box::new(receive(receiver)),
    })
}

fn receive(receiver: Receiver<Result<String>>) -> impl Iterator<Item = Result<Record>> {
    receiver
        .into_iter()
        .map(|line| line.and_then(|line| Record::parse(&line)))
}

pub fn header_text(header: &sam::Header) -> Result<String> {
    let mut writer = sam::io::Writer::new(Vec::new());
    writer
        .write_header(header)
        .context("could not read the header")?;
    match String::from_utf8(writer.into_inner()) {
        Ok(text) => Ok(text),
        Err(_) => bail!("the header is not UTF-8 text"),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    #[derive(Default)]
    struct Counted(AtomicUsize);

    impl Adapter for Counted {
        fn get(&self, _name: &[u8]) -> io::Result<Option<Sequence>> {
            self.0.fetch_add(1, Ordering::Relaxed);
            Ok(Some(Sequence::from(&b"ACGT"[..])))
        }
    }

    #[test]
    fn a_contig_read_whole_is_read_once() {
        let fasta = KeepWhole {
            fasta: Counted::default(),
            contigs: Mutex::default(),
        };
        for name in [b"chr1", b"chr2", b"chr1"] {
            assert_eq!(fasta.get(name).unwrap().unwrap().as_ref(), b"ACGT");
        }
        assert_eq!(fasta.fasta.0.into_inner(), 2);
    }

    #[test]
    fn program_names_come_from_id_and_pn() {
        let header = Header::from_lines([
            "@HD\tVN:1.6",
            "@PG\tID:bwa\tPN:bwa\tVN:0.7.17",
            "@PG\tID:basecaller\tPN:dorado",
            "@PG\tID:STAR.1\tPN:STAR",
        ]);
        assert_eq!(
            header.programs,
            vec!["bwa", "basecaller", "dorado", "star.1", "star"]
        );
    }
}
