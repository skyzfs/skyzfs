#!/bin/bash
# The plants of #184 at 748d57a: a baseline, then each plant alone
# (plant.py, plants.json from mk.py). SCRATCH is the scratch directory
# with a clean worktree of the head at $SCRATCH/plant184; TARGET the
# cargo target directory; LOGS where the logs go.
S=${SCRATCH:?set SCRATCH}
N=$(cd "$(dirname "$0")" && pwd)
L=${LOGS:-$S/plantlogs184}
rm -rf $L; mkdir -p $L
export CARGO_TARGET_DIR=${TARGET:-$S/tnd} PLANT_TREE=$S/plant184 CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0
cd $S/plant184 || exit 9
R=$L/results.tsv
: > $R
echo "tree $(git rev-parse HEAD) $(git status --porcelain | wc -l) changed" >> $R
cargo test -p skyzfs-agent -p skyzfs-agent-cli > $L/base.log 2>&1; echo "base rc=$? $(grep -E '^test result:' $L/base.log | awk '{p+=$4; f+=$6} END {print p" passed "f" failed"}')" >> $R
python3 $N/plant.py $N/plants.json $R "$@"
echo "after: $(git status --porcelain | wc -l) changed" >> $R
echo plants-done >> $R
