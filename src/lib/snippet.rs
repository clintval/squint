//! Small indexed BAMs of the records a link opens, for inputs IGV cannot load itself,
//! such as standard input, SAM text and BAMs without an index.

use std::collections::HashMap;
use std::env;
use std::ffi::OsString;
use std::fs::{self, File};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use anyhow::{Result, bail};
use noodles::csi::binning_index::index::reference_sequence::bin::Chunk;
use noodles::sam::alignment::Record as _;
use noodles::sam::alignment::io::Write as _;
use noodles::{bam, csi, sam};

use crate::record::Record;

/// The environment variable that turns snippets off with `off`, `0`, `false` or `no`.
pub const VAR: &str = "SQUINT_SNIPPETS";

/// Snippets untouched for longer are removed when squint starts.
const MAX_AGE: Duration = Duration::from_hours(24);
/// The most the snippet folder holds before its oldest files are removed.
const MAX_BYTES: u64 = 256 << 20;

pub struct Snippets {
    dir: PathBuf,
    header: String,
    order: HashMap<String, usize>,
}

impl Snippets {
    /// Snippets with the input's header, in the user's cache folder, after pruning it,
    /// unless `SQUINT_SNIPPETS` turns them off.
    pub fn new(header: &str) -> Option<Self> {
        if !enabled(env::var(VAR).ok().as_deref()) {
            return None;
        }
        Self::in_dir(cache_dir()?.join("igv"), header)
    }

    fn in_dir(dir: PathBuf, header: &str) -> Option<Self> {
        fs::create_dir_all(&dir).ok()?;
        prune(&dir);
        let mut text = String::from("@HD\tVN:1.6\tSO:coordinate\n");
        let mut order = HashMap::new();
        for line in header.lines().filter(|l| !l.starts_with("@HD")) {
            if line.starts_with("@SQ")
                && let Some(name) = line.split('\t').find_map(|f| f.strip_prefix("SN:"))
            {
                let next = order.len();
                order.entry(name.to_string()).or_insert(next);
            }
            text.push_str(line);
            text.push('\n');
        }
        Some(Self {
            dir,
            header: text,
            order,
        })
    }

    /// A BAM of the aligned `records`, written now unless an earlier run wrote the same one.
    pub fn bam(&self, records: &[&Record]) -> Option<PathBuf> {
        let mut kept: Vec<(usize, &Record)> = records
            .iter()
            .filter(|r| r.is_mapped())
            .filter_map(|r| Some((*self.order.get(r.contig.as_deref()?)?, *r)))
            .collect();
        if kept.is_empty() {
            return None;
        }
        kept.sort_by_key(|(i, r)| (*i, r.pos));
        let mut text = self.header.clone();
        for (_, r) in &kept {
            text.push_str(&r.to_sam());
            text.push('\n');
        }
        let mut hasher = DefaultHasher::new();
        text.hash(&mut hasher);
        let path = self.dir.join(format!("{:016x}.bam", hasher.finish()));
        let index = with_suffix(&path, ".csi");
        if path.exists() && index.exists() {
            let _ = File::options()
                .append(true)
                .open(&path)
                .and_then(|f| f.set_modified(SystemTime::now()));
            return Some(path);
        }
        match write(&text, &path, &index) {
            Ok(()) => Some(path),
            Err(e) => {
                log::debug!("could not write {}: {e:#}", path.display());
                None
            }
        }
    }
}

