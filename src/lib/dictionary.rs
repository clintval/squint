//! SAM tag labels from the SAM tags specification and the tools that write tags.
//!
//! A tag can mean different things in different tools, so each entry belongs to
//! a program, and the programs in a file's `@PG` header lines choose between
//! them. The value's SAM type settles the rest.

use std::sync::OnceLock;

const TABLE: &str = include_str!("../../data/sam-tags.tsv");

/// How a tag's value is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Render {
    Seq,
    SeqJoined,
    Qual,
    QualJoined,
    Cigar,
    Md,
    Sa,
    /// Alternative hits, as in bwa's XA and XB.
    Hits,
    Json,
    Mod,
    Other,
}

impl Render {
    fn parse(text: &str) -> Self {
        match text {
            "seq" => Self::Seq,
            "seq-joined" => Self::SeqJoined,
            "qual" => Self::Qual,
            "qual-joined" => Self::QualJoined,
            "cigar" => Self::Cigar,
            "md" => Self::Md,
            "sa" => Self::Sa,
            "hits" => Self::Hits,
            "json" => Self::Json,
            "mod" => Self::Mod,
            _ => Self::Other,
        }
    }

    pub fn is_quality(self) -> bool {
        matches!(self, Self::Qual | Self::QualJoined)
    }

    pub fn is_sequence(self) -> bool {
        matches!(self, Self::Seq | Self::SeqJoined)
    }
}

/// What a tag is about; tags are listed by group, in this order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    Alignment,
    Identity,
    Consensus,
    Mods,
    Annotation,
    Original,
    Platform,
    Other,
}

impl Group {
    fn parse(text: &str) -> Self {
        match text {
            "alignment" => Self::Alignment,
            "identity" => Self::Identity,
            "consensus" => Self::Consensus,
            "mods" => Self::Mods,
            "annotation" => Self::Annotation,
            "original" => Self::Original,
            "platform" => Self::Platform,
            _ => Self::Other,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Alignment => "alignment",
            Self::Identity => "barcodes and IDs",
            Self::Consensus => "consensus",
            Self::Mods => "modifications",
            Self::Annotation => "annotation",
            Self::Original => "original data",
            Self::Platform => "instrument",
            Self::Other => "other",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub tag: String,
    pub kind: String,
    pub program: String,
    pub label: String,
    pub render: Render,
    pub pair: Option<String>,
    pub group: Group,
}

impl Entry {
    fn accepts(&self, kind: char) -> bool {
        self.kind.starts_with(kind)
    }
}

pub struct Dictionary {
    entries: Vec<Entry>,
}

impl Dictionary {
    pub fn builtin() -> &'static Self {
        static DICTIONARY: OnceLock<Dictionary> = OnceLock::new();
        DICTIONARY.get_or_init(|| Self::parse(TABLE))
    }

    fn parse(table: &str) -> Self {
        let mut lines = table.lines();
        let header: Vec<&str> = lines.next().unwrap_or_default().split('\t').collect();
        let col = |name: &str| header.iter().position(|h| *h == name);
        let (tag, kind, program, label, render, pair, group) = (
            col("tag"),
            col("type"),
            col("program"),
            col("label"),
            col("render"),
            col("pair"),
            col("group"),
        );
        let entries = lines
            .filter(|line| !line.trim().is_empty())
            .map(|line| {
                let cells: Vec<&str> = line.split('\t').collect();
                let get = |i: Option<usize>| i.and_then(|i| cells.get(i)).copied().unwrap_or("");
                Entry {
                    tag: get(tag).to_string(),
                    kind: get(kind).to_string(),
                    program: get(program).to_string(),
                    label: get(label).to_string(),
                    render: Render::parse(get(render)),
                    pair: Some(get(pair).to_string()).filter(|p| !p.is_empty()),
                    group: Group::parse(get(group)),
                }
            })
            .collect();
        Self { entries }
    }

    /// The entry for `tag` holding a value of SAM type `kind`, given the file's programs.
    pub fn lookup(&self, tag: &str, kind: char, programs: &[String]) -> Option<&Entry> {
        let typed: Vec<&Entry> = self
            .entries
            .iter()
            .filter(|e| e.tag == tag && e.accepts(kind))
            .collect();
        let from_program = typed.iter().copied().find(|e| {
            !e.program.is_empty() && programs.iter().any(|p| p.eq_ignore_ascii_case(&e.program))
        });
        let spec = typed.iter().copied().find(|e| e.program.is_empty());
        let only = {
            let mut programs: Vec<&str> = typed.iter().map(|e| e.program.as_str()).collect();
            programs.dedup();
            (programs.len() == 1).then(|| typed[0])
        };
        from_program
            .or(spec)
            .or(only)
            .or_else(|| typed.first().copied())
    }

    /// The requested tags, each followed by its family: the tag holding its
    /// qualities or probabilities, or the sequence those qualities belong to.
    pub fn family(&self, tags: &[String], programs: &[String]) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for tag in tags {
            let mut add = |t: &str| {
                if !out.iter().any(|o| o == t) {
                    out.push(t.to_string());
                }
            };
            add(tag);
            let rows = self.entries.iter().filter(|e| &e.tag == tag);
            let preferred = rows
                .clone()
                .find(|e| programs.iter().any(|p| p.eq_ignore_ascii_case(&e.program)))
                .or_else(|| rows.clone().find(|e| e.pair.is_some()));
            if let Some(pair) = preferred.and_then(|e| e.pair.as_deref()) {
                add(pair);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn programs(names: &[&str]) -> Vec<String> {
        names.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn the_header_chooses_between_meanings() {
        let d = Dictionary::builtin();
        let bwa = d.lookup("XS", 'i', &programs(&["bwa"])).unwrap();
        assert_eq!(bwa.program, "bwa");
        let star = d.lookup("XS", 'A', &programs(&["star"])).unwrap();
        assert_eq!(star.program, "STAR");
        let ms = d
            .lookup("ms", 'i', &programs(&["fgbio", "samtools"]))
            .unwrap();
        assert_eq!(ms.program, "samtools");
    }

    #[test]
    fn the_spec_meaning_wins_without_a_header() {
        let d = Dictionary::builtin();
        let nm = d.lookup("NM", 'i', &[]).unwrap();
        assert_eq!(nm.program, "");
    }

    #[test]
    fn the_type_settles_a_headerless_file() {
        let d = Dictionary::builtin();
        let zs = d.lookup("ZS", 'Z', &[]).unwrap();
        assert_eq!(zs.render, Render::Json);
    }

    #[test]
    fn asking_for_a_tag_brings_its_family() {
        let d = Dictionary::builtin();
        let got = d.family(&programs(&["CB", "MM", "NM"]), &programs(&["unmux"]));
        assert_eq!(got, programs(&["CB", "CY", "MM", "ML", "NM"]));
    }
}
