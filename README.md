![Banner for squint](.github/img/squint_banner.svg)

---

[![Build Status](https://github.com/clintval/squint/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/clintval/squint/actions/workflows/ci.yml?query=branch%3Amain)
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](LICENSE)
[![Language](https://img.shields.io/badge/language-rust-dea588.svg)](https://www.rust-lang.org/)

Draw SAM, BAM and CRAM templates in the terminal, at a glance.

Install from source with cargo:

```console
❯ cargo install --git https://github.com/clintval/squint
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

      --image <WHEN>
          Show the drawing as an inline image when the terminal supports it.
          
            auto    in terminals that show images, when not piped
            always  even when piped, falling back to the iTerm2 escape
            never   box drawing only
          
          [default: auto]

      --svg <SVG>
          Write the drawings as one SVG to this file, or - for standard output.

      --theme <THEME>
          Colors for images and SVG: light, dark, or auto.
          
          For SVG files, auto follows the viewer's light or dark preference;
          for inline images, it follows COLORFGBG and otherwise draws dark.

          Possible values:
          - auto:  Light, switching to dark when the viewer prefers it
          - light
          - dark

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
In a terminal that can show images, the drawing is an inline SVG; everywhere else it is box drawing in color, honoring `NO_COLOR`.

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

<img src=".github/img/egfr-pair.svg" width="100%" alt="An Illumina read pair over EGFR exon 19 on a shared chr7 axis, R1 reverse and R2 forward, overlapping by 60 bp, with three mismatched bases in color and a quality trace under each read.">

<details>
<summary>Command and output</summary>

```console
❯ samtools view -b "$ILLUMINA" chr7:55174000-55175500 | samtools sort -n -o egfr.bam
❯ samtools view -h egfr.bam | grep -e '^@' -e 'HISEQ1:18:H8VC6ADXX:1:2204:16730:51951' | squint
╭─ HISEQ1:18:H8VC6ADXX:1:2204:16730:51951 ───────────────────────────────────  FR   236 bp  2 rec ─╮
│ chr7             55,174,850         +50           +100           +150           +200  MAPQ       │
│          ─────────────┴──────────────┴──────────────┴──────────────┴──────────────┴──            │
│                                       ╭────────────────╮ 60 bp overlap                           │
│ R1                                    ◀━━━G━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━   ● 70       │
│                                       ▇▇▇▇▇▇▇▇▇▇▇▇▇▇▇▇▇▇▇▇▇▇▆▇▇▇██▇██████▇▆████▇▇▇▇              │
│ R2         ━━━━━━━━━━━━━━━━━━A━━━━━━━━━━━━G━━━━━━━━━━━━▶                              ● 70       │
│            ▇▇▇███████▇███████▂▆▇▇▇▇▇▇▇▇▇▇▇▇▇▇▇▇▇▇▇▇▇▇▇▇▇                                         │
├─ records ────────────────────────────────────────────────────────────────────────────────────────┤
│ R1       ◀ chr7:55,174,902     ●70  148M             NM 1     AS 30     83   proper              │
│ R2       ▶ chr7:55,174,814     ●70  148M             NM 2     AS 42     163  proper·mate rev     │
╰──────────────────────────────────────────────────────────────────────────────────────────────────╯
```

</details>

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

<img src=".github/img/split.svg" width="100%" alt="A PacBio HiFi read on a broken axis: its primary alignment on chr7 and its supplementary alignment on chrX, joined by a bracket labeled chr7 to chrX, with 5mC calls under both parts.">

<details>
<summary>Command and output</summary>

```console
❯ read='m84039_230928_213653_s3/134873676/ccs'
❯ { samtools view -h "$HIFI" chr7:54954629-54954630; samtools view "$HIFI" chrX:64405403-64405404; } | grep -e '^@' -e "$read" | squint
╭─ m84039_230928_213653_s3/134873676/ccs ────────────────────────────────── single  2 rec (1 sup) ─╮
│ chr7       54,955,000   +5,000          +10,000             chrX     64,410,000       MAPQ       │
│          ──┴───────────────┴───────────────┴───────── ╱╱   ───────────────┴──────────            │
│                                                 ╭────────── chr7 → chrX ──────────╮              │
│ read      ━━━━━━━━─━━━━─━━━C━━▾━━━━━━━━━━━━━━━━━━7k╌       ◀━━▾━━━━━━━━━━━━━━━A─━━━╌╌ ●● 60·60   │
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
│ read     ▶ chr7:54,954,629     ●60  12kM 1I 2D 7kS (10 ops)  NM 4      0                         │
│ read sup ◀ chrX:64,405,403     ●60  7kM 2I 1D 12kS (8 ops)  NM 4       2064                      │
╰──────────────────────────────────────────────────────────────────────────────────────────────────╯
```

</details>

The read axis places each alignment where it falls along the read, in the order it was sequenced.
The junctions list where one part leaves the reference and the next begins, and any bases between them.

### Methylation on a HiFi Read

A 30 kb HiFi read across the EGFR promoter, with its 5mC calls and phasing tags.

<img src=".github/img/hifi-5mc.svg" width="100%" alt="A 30 kb PacBio HiFi read on chr7 with purple insertion marks and colored mismatch ticks along it, a quality trace beneath, and a strip of 5mC calls, red where methylated and blue where not.">

<details>
<summary>Command and output</summary>

```console
❯ samtools view -h "$HIFI" chr7:55019000-55019100 \
    | grep -e '^@' -e 'm84039_230928_213653_s3/220989191/ccs' \
    | squint --tags=MM,np,rq,HP,PS
╭─ m84039_230928_213653_s3/220989191/ccs ────────────────────────────────────────── single  1 rec ─╮
│ chr7      54,990,000          +10,000    +15,000     +20,000    +25,000     +30,000   MAPQ       │
│          ─┴───────────┴──────────┴──────────┴───────────┴──────────┴───────────┴─────            │
│ read       ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━▶   ● 60       │
│   qual     ███▇████████████▇▇▇███████████████████▇██████████████████████████▇▇▇▇▇▇▇              │
│   diff     ▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁              │
│   5mC       ▅▅▆▆▅▇▅▆▇▅▆█▆ ▆▆▁▁▆▄▂▆▅ ▆▆▅▅▆▅▇▅▇▆▅▆▅▅▂▆▇▃▆▇ ▂▆▂█▄▇ ▆▄▇▄▇▆▇▄▆▄▅▃▃▂▃▃▅▅█              │
├─ records ────────────────────────────────────────────────────────────────────────────────────────┤
│ read     ▶ chr7:54,990,460     ●60  30kM 23I 34D (132 ops)  NM 69      0                         │
├─ tags ───────────────────────────────────────────────────────────────────────────────────────────┤
│                                   read                                                           │
│ MM base modifications             C+m? ×550                                                      │
│ ML modification probabilities     550× ▄▆▆▆▇▆▆▆▃▆▆▅▆▅▇▇▆▆▆▅▄▆▅▅▅▅▆▆▆▄▅▂▃▃▃▂▁▂▃▃▃▂▂▄▃▂▃▂▂▃▃▃▂▃▆▆  │
│ np full passes (ccs)              5                                                              │
│ rq predicted accuracy             0.998293                                                       │
│ HP haplotype                      1                                                              │
│ PS phase set                      54609605                                                       │
╰──────────────────────────────────────────────────────────────────────────────────────────────────╯
```

</details>

Asking for MM brings in ML, the probabilities that go with it, as asking for CB brings in CY.
The diff strip summarizes mismatches and small indels when a read has too many to draw one by one.

### Unmapped Records from unmux

Unmapped templates are drawn as cards of bases, qualities and tags, with quality tags drawn under the sequences they belong to.

<img src=".github/img/splitseq.svg" width="100%" alt="An unmapped SPLiT-seq record: its 74 bases with a quality trace, the three-part cell barcode in green with its qualities, the UMI in purple with its qualities, and the read group.">

<details>
<summary>Command and output</summary>

```console
❯ squint -n 1 splitseq.unmapped.bam
╭─ SRR13948565.1000001 ─────────────────────────────────────────────────── unmapped  1 rec  74 bp ─╮
│ cycle  1       10        20        30        40        50        60        70                    │
│        ┴────────┴─────────┴─────────┴─────────┴─────────┴─────────┴─────────┴────                │
│ SEQ    GGAGGTGGAGCACGAGCGTACGCGTTAGGACCCGAAAGATGGTGAACTATGCCTGGGCAGGGCGAAGCCAGAGG  74 bp         │
│ QUAL   ▇▇▇▇▇▇███████▇▄████████▇█████▇███████████████▇█████▄████▇█████▇▅█▆██▇▇▄▄▅▅  median Q36    │
├─ tags ───────────────────────────────────────────────────────────────────────────────────────────┤
│ CB cell barcode, corrected (unmux)      CGTGGTTG-ATCATTCC-CTGGCATA                               │
│ CY cell barcode quality                 ███████▇ ██▇███▇▆ ████████                               │
│ RX UMI bases                            TAATATCTTA                                               │
│ QX UMI quality                          ▅▅▇▇▇█████                                               │
│ RG read group                           splitseq                                                 │
╰──────────────────────────────────────────────────────────────────────────────────────────────────╯
```

</details>

Tag labels come from the SAM tags specification and from the tools that write each tag, chosen by the `@PG` lines in the header.

### Images and SVG

In iTerm2, WezTerm, VS Code, Kitty and Ghostty, `squint` sends each drawing as an inline image under a line with the template's name, and keeps the records as text below it.
Images are left out with `--oneline` and when the output is piped.
Write the same drawings to a file with `--svg`; the figures above were drawn that way, and follow the viewer's light or dark preference.

```console
❯ squint --svg egfr.svg egfr.bam
❯ squint --image never in.bam | less -R
```

## Development and Testing

See the [contributing guide](./CONTRIBUTING.md) for more information.
