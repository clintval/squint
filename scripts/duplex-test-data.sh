#!/usr/bin/env bash
# Rebuild tests/data/duplex-tp53.sam, one duplex family over TP53, and
# tests/data/duplex-tp53-families.sam, a run of neighboring families, from the public
# nf-core/fastquorum test reads (SRR6109255), aligned to chr17 and grouped by UMI.
set -euo pipefail

cd "$(dirname "$0")/.."
out="$PWD/tests/data/duplex-tp53.sam"
families="$PWD/tests/data/duplex-tp53-families.sam"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
cd "$work"

fgbio() { pixi exec --spec 'fgbio==4.1.1' fgbio -Xmx2g "$@"; }
samtools() { pixi exec --spec 'samtools==1.25' samtools "$@"; }
bwa() { pixi exec --spec 'bwa==0.7.19' bwa "$@"; }

data='https://raw.githubusercontent.com/nf-core/test-datasets/fastquorum'
for f in chr17.fa chr17.fa.amb chr17.fa.ann chr17.fa.bwt chr17.fa.fai chr17.fa.pac chr17.fa.sa chr17.dict; do
    curl -sfL -o "$f" "$data/references/$f"
done
for i in 1 2; do
    curl -sfL -o "r$i.fastq.gz" "$data/testdata/fastqs/tiny/SRR6109255_$i.fastq.gz"
done

fgbio FastqToBam --input r1.fastq.gz r2.fastq.gz --read-structures 10M1S+T 10M1S+T \
    --sample SRR6109255 --library SRR6109255 --output unmapped.bam
samtools fastq unmapped.bam \
    | bwa mem -t 4 -p -K 150000000 -Y chr17.fa - \
    | fgbio ZipperBams --unmapped unmapped.bam --ref chr17.fa --output mapped.bam
samtools sort --template-coordinate -o sorted.bam mapped.bam
fgbio GroupReadsByUmi --input sorted.bam --strategy paired --edits 1 --min-map-q 20 --output grouped.bam

samtools view --no-PG -h grouped.bam \
    | awk -F '\t' '/^@/ || $1 == "SRR6109255.89288" || $1 == "SRR6109255.6308"' > "$out"
samtools view --no-PG -h grouped.bam | awk -F '\t' '
    /^@/ { print; next }
    {
        for (i = 12; i <= NF; i++) {
            if ($i ~ /^MI:Z:/) {
                split(substr($i, 6), id, "/")
                if (id[1] + 0 >= 1133 && id[1] + 0 <= 1148) print
            }
        }
    }' > "$families"
