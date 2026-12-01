#!/bin/bash
# The retire lines of the request log around Z's marks, and run2's round
# lines, from an aretain artifact directory (untrusted data: read only).
# Usage: bash window.sh ARTIFACT/aretain
R=$1
fz=$(awk -F'\t' '$2=="freeze-Z"{print $1}' "$R/marks.tsv")
tz=$(awk -F'\t' '$2=="thaw-Z"{print $1}' "$R/marks.tsv")
echo "freeze-Z $fz thaw-Z $tz"
awk -F'\t' -v a="$fz" -v b="$tz" '$3=="publish" && $5=="retire" && $1>=a-5e9 && $1<=b+5e9 {
    w = ($1>=a && $1<=b) ? "IN " : "out"; print w, $1, $8 }' "$R/requests.tsv" | cut -c1-120
echo "run2:"; cut -c1-80 "$R/cases/Z/run2.out"
echo "run2 TERM at (realtime) $(cat "$R/cases/Z/run2.term-at"); round lines seen:"; cat "$R/cases/Z/run2.rounds.tsv"
