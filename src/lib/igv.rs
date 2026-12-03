//! Links that open a locus in IGV desktop through its batch port.
//!
//! IGV listens on port 60151 for commands such as `load` and `goto`. When the
//! input file is known, a link loads it, without dropping other tracks, and
//! jumps to the locus; otherwise it only jumps.

use std::fmt::Write as _;
use std::path::Path;

use crate::record::Kind;
use crate::template::Template;

pub const PORT: u16 = 60151;

/// What a link loads into IGV, if anything.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Igv {
    /// An absolute path or URL to an indexed BAM or CRAM.
    pub file: Option<String>,
}

/// Bases shown either side of an alignment, and the widest gap merged into one locus.
const PAD: u64 = 20;
const MERGE: u64 = 1_000;

impl Igv {
    /// A link to `contig:start-end`, 1-based and inclusive.
    pub fn url(&self, contig: &str, start: u64, end: u64) -> String {
        self.url_many(&[(contig.to_string(), start, end)])
    }

    /// A link showing each locus side by side, as IGV does for several loci.
    pub fn url_many(&self, loci: &[(String, u64, u64)]) -> String {
        let locus = encode(
            &loci
                .iter()
                .map(|(contig, start, end)| format!("{contig}:{start}-{end}"))
                .collect::<Vec<_>>()
                .join(" "),
        );
        match &self.file {
            Some(file) => format!(
                "http://localhost:{PORT}/load?file={}&locus={locus}&merge=true",
                encode(file)
            ),
            None => format!("http://localhost:{PORT}/goto?locus={locus}"),
        }
    }
}

/// Every place a template aligns, padded, with nearby alignments merged: its
/// primary and supplementary records, and mates known only from mate fields.
pub fn loci(t: &Template) -> Vec<(String, u64, u64)> {
    loci_of([t])
}

/// Every place any of the templates aligns, as [`loci`] gives for one.
pub fn loci_of<'a>(templates: impl IntoIterator<Item = &'a Template>) -> Vec<(String, u64, u64)> {
    let mut spans: Vec<(String, u64, u64)> = templates
        .into_iter()
        .flat_map(|t| {
            t.records
                .iter()
                .filter(|r| r.is_mapped() && r.kind() != Kind::Secondary)
                .filter_map(|r| Some((r.contig.clone()?, r.pos, r.end())))
                .chain(
                    t.phantoms
                        .iter()
                        .map(|p| (p.contig.clone(), p.pos, p.end())),
                )
        })
        .collect();
    spans.sort();
    let mut out: Vec<(String, u64, u64)> = Vec::new();
    for (contig, start, end) in spans {
        match out.last_mut() {
            Some(last) if last.0 == contig && start <= last.2 + MERGE => last.2 = last.2.max(end),
            _ => out.push((contig, start, end)),
        }
    }
    for locus in &mut out {
        locus.1 = locus.1.saturating_sub(PAD).max(1);
        locus.2 += PAD;
    }
    out
}

fn encode(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~/:".contains(&b) {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

/// samtools view options whose value is a file that is not the input.
const TAKES_FILE: [&str; 12] = [
    "-o",
    "-U",
    "-T",
    "-t",
    "-L",
    "-R",
    "-N",
    "-X",
    "-D",
    "--output",
    "--reference",
    "--unoutput",
];

fn is_alignments(token: &str) -> bool {
    let path = token.split(['?', '#']).next().unwrap_or(token);
    Path::new(path)
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("bam") || e.eq_ignore_ascii_case("cram"))
}

fn is_url(token: &str) -> bool {
    ["http://", "https://", "ftp://", "s3://", "gs://"]
        .iter()
        .any(|scheme| token.starts_with(scheme))
}

/// The file IGV should load: the input path, or, for standard input, the
/// file named by the last `samtools view` in the header, which samtools records
/// as an `@PG` line when it writes the header.
pub fn source(input: &Path, header: &[String]) -> Option<String> {
    if input != Path::new("-") {
        let name = input.to_string_lossy();
        if is_url(&name) {
            return Some(name.into_owned());
        }
        return is_alignments(&name)
            .then(|| input.canonicalize().ok())
            .flatten()
            .map(|p| p.to_string_lossy().into_owned());
    }
    let command = header
        .iter()
        .rev()
        .filter(|line| line.starts_with("@PG"))
        .find_map(|line| {
            let cl = line.split('\t').find_map(|f| f.strip_prefix("CL:"))?;
            let tokens: Vec<&str> = cl.split_whitespace().collect();
            let view = tokens.iter().position(|t| *t == "view")?;
            tokens[..view]
                .iter()
                .any(|t| t.ends_with("samtools"))
                .then(|| tokens[view + 1..].to_vec())
        })?;
    let mut skip = false;
    for token in command {
        if skip {
            skip = false;
            continue;
        }
        if TAKES_FILE.contains(&token) {
            skip = true;
            continue;
        }
        if token.starts_with('-') || !is_alignments(token) {
            continue;
        }
        if is_url(token) {
            return Some(token.to_string());
        }
        return Path::new(token)
            .canonicalize()
            .ok()
            .map(|p| p.to_string_lossy().into_owned());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_load_the_file_then_jump() {
        let igv = Igv {
            file: Some("/data/my reads.bam".into()),
        };
        assert_eq!(
            igv.url("chr7", 100, 250),
            "http://localhost:60151/load?file=/data/my%20reads.bam&locus=chr7:100-250&merge=true"
        );
        assert_eq!(
            Igv::default().url("chr7", 100, 250),
            "http://localhost:60151/goto?locus=chr7:100-250"
        );
    }

    #[test]
    fn piped_records_name_their_file_in_the_header() {
        let header = vec![
            "@PG\tID:bwa\tPN:bwa\tCL:bwa mem ref.fa r1.fq".to_string(),
            "@PG\tID:samtools\tPN:samtools\tCL:samtools view -h -o out.bam https://example.org/a.bam chr7:1-100"
                .to_string(),
        ];
        assert_eq!(
            source(Path::new("-"), &header),
            Some("https://example.org/a.bam".into())
        );
    }
}