fn enabled(value: Option<&str>) -> bool {
    !value.is_some_and(|v| {
        ["off", "0", "false", "no"].contains(&v.trim().to_ascii_lowercase().as_str())
    })
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name: OsString = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

fn write(text: &str, path: &Path, index: &Path) -> Result<()> {
    let mut reader = sam::io::Reader::new(text.as_bytes());
    let header = reader.read_header()?;
    let partial = with_suffix(path, ".partial");
    let mut writer = bam::io::Writer::new(File::create(&partial)?);
    writer.write_header(&header)?;
    for record in reader.records() {
        writer.write_alignment_record(&header, &record?)?;
    }
    writer.try_finish()?;
    drop(writer);
    csi::fs::write(index, &binning_index(&partial)?)?;
    fs::rename(&partial, path)?;
    Ok(())
}

/// A CSI index of a sorted BAM; unlike a BAI, its size does not grow with how far along a
/// chromosome the reads are.
fn binning_index(path: &Path) -> Result<csi::Index> {
    let mut reader = bam::io::reader::Builder.build_from_path(path)?;
    let header = reader.read_header()?;
    let mut indexer = bam::index::Indexer::builder()
        .set_format(bam::index::Format::Csi)
        .build()?;
    let mut record = bam::Record::default();
    let mut start = reader.get_ref().virtual_position();
    while reader.read_record(&mut record)? != 0 {
        let end = reader.get_ref().virtual_position();
        let context = match (
            record.reference_sequence_id().transpose()?,
            record.alignment_start().transpose()?,
            record.alignment_end().transpose()?,
        ) {
            (Some(id), Some(from), Some(to)) => Some((id, from, to, !record.flags().is_unmapped())),
            _ => None,
        };
        indexer.add_record(context, Chunk::new(start, end))?;
        start = end;
    }
    match indexer.build(header.reference_sequences().len()) {
        bam::Index::Csi(index) => Ok(index),
        bam::Index::Bai(_) => bail!("expected a CSI index"),
    }
}

/// Remove snippets untouched for a day, then the oldest until the folder is small enough.
fn prune(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let now = SystemTime::now();
    let mut kept: Vec<(SystemTime, u64, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let modified = meta.modified().unwrap_or(now);
        if now.duration_since(modified).unwrap_or_default() > MAX_AGE {
            let _ = fs::remove_file(entry.path());
        } else {
            kept.push((modified, meta.len(), entry.path()));
        }
    }
    kept.sort();
    let mut total: u64 = kept.iter().map(|(_, len, _)| len).sum();
    for (_, len, path) in kept {
        if total <= MAX_BYTES {
            break;
        }
        if fs::remove_file(path).is_ok() {
            total -= len;
        }
    }
}

fn home() -> Option<PathBuf> {
    env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
}

/// The user's cache folder for squint.
fn cache_dir() -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        return home().map(|h| h.join("Library/Caches/squint"));
    }
    if cfg!(windows) {
        return env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("squint"));
    }
    env::var_os("XDG_CACHE_HOME")
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .or_else(|| home().map(|h| h.join(".cache")))
        .map(|d| d.join("squint"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "@HD\tVN:1.6\tSO:unsorted\n@SQ\tSN:chr1\tLN:5000\n@SQ\tSN:chr2\tLN:5000\n";

    #[test]
    fn snippets_hold_the_aligned_records_sorted_and_indexed() {
        let dir = tempfile::tempdir().unwrap();
        let snippets = Snippets::in_dir(dir.path().to_path_buf(), HEADER).unwrap();
        let records: Vec<Record> = [
            "b\t0\tchr2\t100\t60\t4M\t*\t0\t0\tACGT\tIIII\tNM:i:0",
            "a\t0\tchr1\t300\t60\t2M1I1M\t*\t0\t0\tACGT\t*",
            "u\t4\t*\t0\t0\t*\t*\t0\t0\tACGT\tIIII",
        ]
        .iter()
        .map(|line| Record::parse(line).unwrap())
        .collect();
        let refs: Vec<&Record> = records.iter().collect();
        let path = snippets.bam(&refs).unwrap();
        let index = with_suffix(&path, ".csi");
        assert!(fs::metadata(&index).unwrap().len() < 1024);
        assert_eq!(
            csi::fs::read(&index).unwrap().reference_sequences().len(),
            2
        );
        assert_eq!(snippets.bam(&refs), Some(path.clone()));

        let mut reader = bam::io::reader::Builder.build_from_path(&path).unwrap();
        let header = reader.read_header().unwrap();
        let mut writer = sam::io::Writer::new(Vec::new());
        for record in reader.records() {
            writer
                .write_alignment_record(&header, &record.unwrap())
                .unwrap();
        }
        let text = String::from_utf8(writer.into_inner()).unwrap();
        assert_eq!(
            text,
            "a\t0\tchr1\t300\t60\t2M1I1M\t*\t0\t0\tACGT\t*\n\
             b\t0\tchr2\t100\t60\t4M\t*\t0\t0\tACGT\tIIII\tNM:i:0\n"
        );
        assert!(snippets.bam(&refs[2..]).is_none());
    }

    #[test]
    fn snippets_are_on_unless_turned_off() {
        assert!(enabled(None));
        assert!(enabled(Some("on")));
        assert!(enabled(Some("1")));
        for off in ["off", "OFF", "0", "false", "No"] {
            assert!(!enabled(Some(off)), "{off}");
        }
    }

    #[test]
    fn records_round_trip_through_sam_text() {
        let line = "q1\t99\tchr7\t1000\t60\t2S98M\t=\t1050\t150\tACGT\tIIII\tMI:Z:7/A\tXB:B:c,1,-2";
        assert_eq!(Record::parse(line).unwrap().to_sam(), line);
    }
}
