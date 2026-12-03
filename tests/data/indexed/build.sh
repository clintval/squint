#!/usr/bin/env bash
# Rebuild the indexed BAM and CRAM from reads.sam, whose reads lie on hg38 chrM in ref.fa.
set -euo pipefail
cd "$(dirname "$0")"
samtools faidx ref.fa
samtools view -b --no-PG -o reads.bam reads.sam
samtools index reads.bam
samtools view -C --no-PG -T ref.fa -o reads.cram reads.sam
samtools index reads.cram
