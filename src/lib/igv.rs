//! Links that open a locus in IGV desktop.
//!
//! IGV listens on port 60151 for commands such as `load` and `goto`. When the
//! input file is known, a link loads it, without dropping other tracks, and
//! jumps to the locus; otherwise it only jumps. When igvlink handles `igv://`
//! links, the same commands go through it, which starts IGV when it is closed.

use std::collections::HashMap;
use std::env;
use std::fmt::Write as _;
use std::hash::BuildHasher;
use std::path::{Path, PathBuf};

use crate::record::{Kind, Record};
use crate::template::Template;

pub const PORT: u16 = 60151;

/// The environment variable that picks the kind of link: `igvlink` or `http`.
pub const SCHEME_VAR: &str = "SQUINT_IGV";

/// How a link reaches IGV.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scheme {
    /// An `http://localhost` link to IGV's batch port, which needs IGV running.
    #[default]
    Http,
    /// An `igv://` link that igvlink carries out, starting IGV when it is closed.
    Igvlink,
}

impl Scheme {
    /// The scheme set by `SQUINT_IGV`, else igvlink when it handles `igv://` links here.
    pub fn detect() -> Self {
        match env::var(SCHEME_VAR)
            .map(|v| v.to_ascii_lowercase())
            .as_deref()
        {
            Ok("igvlink") => Self::Igvlink,
            Ok("http") => Self::Http,
            _ if igvlink_registered() => Self::Igvlink,
            _ => Self::Http,
        }
    }
}

/// What a link loads into IGV, if anything, and how it reaches IGV.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Igv {
    /// An absolute path or URL to an indexed BAM or CRAM.
    pub file: Option<String>,
    /// The IGV genome the reads align to, such as hg38.
    pub genome: Option<String>,
    pub scheme: Scheme,
    /// A small BAM of the linked reads, loaded beside `file`, and its track name.
    pub snippet: Option<(String, String)>,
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
        let base = match self.scheme {
            Scheme::Http => format!("http://localhost:{PORT}/"),
            Scheme::Igvlink => "igv://".to_string(),
        };
        // IGV skips a genome that is already open, so naming it on every link is safe.
        let genome = self
            .genome
            .as_ref()
            .map(|g| format!("genome={}&", encode(g)))
            .unwrap_or_default();
        let tracks: Vec<(&str, &str)> = self
            .file
            .iter()
            .map(|file| (file.as_str(), basename(file)))
            .chain(self.snippet.iter().map(|(f, n)| (f.as_str(), n.as_str())))
            .collect();
        // IGV splits files and names on commas, pairing them in order.
        let list = |parts: Vec<&str>| {
            parts
                .iter()
                .map(|p| encode(&p.replace(',', "_")))
                .collect::<Vec<_>>()
                .join(",")
        };
        match (&self.file, &self.genome, self.scheme) {
            _ if !tracks.is_empty() => format!(
                "{base}load?file={}&name={}&{genome}locus={locus}&merge=true",
                list(tracks.iter().map(|t| t.0).collect()),
                list(tracks.iter().map(|t| t.1).collect())
            ),
            // Only igvlink goes to a locus after a load without a file; the batch port ignores it.
            (None, Some(_), Scheme::Igvlink) => format!("{base}load?{genome}locus={locus}"),
            _ => format!("{base}goto?locus={locus}"),
        }
    }
}

/// The last part of a path or URL, ignoring any query.
fn basename(file: &str) -> &str {
    let file = file.split(['?', '#']).next().unwrap_or(file);
    file.trim_end_matches('/')
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(file)
}

/// The track name for `records`: their shared read name, else their molecule.
pub fn track_name(records: &[&Record]) -> String {
    let first = records.first().map_or("", |r| r.name.as_str());
    if records.iter().all(|r| r.name == first) {
        return first.to_string();
    }
    records.iter().find_map(|r| r.field("MI")).map_or_else(
        || first.to_string(),
        |f| format!("MI {}", crate::family::molecule(&f.value).0),
    )
}

/// IGV genomes by the length of their first chromosome, and by assembly names.
const GENOMES: [(u64, &str, &[&str]); 6] = [
    (248_956_422, "hg38", &["hg38", "grch38"]),
    (249_250_621, "hg19", &["hg19", "grch37", "b37", "hs37d5"]),
    (247_249_719, "hg18", &["hg18", "ncbi36"]),
    (195_154_279, "mm39", &["mm39", "grcm39"]),
    (195_471_971, "mm10", &["mm10", "grcm38"]),
    (282_763_074, "rn6", &["rn6", "rnor_6.0", "rnor6"]),
];

