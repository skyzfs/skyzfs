#!/bin/bash
# Next look at #195 (head 83d8c34): textual plants, one at a time, each
# restored with git checkout. Usage: plants.sh <name>...
# Results go to $R/plant-<name>.log.
set -u
SP=/tmp/claude-0/-home-user-skyzfs/45f99004-c74b-52a4-9cb9-2e7f809c97dd/scratchpad
R=$SP/r195b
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
# F4: a write that runs past the read's end is not seen (the first look's plant a).
a) plant a crates/skyzfs-local/src/inplace.rs \
     '.any(|&(from, to, write)| write && from < end && at < to);' \
     '.any(|&(from, to, write)| write && from < end && at < to && to <= end);' \
     "cargo test -p skyzfs-local --lib review_probe -- --nocapture" "$LOCAL" ;;
# F1: the failed check taken out.
f1) plant f1 crates/skyzfs-local/src/inplace.rs \
     '        if self.failed {
            return Err(io::Error::other("the volume has failed"));
        }
        let at = first * skyzfs_blk::BLOCK_SIZE;' \
     '        let at = first * skyzfs_blk::BLOCK_SIZE;' \
     "cargo test -p skyzfs-local --lib review_probe -- --nocapture" "$LOCAL" ;;
# F1: the failed check before the range checks (a range past the end then says failed).
f1o) plant f1o crates/skyzfs-local/src/inplace.rs \
     '        let len = u64::try_from(buf.blocks()).unwrap_or(u64::MAX);
        if len == 0 {' \
     '        let len = u64::try_from(buf.blocks()).unwrap_or(u64::MAX);
        if self.failed {
            return Err(io::Error::other("the volume has failed (planted first)"));
        }
        if len == 0 {' \
     "$LOCAL" ;;
# F2: each write given its own limit (the deadline set afresh at every write).
p1) plant p1 bins/skyzfsd/src/control/server.rs \
     'let until = *self
            .answer_until
            .get_or_insert_with(|| Instant::now() + limit);' \
     'let until = Instant::now() + limit;' \
     "$DAEMON" ;;
# F2: one deadline, but the whole buffer in one write (no pieces).
p2) plant p2 bins/skyzfsd/src/control/server.rs \
     'let piece = &buf[..buf.len().min(WRITE_PIECE)];' \
     'let piece = buf;' \
     "$DAEMON" ;;
# F3 (a): may_pend false for an unknown code again (the first look's plant e, reversed).
e) plant e crates/skyzfs-agent/src/engine.rs \
     '            Code::Asked | Code::Ended | Code::NoAnswer | Code::Unrecognized
        ),' \
     '            Code::Asked | Code::Ended | Code::NoAnswer
        ),' \
     "$AGENT" ;;
# F3 (a): ends true for an unknown code again (the first look's plant g, reversed).
g) plant g crates/skyzfs-agent/src/plan.rs \
     '        | Code::Disk => true,
        Code::Asked
        | Code::Busy
        | Code::Ended
        | Code::NoAnswer
        | Code::NoUpload
        | Code::Unrecognized => false,' \
     '        | Code::Disk
        | Code::Unrecognized => true,
        Code::Asked
        | Code::Busy
        | Code::Ended
        | Code::NoAnswer
        | Code::NoUpload => false,' \
     "$AGENT" ;;
# F7 (new): an unknown code read as silence in a person's give-up too. A fix, not a
# mutant: every agent test must still pass, and the give-up probe change.
x) plant x crates/skyzfs-agent/src/plan.rs \
     'Reply::Refused(Code::Ended | Code::NoAnswer | Code::NoUpload, _)' \
     'Reply::Refused(Code::Ended | Code::NoAnswer | Code::NoUpload | Code::Unrecognized, _)' \
     "cargo test -p skyzfs-agent --lib review_probe -- --nocapture" "$AGENT" ;;
*) echo "unknown plant $p" ;;
esac
done
git status --short > "$R/plants-status.txt"
df -h / | tail -1 >> "$R/plants-status.txt"
