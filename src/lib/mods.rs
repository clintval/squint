//! Base modification calls from the MM and ML tags.
//!
//! MM counts bases along the read as it was sequenced, so a reverse-strand
//! record's SEQ is reverse complemented first, and the call positions are
//! returned as indices into SEQ as stored.

use crate::record::{Op, Record};

/// Calls of one modification type: its readable name and (SEQ index, probability) pairs.
#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    pub label: String,
    pub calls: Vec<(usize, f64)>,
}

/// Why calls could not be placed on a record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dropped {
    /// The MN tag disagrees with SEQ, so MM no longer lines up with these bases.
    LengthMismatch,
}

pub fn label(code: &str) -> String {
    match code {
        "m" => "5mC",
        "h" => "5hmC",
        "f" => "5fC",
        "c" => "5caC",
        "a" => "6mA",
        "o" => "8oxoG",
        "g" => "5hmU",
        "e" => "5fU",
        "b" => "5caU",
        "n" => "xao",
        "21839" => "4mC",
        "17596" => "inosine",
        "17802" | "19227" | "19228" => "pseU",
        _ => return code.to_string(),
    }
    .to_string()
}

fn complement(base: u8) -> u8 {
    match base {
        b'A' => b'T',
        b'C' => b'G',
        b'G' => b'C',
        b'T' | b'U' => b'A',
        other => other,
    }
}

/// Every modification track on `record`, keeping only those whose label or MM code is in `keep`.
pub fn tracks(record: &Record, keep: Option<&[String]>) -> Result<Vec<Track>, Dropped> {
    let Some(mm) = record.field("MM").or_else(|| record.field("Mm")) else {
        return Ok(Vec::new());
    };
    let hard_clipped = record.cigar.iter().any(|(_, op)| *op == Op::HardClip);
    match record.int_field("MN") {
        Some(mn) if usize::try_from(mn).ok() != Some(record.seq.len()) => {
            return Err(Dropped::LengthMismatch);
        }
        None if hard_clipped => return Err(Dropped::LengthMismatch),
        _ => {}
    }
    let probs: Vec<f64> = record
        .field("ML")
        .or_else(|| record.field("Ml"))
        .map(|f| f.array().into_iter().map(|v| v / 255.0).collect())
        .unwrap_or_default();
    let reverse = record.is_reverse();
    let original: Vec<u8> = if reverse {
        record.seq.iter().rev().map(|b| complement(*b)).collect()
    } else {
        record.seq.clone()
    };
    let len = original.len();
    let mut out: Vec<Track> = Vec::new();
    let mut k = 0;
    for group in mm.value.split(';').filter(|g| !g.trim().is_empty()) {
        let mut parts = group.split(',');
        let head = parts.next().unwrap_or_default();
        let bytes = head.as_bytes();
        if bytes.len() < 3 {
            continue;
        }
        let (base, strand) = (bytes[0], bytes[1]);
        let codes_text = head[2..].trim_end_matches(['.', '?']);
        let codes: Vec<String> = if codes_text.chars().all(|c| c.is_ascii_digit()) {
            vec![codes_text.to_string()]
        } else {
            codes_text.chars().map(String::from).collect()
        };
        let target = if strand == b'-' {
            complement(base)
        } else {
            base
        };
        let sites: Vec<usize> = (0..len)
            .filter(|&i| base == b'N' || original[i] == target)
            .collect();
        let mut site: isize = -1;
        for delta in parts.filter_map(|d| d.trim().parse::<isize>().ok()) {
            site += delta + 1;
            for code in &codes {
                let prob = probs.get(k).copied();
                k += 1;
                let (Some(prob), Ok(i)) = (prob, usize::try_from(site)) else {
                    continue;
                };
                let Some(&index) = sites.get(i) else {
                    continue;
                };
                let name = label(code);
                if keep.is_some_and(|keep| {
                    !keep
                        .iter()
                        .any(|k| k == code || k.eq_ignore_ascii_case(&name))
                }) {
                    continue;
                }
                let stored = if reverse { len - 1 - index } else { index };
                match out.iter_mut().find(|t| t.label == name) {
                    Some(track) => track.calls.push((stored, prob)),
                    None => out.push(Track {
                        label: name,
                        calls: vec![(stored, prob)],
                    }),
                }
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONT: &str = "r\t4\t*\t0\t0\t*\t*\t0\t0\tGCATCAACG\tIIIIIIIII\tMM:Z:C+h?,0,1;C+m?,0,1;\tML:B:C,10,20,200,250";

    #[test]
    fn decodes_each_modification_on_its_own_track() {
        let record = Record::parse(ONT).unwrap();
        let tracks = tracks(&record, None).unwrap();
        let labels: Vec<&str> = tracks.iter().map(|t| t.label.as_str()).collect();
        assert_eq!(labels, ["5hmC", "5mC"]);
        let sites: Vec<usize> = tracks[1].calls.iter().map(|c| c.0).collect();
        assert_eq!(sites, [1, 7]);
        assert!((tracks[1].calls[1].1 - 250.0 / 255.0).abs() < 1e-9);
    }

    #[test]
    fn keeps_modifications_by_label_or_code() {
        let record = Record::parse(ONT).unwrap();
        for keep in ["5MC", "m"] {
            let tracks = tracks(&record, Some(&[keep.to_string()])).unwrap();
            let labels: Vec<&str> = tracks.iter().map(|t| t.label.as_str()).collect();
            assert_eq!(labels, ["5mC"], "{keep}");
        }
    }

    #[test]
    fn reverse_records_count_along_the_original_read() {
        let line = "r\t16\tchr1\t1\t60\t4M\t*\t0\t0\tGGAC\tIIII\tMM:Z:C+m?,0;\tML:B:C,255";
        let record = Record::parse(line).unwrap();
        let tracks = tracks(&record, None).unwrap();
        assert_eq!(tracks[0].calls, vec![(1, 1.0)]);
    }

    #[test]
    fn hard_clips_without_mn_drop_the_calls() {
        let line = "r\t2048\tchr1\t1\t60\t2H4M\t*\t0\t0\tACGT\tIIII\tMM:Z:C+m?,0;\tML:B:C,255";
        let record = Record::parse(line).unwrap();
        assert_eq!(tracks(&record, None), Err(Dropped::LengthMismatch));
    }
}