/// The IGV genome of a header: by its first chromosome's length, else by its `@SQ` AS values.
pub fn genome<S: BuildHasher>(
    lengths: &HashMap<String, u64, S>,
    assemblies: &[String],
) -> Option<String> {
    let first = ["chr1", "1"].iter().find_map(|name| lengths.get(*name));
    first
        .and_then(|len| GENOMES.iter().find(|(l, _, _)| l == len))
        .or_else(|| {
            assemblies.iter().find_map(|a| {
                let a = a.to_ascii_lowercase();
                GENOMES
                    .iter()
                    .find(|(_, _, names)| names.contains(&a.as_str()))
            })
        })
        .map(|(_, id, _)| (*id).to_string())
}

fn home() -> Option<PathBuf> {
    env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
}

/// Whether `igvlink register` made igvlink the handler of `igv://` links for this user.
#[cfg(target_os = "macos")]
fn igvlink_registered() -> bool {
    home().is_some_and(|h| h.join("Applications/igvlink.app").is_dir())
}

/// Whether `igvlink register` made igvlink the handler of `igv://` links for this user.
#[cfg(all(unix, not(target_os = "macos")))]
fn igvlink_registered() -> bool {
    let config = env::var_os("XDG_CONFIG_HOME")
        .filter(|c| !c.is_empty())
        .map(PathBuf::from)
        .or_else(|| home().map(|h| h.join(".config")));
    config
        .and_then(|c| std::fs::read_to_string(c.join("mimeapps.list")).ok())
        .is_some_and(|text| handles_igv(&text))
}

#[cfg(not(unix))]
fn igvlink_registered() -> bool {
    false
}

