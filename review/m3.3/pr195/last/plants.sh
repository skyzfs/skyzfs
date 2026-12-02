#!/bin/bash
# Last look at #195 (head 6e1d7df): textual plants, one at a time, each
# restored with git checkout. Usage: plants.sh <name>...
# Results go to $R/plant-<name>.log.
set -u
SP=/tmp/claude-0/-home-user-skyzfs/45f99004-c74b-52a4-9cb9-2e7f809c97dd/scratchpad
R=$SP/r195c
W=$SP/pr195
export CARGO_TARGET_DIR=$SP/target CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0
cd "$W" || exit 2

plant() {
  local name=$1 file=$2 old=$3 new=$4; shift 4
  local log=$R/plant-$name.log
  : > "$log"
  if ! python3 -I - "$file" "$old" "$new" <<'EOF' >> "$log" 2>&1
import sys
path, old, new = sys.argv[1], sys.argv[2], sys.argv[3]
text = open(path).read()
n = text.count(old)
if n != 1:
    print(f"PLANT NOT APPLIED: {n} matches in {path}")
    sys.exit(1)
open(path, "w").write(text.replace(old, new))
print(f"PLANT APPLIED in {path}")
EOF
  then
    echo "plant $name: not applied" >> "$log"
    return
  fi
  git diff --stat -- "$file" >> "$log"
  for cmd in "$@"; do
    echo "=== $cmd" >> "$log"
    bash -c "$cmd" >> "$log" 2>&1
    echo "=== exit $?" >> "$log"
  done
  git checkout -- "$file"
  echo "restored: $(git status --short "$file" | wc -l) changes left in $file" >> "$log"
}

LOCAL='cargo test -p skyzfs-local --lib'
UPLOAD='cargo test -p skyzfs-upload'
DAEMON='cargo test -p skyzfsd --features test-hooks --lib'
AGENT='cargo test -p skyzfs-agent --lib'

for p in "$@"; do
case $p in
# F7 reversed (the first look's plant x, reversed): a person's give-up without Unrecognized in its silence.
xr) plant xr crates/skyzfs-agent/src/plan.rs \
     "                        Code::Ended | Code::NoAnswer | Code::NoUpload | Code::Unrecognized," \
     "                        Code::Ended | Code::NoAnswer | Code::NoUpload," \
     "cargo test -p skyzfs-agent --lib review_probe -- --nocapture" "$AGENT" ;;
# The withdraw clause of the give-up's silence ignored (pins the third new row).
w) plant w crates/skyzfs-agent/src/plan.rs \
     "            !seen.withdrawn
                && matches!(" \
     "            true
                && matches!(" \
     "$AGENT" ;;
# N5 reversed: the stop's text not trimmed.
n5r) plant n5r crates/skyzfs-agent/src/engine.rs \
     "        } if *said == code && !text.trim().is_empty() => {
            format!(\"the daemon refused it: {} ({})\", code.word(), text.trim())" \
     "        } if *said == code && !text.is_empty() => {
            format!(\"the daemon refused it: {} ({})\", code.word(), text)" \
     "$AGENT" ;;
*) echo "unknown plant $p" ;;
esac
done
git status --short > "$R/plants-status.txt"
df -h / | tail -1 >> "$R/plants-status.txt"
