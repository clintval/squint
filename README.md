![Banner for squint](.github/img/squint_banner.svg)

---

[![Install with bioconda](https://img.shields.io/badge/Install%20with-bioconda-brightgreen.svg)](http://bioconda.github.io/recipes/squint/README.html)
[![Anaconda Version](https://anaconda.org/bioconda/squint/badges/version.svg)](http://bioconda.github.io/recipes/squint/README.html)
[![Build Status](https://github.com/clintval/squint/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/clintval/squint/actions/workflows/ci.yml?query=branch%3Amain)
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](LICENSE)
[![Language](https://img.shields.io/badge/language-rust-dea588.svg)](https://www.rust-lang.org/)

Draw SAM, BAM and CRAM templates in the terminal, at a glance.

Install with mamba, conda, or run directly with pixi:

```bash
pixi exec \
    -c conda-forge -c bioconda \
    squint --help
```

<details>
<summary>The full <code>squint --help</code></summary>

```console
❯ squint --help
Draw SAM, BAM and CRAM templates in the terminal, at a glance.

squint draws each template, the records that share a read name, in a box:
its reads on a shared reference axis in their true orientations, with
mismatches, insertions, deletions, clips and base qualities, then one row
per record with MAPQ, CIGAR, NM, AS and flags. Records are streamed:
neighbors that share a name are drawn together, and a mate that is not
next to its partner is drawn from the mate fields (RNEXT, PNEXT, MC).

COLORS

  FR     blue, the expected orientation of a proper pair
  RF     yellow, mates facing outward
  FF RR  magenta, mates on the same strand
  inter  cyan, mates on different contigs
  chrX   pink chip; chrY blue; chrM red; other contigs gray
  MAPQ   ○ ◔ ◑ ◕ ● from 0 to 60, red, yellow or green
  NM     green at 0, yellow from 2% of aligned bases, red from 5%
  AS     ▰▰▰▱▱ the score over the read's bases; XS red when it ties AS
  ✓      green for a proper pair; ! red or yellow for integrity problems

Unmapped templates are drawn as cards of bases, qualities and tags. Long
chimeric reads gain a read axis that places each alignment along the read.

EXAMPLES

  squint 'in.bam'
  samtools view -h 'in.bam' 'chr7:55191700-55192000' | squint
  squint --oneline 'in.bam' | less -R
  squint --tags=CB,RX 'unmapped.bam'

Usage: squint [OPTIONS] [INPUT]

Arguments:
  [INPUT]
          SAM, BAM or CRAM, or - for standard input. The format is detected.
          
          [default: -]

Options:
  -r, --reference <FASTA>
          Indexed FASTA that CRAM records were compressed against.

      --oneline
          One line per template instead of a box.

      --tags[=<TAG>]
          Show tags: --tags for every tag, --tags=CB,RX for only those.
          
          Asking for a tag also brings in its family, such as CY for CB and ML for MM.
          Unmapped templates always show their tags.

  -w, --width <COLUMNS>
          Width in columns; the terminal width up to 120 by default, or 100 when piped.

      --color <WHEN>
          When to color the output; auto honors NO_COLOR.
          
          [default: auto]
          [possible values: auto, always, never]

      --links <WHEN>
          Link each locus to IGV desktop, which must be running with its batch port (60151) on.
          
          A link loads the input file into IGV, alongside any open tracks, and jumps
          to the locus. For standard input, the file comes from the last
          samtools view in the header; without one, links only jump.
          
            auto    when writing to a terminal
            always  even when piped
            never   no links
          
          [default: auto]

  -n, --limit <N>
          Draw at most this many templates.

      --mods <MOD>
          Only these base modifications, such as 5mC or 6mA.

      --mod-threshold <P>
          Modification probability at or above which a call is drawn red.
          
          [default: 0.5]

  -h, --help
          Print help (see a summary with '-h')

  -V, --version
          Print version

MIT License 2026 · Clint Valentine
```

</details>

## Introduction

The tool `squint` draws each template, the records that share a read name, in its own box.
Reads sit on a shared reference axis in their true orientations, with mismatches, indels, clips and base qualities drawn in place.
Pairs facing each other are blue, mates on other contigs are cyan, and chrX, chrY and chrM get pink, blue and red chips.
Long chimeric reads gain a read axis and a list of junctions, and base modifications from MM and ML become their own strip.
Records stream through: neighbors that share a name are drawn together, and a mate drawn elsewhere is placed from RNEXT, PNEXT and MC.
Proper pairs get a green check, and records that disagree with themselves or their mate, in the spirit of Picard's `ValidateSamFile`, get a problems section in red.
Drawings are box drawing in color, honoring `NO_COLOR`.
In a terminal, each locus is a link that opens the input file at that spot in a running IGV desktop.

## Quick Start

Draw every template in a file, or pipe records in from `samtools`:

```console
❯ squint in.bam
❯ samtools view -h in.bam chr7:55174000-55175500 | squint
```

## Examples

The examples use public HG002 alignments from Genome in a Bottle:

```bash
GIAB=https://ftp-trace.ncbi.nlm.nih.gov/ReferenceSamples/giab/data/AshkenazimTrio/HG002_NA24385_son
ILLUMINA=$GIAB/NIST_HiSeq_HG002_Homogeneity-10953946/NHGRI_Illumina300X_AJtrio_novoalign_bams/HG002.GRCh38.60x.1.bam
HIFI=$GIAB/PacBio_HiFi-Revio_20231031/HG002_PacBio-HiFi-Revio_20231031_48x_GRCh38-GIABv3.bam
```

### A Read Pair Over EGFR Exon 19

Sort a region by name so mates arrive together, then draw one template.

```console
❯ samtools view -b "$ILLUMINA" chr7:55174000-55175500 | samtools sort -n -o egfr.bam
❯ samtools view -h egfr.bam | grep -e '^@' -e 'HISEQ1:18:H8VC6ADXX:1:2204:16730:51951' | squint
╭─ HISEQ1:18:H8VC6ADXX:1:2204:16730:51951 ─────────────────────────────────  FR  ✓  236 bp  2 rec ─╮
│           chr7   55,174,850         +50           +100           +150           +200  MAPQ       │
│          ─────────────┴──────────────┴──────────────┴──────────────┴──────────────┴──            │
│                                       ╭────────────────╮ 60 bp overlap                           │
│ R1                                    ◀━━━G━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━   ● 70       │
│                                       ▇▇▇▇▇▇▇▇▇▇▇▇▇▇▇▇▇▇▇▇▇▇▆▇▇▇██▇██████▇▆████▇▇▇▇              │
│ R2         ━━━━━━━━━━━━━━━━━━A━━━━━━━━━━━━G━━━━━━━━━━━━▶                              ● 70       │
│            ▇▇▇███████▇███████▂▆▇▇▇▇▇▇▇▇▇▇▇▇▇▇▇▇▇▇▇▇▇▇▇▇▇                                         │
├─ records ────────────────────────────────────────────────────────────────────────────────────────┤
│ R1       ◀ chr7:55,174,902     ●70  148M   NM 1 0.7%   AS 30            83   ✓ proper            │
│ R2       ▶ chr7:55,174,814     ●70  148M   NM 2 1.4%   AS 42            163  ✓ proper·mate rev   │
╰──────────────────────────────────────────────────────────────────────────────────────────────────╯
```

The bracket over the reads marks where R1 and R2 overlap.
Mismatched bases take IGV's colors, and each quality strip dips yellow below Q20 and red below Q10.

### One Line per Template

Scan many templates at once with `--oneline`, where upper half blocks are R1 and lower half blocks are R2.

```console
❯ samtools view egfr.bam | squint --oneline -n 8
template              orient insert  R1 ▀  R2 ▄  both █                  MAPQ   where
HISEQ1:…01:6654:56462 FR        434   ▄▄▄▄▄▄▄▄▄▄▄──────────▀▀▀▀▀▀▀▀▀▀▀   ●      chr7:55,175,277
HISEQ1:…1:10447:73174 FR        496   ▀▀▀▀▀▀▀▀▀▀────────────▄▄▄▄▄▄▄▄▄▄   ●●     chr7:55,174,880
HISEQ1:…02:8034:57260 FR        592   ▄▄▄▄▄▄▄▄▄──────────────▀▀▀▀▀▀▀▀▀   ●      chr7:55,174,170
HISEQ1:…02:8055:72947 FR        717   ▄▄▄▄▄▄▄──────────────────▀▀▀▀▀▀▀   ●      chr7:55,174,211
HISEQ1:…2:12159:53007 FR        757   ▀▀▀▀▀▀▀──────────────────▄▄▄▄▄▄▄   ●      chr7:55,175,160
HISEQ1:…3:14257:92162 FR        909   ▄▄▄▄▄▄────────────────────▀▀▀▀▀▀   ●      chr7:55,174,541
HISEQ1:…5:14812:18324 FR        524   ▀▀▀▀▀▀▀▀▀▀────────────▄▄▄▄▄▄▄▄▄▄   ●●     chr7:55,174,009
HISEQ1:…5:19262:98263 FR        580   ▄▄▄▄▄▄▄▄▄──────────────▀▀▀▀▀▀▀▀▀   ●●     chr7:55,174,877
```

A mate outside the fetched region is drawn faint, from the mate fields of the record that is present.

### A Long Read Split Between Two Chromosomes

A HiFi read aligned to chr7 with its last 7 kb on chrX, both parts at MAPQ 60.

```console
❯ read='m84039_230928_213653_s3/134873676/ccs'
❯ { samtools view -h "$HIFI" chr7:54954629-54954630; samtools view "$HIFI" chrX:64405403-64405404; } | grep -e '^@' -e "$read" | squint
╭─ m84039_230928_213653_s3/134873676/ccs ────────────────────────────────── single  2 rec (1 sup) ─╮
│           chr7        54,960,000        +5,000              chrX     64,410,000       MAPQ       │
│          ──┴───────────────┴───────────────┴───────── ╱╱   ───────────────┴──────────            │
│                                                 ╭────────── chr7 → chrX ──────────╮              │
│ read      ━━━━━━━━─━━━━─━━━C━━▾━━━━━━━━━━━━━━━━━▶7k╌       ◀━━▾━━━━━━━━━━━━━━━A─━━━╌╌ ●● 60·60   │
│   qual    ██████████████████████████████████████████       ██████████████████████████            │
│   5mC      ▇▆█▅▇▅▇▅█▅▇█▅▅█▆▅▄█▅█▇▅▅▇▇▆ ▆▇▄  ▂▃▅▁             ▅▁▂ ▂█▂ ▃▄ ▄▆▇▇▄▅▇▄█▅               │
├─ read axis ──────────────────────────────────────────────────────────────────────────────────────┤
│ read     0            5k             10k            15k              aligned to           MAPQ   │
│          ┴─────────────┴──────────────┴──────────────┴────────────                               │
│ prim     ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━▶┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄   chr7:54,954,629 +    ● 60   │
│ sup      ┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄◀━━━━━━━━━━━━━━━━━━━━━   chrX:64,405,403 −    ● 60   │
├─ junctions ──────────────────────────────────────────────────────────────────────────────────────┤
│ read 12,004  chr7:54,966,633 → chrX:64,412,439  no gap  inter-chromosomal                        │
├─ records ────────────────────────────────────────────────────────────────────────────────────────┤
│ read     ▶ chr7:54,954,629     ●60  12kM 1I 2D 7kS (10 ops)   NM 4 0.0%     0                    │
│ read sup ◀ chrX:64,405,403     ●60  7kM 2I 1D 12kS (8 ops)    NM 4 0.1%     2064                 │
╰──────────────────────────────────────────────────────────────────────────────────────────────────╯
```

The read axis places each alignment where it falls along the read, in the order it was sequenced.
The junctions list where one part leaves the reference and the next begins, and any bases between them.

### Methylation on a HiFi Read

A 30 kb HiFi read across the EGFR promoter, with its 5mC calls and phasing tags.

```console
❯ samtools view -h "$HIFI" chr7:55019000-55019100 \
    | grep -e '^@' -e 'm84039_230928_213653_s3/220989191/ccs' \
    | squint --tags=MM,np,rq,HP,PS
╭─ m84039_230928_213653_s3/220989191/ccs ────────────────────────────────────────── single  1 rec ─╮
│           chr7   54,995,000   +5,000     +10,000     +15,000    +20,000     +25,000   MAPQ       │
│          ─┴───────────┴──────────┴──────────┴───────────┴──────────┴───────────┴─────            │
│ read       ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━▶   ● 60       │
│   qual     ███▇████████████▇▇▇███████████████████▇██████████████████████████▇▇▇▇▇▇▇              │
│   diff     ▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁              │
│   5mC       ▅▅▆▆▅▇▅▆▇▅▆█▆ ▆▆▁▁▆▄▂▆▅ ▆▆▅▅▆▅▇▅▇▆▅▆▅▅▂▆▇▃▆▇ ▂▆▂█▄▇ ▆▄▇▄▇▆▇▄▆▄▅▃▃▂▃▃▅▅█              │
├─ records ────────────────────────────────────────────────────────────────────────────────────────┤
│ read     ▶ chr7:54,990,460     ●60  30kM 23I 34D (132 ops)   NM 69 0.2%    0                     │
├─ tags ───────────────────────────────────────────────────────────────────────────────────────────┤
│                                   read                                                           │
│ np full passes                    5                                                    consensus │
│ rq predicted accuracy             0.998293                                                       │
│ MM base modifications             C+m? ×550                                        modifications │
│ ML modification probabilities     550× ▄▆▆▆▇▆▆▆▃▆▆▅▆▅▇▇▆▆▆▅▄▆▅▅▅▅▆▆▆▄▅▂▃▃▃▂▁▂▃▃▃▂▂▄▃▂▃▂▂▃▃▃▂▃▆▆  │
│ HP haplotype                      1                                                   annotation │
│ PS phase set                      54609605                                                       │
╰──────────────────────────────────────────────────────────────────────────────────────────────────╯
```

Asking for MM brings in ML, the probabilities that go with it, as asking for CB brings in CY.
The diff strip summarizes mismatches and small indels when a read has too many to draw one by one.

### Unmapped Records from unmux

Unmapped templates are drawn as cards of bases, qualities and tags, with quality tags drawn under the sequences they belong to.

```console
❯ squint -n 1 splitseq.unmapped.bam
╭─ SRR13948565.1000001 ─────────────────────────────────────────────────── unmapped  1 rec  74 bp ─╮
│ cycle  1       10        20        30        40        50        60        70                    │
│        ┴────────┴─────────┴─────────┴─────────┴─────────┴─────────┴─────────┴────                │
│ SEQ    GGAGGTGGAGCACGAGCGTACGCGTTAGGACCCGAAAGATGGTGAACTATGCCTGGGCAGGGCGAAGCCAGAGG  74 bp         │
│ QUAL   ▇▇▇▇▇▇███████▇▄████████▇█████▇███████████████▇█████▄████▇█████▇▅█▆██▇▇▄▄▅▅  median Q36    │
├─ tags ───────────────────────────────────────────────────────────────────────────────────────────┤
│ CB cell barcode, corrected              CGTGGTTG-ATCATTCC-CTGGCATA              barcodes and IDs │
│ CY cell barcode quality                 ███████▇ ██▇███▇▆ ████████                               │
│ RG read group                           splitseq                                                 │
│ RX UMI bases                            TAATATCTTA                                               │
│ QX UMI quality                          ▅▅▇▇▇█████                                               │
╰──────────────────────────────────────────────────────────────────────────────────────────────────╯
```

Tag labels come from the SAM tags specification and from the tools that write each tag, chosen by the `@PG` lines in the header.
Tags are listed by group, such as alignment, barcodes and IDs, or consensus, and alphabetically within each group.

## Development and Testing

See the [contributing guide](./CONTRIBUTING.md) for more information.