/// Whether a `mimeapps.list` makes igvlink the default handler of `igv://` links.
#[cfg_attr(target_os = "macos", allow(dead_code))]
fn handles_igv(mimeapps: &str) -> bool {
    let mut defaults = false;
    for line in mimeapps.lines().map(str::trim) {
        if line.starts_with('[') {
            defaults = line == "[Default Applications]";
        } else if defaults
            && let Some((key, value)) = line.split_once('=')
            && key.trim() == "x-scheme-handler/igv"
        {
            return value.split(';').next().map(str::trim) == Some("igvlink.desktop");
        }
    }
    false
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

/// Whether a local BAM or CRAM has the index IGV needs beside it.
fn indexed(path: &Path) -> bool {
    let beside = |suffix: &str| {
        let mut name = path.as_os_str().to_owned();
        name.push(suffix);
        Path::new(&name).exists()
    };
    beside(".bai") || beside(".csi") || beside(".crai") || path.with_extension("bai").exists()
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
            .filter(|p| indexed(p))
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
            .filter(|p| indexed(p))
            .map(|p| p.to_string_lossy().into_owned());
    }
    None
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn links_load_the_file_then_jump() {
        let igv = Igv {
            file: Some("/data/my reads.bam".into()),
            ..Igv::default()
        };
        assert_eq!(
            igv.url("chr7", 100, 250),
            "http://localhost:60151/load?file=/data/my%20reads.bam&name=my%20reads.bam&locus=chr7:100-250&merge=true"
        );
        assert_eq!(
            Igv::default().url("chr7", 100, 250),
            "http://localhost:60151/goto?locus=chr7:100-250"
        );
    }

    #[test]
    fn igvlink_links_carry_the_same_commands() {
        let igv = Igv {
            file: Some("/data/my reads.bam".into()),
            genome: None,
            scheme: Scheme::Igvlink,
            snippet: None,
        };
        assert_eq!(
            igv.url("chr7", 100, 250),
            "igv://load?file=/data/my%20reads.bam&name=my%20reads.bam&locus=chr7:100-250&merge=true"
        );
        let igv = Igv {
            file: None,
            genome: None,
            scheme: Scheme::Igvlink,
            snippet: None,
        };
        assert_eq!(igv.url("chr7", 100, 250), "igv://goto?locus=chr7:100-250");
    }

    #[test]
    fn links_name_the_genome_where_igv_can_use_it() {
        let mut igv = Igv {
            file: Some("/data/a.bam".into()),
            genome: Some("hg38".into()),
            scheme: Scheme::Http,
            snippet: None,
        };
        assert_eq!(
            igv.url("chr7", 100, 250),
            "http://localhost:60151/load?file=/data/a.bam&name=a.bam&genome=hg38&locus=chr7:100-250&merge=true"
        );
        igv.file = None;
        assert_eq!(
            igv.url("chr7", 100, 250),
            "http://localhost:60151/goto?locus=chr7:100-250"
        );
        igv.scheme = Scheme::Igvlink;
        assert_eq!(
            igv.url("chr7", 100, 250),
            "igv://load?genome=hg38&locus=chr7:100-250"
        );
    }

    #[test]
    fn links_load_a_named_snippet_beside_the_input() {
        let mut igv = Igv {
            file: Some("https://host/a,b.bam?x=1".into()),
            snippet: Some(("/cache/1f.bam".into(), "MI 7".into())),
            ..Igv::default()
        };
        assert_eq!(
            igv.url("chr7", 100, 250),
            "http://localhost:60151/load?file=https://host/a_b.bam%3Fx%3D1,/cache/1f.bam\
             &name=a_b.bam,MI%207&locus=chr7:100-250&merge=true"
        );
        igv.file = None;
        assert_eq!(
            igv.url("chr7", 100, 250),
            "http://localhost:60151/load?file=/cache/1f.bam&name=MI%207&locus=chr7:100-250&merge=true"
        );
    }

    #[test]
    fn tracks_take_the_read_name_or_the_molecule() {
        let record = |name: &str, mi: &str| {
            Record::parse(&format!(
                "{name}\t0\tchr1\t100\t60\t4M\t*\t0\t0\tACGT\tIIII{mi}"
            ))
            .unwrap()
        };
        let (a, b) = (record("a", ""), record("a", ""));
        assert_eq!(track_name(&[&a, &b]), "a");
        let (a, b) = (record("a", "\tMI:Z:7/A"), record("b", "\tMI:Z:7/B"));
        assert_eq!(track_name(&[&a, &b]), "MI 7");
        let b = record("b", "");
        assert_eq!(track_name(&[&record("a", ""), &b]), "a");
    }

    #[test]
    fn genomes_come_from_chromosome_lengths_or_assembly_names() {
        let lengths = |name: &str, len: u64| HashMap::from([(name.to_string(), len)]);
        assert_eq!(
            genome(&lengths("chr1", 248_956_422), &[]).as_deref(),
            Some("hg38")
        );
        assert_eq!(
            genome(&lengths("1", 249_250_621), &[]).as_deref(),
            Some("hg19")
        );
        assert_eq!(
            genome(&lengths("chr7", 3000), &["GRCh38".into()]).as_deref(),
            Some("hg38")
        );
        assert_eq!(
            genome(&lengths("chr1", 248_956_422), &["GRCm39".into()]).as_deref(),
            Some("hg38")
        );
        assert_eq!(
            genome(&lengths("chr1", 282_763_074), &[]).as_deref(),
            Some("rn6")
        );
        assert_eq!(
            genome(&lengths("chr7", 3000), &["Rnor_6.0".into()]).as_deref(),
            Some("rn6")
        );
        assert_eq!(genome(&lengths("chr7", 3000), &[]), None);
    }

    #[test]
    fn mimeapps_default_decides_the_igv_handler() {
        let set = "[Default Applications]\ntext/html=firefox.desktop\nx-scheme-handler/igv=igvlink.desktop\n";
        assert!(handles_igv(set));
        assert!(handles_igv(
            "[Default Applications]\nx-scheme-handler/igv=igvlink.desktop;other.desktop;\n"
        ));
        assert!(!handles_igv(
            "[Default Applications]\nx-scheme-handler/igv=other.desktop;igvlink.desktop\n"
        ));
        assert!(!handles_igv(
            "[Added Associations]\nx-scheme-handler/igv=igvlink.desktop\n"
        ));
        assert!(!handles_igv(""));
    }

    #[test]
    fn only_indexed_local_files_are_loaded() {
        let dir = tempfile::tempdir().unwrap();
        let bam = dir.path().join("a.bam");
        fs::write(&bam, "").unwrap();
        assert_eq!(source(&bam, &[]), None);
        fs::write(dir.path().join("a.bai"), "").unwrap();
        assert!(source(&bam, &[]).is_some());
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
