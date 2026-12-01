#!/bin/bash
# Append the review's scratch tests to a worktree of the head ($1).
N=$(cd "$(dirname "$0")" && pwd)
T=${1:?the tree}
cat $N/scratch-program-tests.rs >> $T/crates/skyzfs-agent/src/program/tests.rs
cat $N/scratch-retain-tests.rs >> $T/crates/skyzfs-agent/src/engine/retain/tests.rs
cat $N/scratch-cli-tests.rs >> $T/bins/skyzfs-agent/tests/program.rs
