#!/bin/bash
# Textual plants, one at a time, each restored with git checkout.
# Usage: plants.sh <name>...   Results go to $R/plant-<name>.log.
set -u
SP=/tmp/claude-0/-home-user-skyzfs/45f99004-c74b-52a4-9cb9-2e7f809c97dd/scratchpad
R=$SP/r195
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
  git diff --stat >> "$log"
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
DAEMON='cargo test -p skyzfsd --features test-hooks'
AGENT='cargo test -p skyzfs-agent'

for p in "$@"; do
case $p in
a) plant a crates/skyzfs-local/src/inplace.rs \
     '.any(|&(from, to, write)| write && from < end && at < to);' \
     '.any(|&(from, to, write)| write && from < end && at < to && to <= end);' \
     "$LOCAL" "$UPLOAD" "$DAEMON" ;;
d) plant d crates/skyzfs-local/src/inplace.rs \
     'if beside_a_write && !self.mutants.has(Mutants::VOLUME_READ_BESIDE_WRITE) {' \
     'if false && beside_a_write && !self.mutants.has(Mutants::VOLUME_READ_BESIDE_WRITE) {' \
     "$LOCAL" "$UPLOAD" ;;
f) plant f crates/skyzfs-local/src/inplace.rs \
     'let at = first * skyzfs_blk::BLOCK_SIZE;
        let end = at + len * skyzfs_blk::BLOCK_SIZE;' \
     'if self.failed {
            return Err(io::Error::other("the volume has failed"));
        }
        let at = first * skyzfs_blk::BLOCK_SIZE;
        let end = at + len * skyzfs_blk::BLOCK_SIZE;' \
     "cargo test -p skyzfs-local --lib review_probe -- --nocapture" "$LOCAL" ;;
b) plant b crates/skyzfs-upload/src/queued.rs \
     'Ok(false) => later.push(Reading { first, buf, reply }),' \
     'Ok(false) => {
                    done = true;
                    let _ = reply.send(Ok(buf));
                }' \
     "$UPLOAD" ;;
c) plant c crates/skyzfs-upload/src/queued.rs \
     'if !later.is_empty() {
            let mut slot = self.slot();' \
     'if false && !later.is_empty() {
            let mut slot = self.slot();' \
     "$UPLOAD" ;;
e) plant e crates/skyzfs-agent/src/engine.rs \
     'Reply::Refused(code, _) => matches!(code, Code::Asked | Code::Ended | Code::NoAnswer),' \
     'Reply::Refused(code, _) => matches!(code, Code::Asked | Code::Ended | Code::NoAnswer | Code::Unrecognized),' \
     "$AGENT" ;;
g) plant g crates/skyzfs-agent/src/plan.rs \
     '        | Code::Disk
        | Code::Unrecognized => true,
        Code::Asked | Code::Busy | Code::Ended | Code::NoAnswer | Code::NoUpload => false,' \
     '        | Code::Disk => true,
        Code::Asked | Code::Busy | Code::Ended | Code::NoAnswer | Code::NoUpload | Code::Unrecognized => false,' \
     "$AGENT" ;;
*) echo "unknown plant $p" ;;
esac
done
git status --short > "$R/plants-status.txt"
df -h / | tail -1 >> "$R/plants-status.txt"
