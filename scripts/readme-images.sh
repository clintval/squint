#!/usr/bin/env bash
# Redraw the README images from public Genome in a Bottle data, running each README example.
set -euo pipefail

cd "$(dirname "$0")/.."
cargo build --release --quiet

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

# Remote reads download their index to the working directory, so samtools runs in the scratch one.
samtools() { (cd "$work" && pixi exec samtools "$@"); }
squint() { ./target/release/squint --color always --links never --width 100 "$@"; }
image() { python3 -I scripts/ansi2svg.py "$1" > ".github/img/$2.svg"; }

GIAB='https://ftp-trace.ncbi.nlm.nih.gov/ReferenceSamples/giab/data/AshkenazimTrio/HG002_NA24385_son'
ILLUMINA="$GIAB/NIST_HiSeq_HG002_Homogeneity-10953946/NHGRI_Illumina300X_AJtrio_novoalign_bams/HG002.GRCh38.60x.1.bam"
HIFI="$GIAB/PacBio_HiFi-Revio_20231031/HG002_PacBio-HiFi-Revio_20231031_48x_GRCh38-GIABv3.bam"

cd "$work"
samtools view -b "$ILLUMINA" 'chr7:55200000-55202000' | samtools sort -n -o 'egfr.bam'
cd - > /dev/null

pair='HISEQ1:18:H8VC6ADXX:2:2115:3366:92529'
samtools view -h "$work/egfr.bam" | grep -e '^@' -e "$pair" | squint | image 'A read pair in EGFR' egfr-pair
samtools view -h "$work/egfr.bam" | grep -e '^@' -e "$pair" | squint --bases --at 'chr7:55,201,000' | image 'The EGFR pair base by base' egfr-bases
squint --oneline -n 8 "$work/egfr.bam" | image 'One line per template' oneline

read='m84039_230928_213653_s3/134873676/ccs'
{
    samtools view -h "$HIFI" 'chr7:54954629-54954630'
    samtools view "$HIFI" 'chrX:64405403-64405404'
} | grep -e '^@' -e "$read" | squint --tags | image 'A HiFi read split between chr7 and chrX, with every tag' split

samtools view -h "$HIFI" 'chr7:55019000-55019100' \
    | grep -e '^@' -e 'm84039_230928_213653_s3/220989191/ccs' \
    | squint --tags=MM,np,rq,HP,PS | image '5mC calls on a HiFi read' hifi-5mc

squint 'tests/data/duplex-tp53.sam' | image 'A duplex UMI family over TP53' duplex-family
squint --oneline 'tests/data/duplex-tp53-families.sam' | image 'UMI families over TP53, one per line' duplex-oneline

read='m84039_230928_213653_s3/187503043/ccs'
{
    samtools view -h "$HIFI" 'chr7:50654723-50654724'
    samtools view "$HIFI" 'chr8:436291-436292'
    samtools view "$HIFI" 'chr1:217206192-217206193'
} | grep -e '^@' -e "$read" | squint | image 'A HiFi read across chr7, chr8 and chr1' jumps
