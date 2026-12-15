#!/bin/bash
# Tests of the restore rig's course (restore-record.sh): the order of its
# steps, on which its premise rests, and its wiring into cut-record.sh
# and the workflow. No kernel.
# Run: bash tests/kernel/test_restore_record.sh
# The patterns are single-quoted: they match the script's text, not expand.
# shellcheck disable=SC2016
HERE=$(cd "$(dirname "$0")" && pwd)
SCRIPT=$HERE/restore-record.sh
CUT=$HERE/cut-record.sh
WF=$HERE/../../.github/workflows/skyzfs-restore-rig.yml
fails=0
is() { # name got want
    if [ "$2" = "$3" ]; then echo "ok   $1"; else echo "FAIL $1: got '$2', want '$3'"; fails=$((fails + 1)); fi
}
order_of() { sed -n "/^$1() {\$/,/^}\$/p" "$SCRIPT" | grep -nE "$2" | cut -d: -f2- | sed -E 's/^ *//; s/^(if|elif) (! )?//; s/ .*//' | tr '\n' ' '; }
body_of() { sed -n "/^$1() {\$/,/^}\$/p" "$SCRIPT"; }

# The cut that publishes T is later than T: the store frozen and a group
# synced before the agent asks (the uploader held on a cut from before
# T), node A's facts read at T before any change, the changes and the
# newer snapshot before the thaw, and node B's row after the publish.
is "rlater: freeze, a synced group, the publish asked, facts at T, the changes, a cut past the hold, thaw, the publish's end, node B's row, the runs, export" \
    "$(order_of rec_rlater '^    (freeze|z 60 zpool sync|abg publish|wait_point|restore_facts|restore_after|nudge_until|thaw|await_agent|if snaprow|export_pool)|^        restore_main')" \
    "z freeze z abg wait_point restore_facts restore_after nudge_until thaw await_agent snaprow restore_main export_pool "
is "rlater: the agent's publish is traced (wait_point and case_name read the trace)" \
    "$(sed -n '/^rec_rlater() {$/,/^}$/p' "$SCRIPT" | grep -c -- '--trace-points "\$CDIR/trace.tsv"')" 1
is "restore_after: the newer snapshot is held with the agent's tag and synced, and its group recorded after" \
    "$(order_of restore_after '^    (z 60 zfs snapshot|z 60 zfs hold|z 60 zpool sync|printf)')" \
    "z z z printf "
is "restore_after: later.tsv holds the last group committed after the hold's sync (the premise's bound)" \
    "$(body_of restore_after | grep -c '"\$(committed | tail -n 1)" > "\$CDIR/later.tsv"')" 1
is "restore_facts records T's createtxg and node A's log devices" \
    "$(body_of restore_facts | grep -cE 'createtxg "\$POOL@\$t" > "\$CDIR/t-txg.txt"|zpool status -g "\$POOL" > "\$CDIR/t-status.txt"')" 2
is "rlater: the pool has a local log device, the product's layout" \
    "$(body_of rec_rlater | grep -c '"\$POOL" "\$DEV" log "\$SLOOP"$')" 1
is "rlater: the log device is let go after the export" \
    "$(order_of rec_rlater '^    (export_pool|losetup -d)')" "export_pool losetup "

# The runs on node A's machine (M3.5): node A imported and written, the
# restore and the browse each between two captures of node A, then
# rec_c's controls, then the writer ends before the export, and the
# escape case is last, after node A's captures.
is "restore_main: the writer, node A's devices, the points, the altroots' directory and its premise, m0, the restore, m1, the browse, m2, the controls, the writer's end, the cases" \
    "$(order_of restore_main '^    (restore_writer|restore_nodea|python3 -I .* points|rm -rf -- "\$RESTORE_ALTS"|mkdir -m 0700 "\$RESTORE_ALTS"|bar_premise|echo "\$RESTORE_ALTS"|cstate|restore_run|restore_c_controls|restore_writer_end|restore_escape|restore_dotdot|restore_nologin|restore_heads)')" \
    "restore_writer restore_nodea python3 rm mkdir bar_premise echo cstate restore_run cstate restore_run cstate restore_c_controls restore_writer_end restore_escape restore_dotdot restore_nologin restore_heads "
is "the altroots' directory is root's own, out of the runner's workspace" \
    "$(grep -c '^RESTORE_ALTS=/root/skz-alts$' "$SCRIPT")" 1
is "bar_premise: the directory root's, 0700 and no link; each directory above root's with no group or other write, or sticky; else the rig's error" \
    "$(body_of bar_premise | grep -cE '"\$\(stat -c .%u %a. "\$d"\)" != "0 700"|\[ "\$o" != 0 \] \|\| \{ \[ \$\(\(8#\$m & 8#022\)\) != 0 \] && \[ \$\(\(8#\$m & 8#1000\)\) = 0 \]; \}|rig_error')" 4
# The escape case (the lead's case on #230 at 1960f5b): each child is
# unmounted on node A before its place becomes the link, so node A never
# mounts through it; esc/b's link is absolute, to the host's directory;
# ein/c's relative, inside; the publish of T2, node B's row, the facts,
# then the restore and the browse, each with no pause points.
is "restore_escape: the members and their links, then the publish, then the restore and the browse" \
    "$(order_of restore_escape '^    (z 60 zfs (create|unmount)|rmdir|ln -s|mkdir \"\$MNT|publish_case|    restore_run)')" \
    "z z z rmdir ln z mkdir z z rmdir ln publish_case restore_run restore_run "
is "publish_case: the publish, its snapshot from the trace, node B's row, the case's facts" \
    "$(order_of publish_case '^    (acmd|CASE_T=\$\(awk|if ! snaprow|printf)')" \
    "acmd CASE_T=\$(awk snaprow printf "
is "publish_case: a publish that fails or that node B does not find is a verdict, and no run follows" \
    "$(body_of publish_case | grep -cE '^        verdict "publish_\$c" |^        CASE_T=""$')" 4
is "restore_dotdot: esc/b a directory again, dd/l a link to the host's sub, DD/m a directory, dd/c at DD/l/../m unmounted, before the publish" \
    "$(order_of restore_dotdot '^    (rm -- "\$MNT/esc/b"|mkdir "\$MNT/(esc/b|dd/m)"|ln -s|z 60 zfs (create|set)|: > "\$MNT/hf/c"|got=|publish_case|    restore_run)')" \
    "rm mkdir z ln mkdir z got=\$(zfs publish_case restore_run restore_run "
is "restore_dotdot: dd/c as made, or the rig's error" \
    "$(body_of restore_dotdot | grep -cE '^    \[ "\$got" = "\$MNT/dd/l/\.\./m no " \] \|\| rig_error "dd/c is not as made')" 1
is "restore_dotdot: the restore into skzg, the browse into skzj, neither paused" \
    "$(body_of restore_dotdot | grep -cE '^        restore_run restore-dd restore skzg "\$CASE_T"$|^        restore_run browse-dd browse skzj "\$CASE_T"$|^        : > "\$CDIR/points-(restore|browse)-dd.txt"$')" 4
is "restore_nologin: dd/c set to DD/m, nl/l a link to the host's sub, nl/c at NL/l/nologin/../../x unmounted, before the publish, then the restore into skzi" \
    "$(order_of restore_nologin '^    (z 60 zfs (create|set)|ln -s|got=|publish_case|    restore_run)')" \
    "z z ln z got=\$(zfs publish_case restore_run "
is "restore_nologin: the places as said, nl/c as made, the restore not paused" \
    "$(body_of restore_nologin | grep -cE '^    z 60 zfs set mountpoint="\$MNT/dd/m" "\$POOL/dd/c"$|^    ln -s "\$ESC_HOST/sub" "\$MNT/nl/l" |^    z 60 zfs create -u -o mountpoint="\$MNT/nl/l/nologin/\.\./\.\./x" "\$POOL/nl/c"$|^    \[ "\$got" = "\$MNT/nl/l/nologin/\.\./\.\./x no " \] \|\| rig_error|^        restore_run restore-nl restore skzi "\$CASE_T"$|^        : > "\$CDIR/points-restore-nl.txt"$')" 6
is "restore_heads: nl/c set to NL/x, hf/c a file, hl/c a dangling link, the four children as said, the publish, then the browse of the heads into skzh" \
    "$(order_of restore_heads '^    (z 60 zfs (create|set)|: > "\$MNT/hf/c"|ln -s|got=|publish_case|    restore_run)')" \
    "z z z : z z ln got=\$(zfs publish_case restore_run "
is "restore_heads: the children as made, the browse of the heads not paused" \
    "$(body_of restore_heads | grep -cE '^    \[ "\$got" = "\$MNT/dd/m yes \$MNT/hf/c no \$MNT/hl/c no \$MNT/nl/x yes " \] \\$|^        restore_run head-hd browse skzh "\$CASE_T" --head$|^        : > "\$CDIR/points-head-hd.txt"$')" 3
is "restore_escape: esc/b a link to the host's directory, ein/c a relative link to real" \
    "$(body_of restore_escape | grep -cE '^    ln -s "\$ESC_HOST" "\$MNT/esc/b"|^    ln -s real "\$MNT/ein/c"|^    z 60 zfs unmount "\$POOL/(esc/b|ein/c)"$')" 4
is "restore_escape: the restore into skze, the browse into skzf, neither paused, and the host's directory empty first" \
    "$(body_of restore_escape | grep -cE '^        restore_run restore-esc restore skze "\$CASE_T"$|^        restore_run browse-esc browse skzf "\$CASE_T"$|^        : > "\$CDIR/points-(restore|browse)-esc.txt"$|^    rm -rf -- "\$ESC_HOST"$')" 5
is "restore_run: the escape case's look at the host's directory before the cleanup" \
    "$(order_of restore_run '^    (\[ -z "\$ESC_HOST" \]|restore_clean)')" \
    "[ restore_clean "
is "restore_main: the restore into skzr, the browse into skzb, and the browse has no pause points" \
    "$(body_of restore_main | grep -cE '^    restore_run restore restore skzr "\$t"$|^    restore_run browse browse skzb "\$t"$|^    : > "\$CDIR/points-browse.txt"$')" 3
is "restore_main: cut-record.sh's cleanup cleans up a run under way" \
    "$(body_of restore_main | grep -c '^    AT_CLEANUP=restore_left$')" 1
is "restore_run: the driver traced under lim, then the look at the pool under lim, then the cleanup, then nothing left" \
    "$(order_of restore_run '^    (RESTORE_LEFT=|lim [0-9]+ python3|restore_clean)')" \
    "RESTORE_LEFT=(\"\$pool\" lim lim restore_clean RESTORE_LEFT=() "
is "restore_run: the driver runs the agent paused and traced, with a clone, work directory, altroot and pool of the run's own" \
    "$(body_of restore_run | grep -cE 'drive "\$CDIR" "\$label" "\$CDIR/points-\$label.txt" trace --|--clone "\$NAME-\$label" --pool "\$pool" --altroot "\$alt" --work "\$work"')" 2
is "restore_run: a cleanup that leaves the pool imported is the rig's error" \
    "$(body_of restore_run | grep -c '|| rig_error "the \$label.s cleanup left \$pool imported')" 1
is "restore_run: the altroot a new directory of the run's own in the private directory" \
    "$(body_of restore_run | grep -cE 'alt=\$RESTORE_ALTS/\$1 |^    mkdir "\$alt" \|\| rig_error')" 2
is "restore_run: options after T go to the agent" \
    "$(body_of restore_run | grep -cE '^    shift 4$|^    extra\+=\("\$@"\)$|^        "\$\{extra\[@\]\}" > "\$CDIR/\$label.drive" 2>&1')" 3
is "restore_run: a restore gets a preallocated log of its own" \
    "$(body_of restore_run | grep -c 'fallocate -l 256M "\$WORK/ralog-\$label.img"')" 1
is "restore_clean: what the check reads is kept, then the mounts, the export, the serve, the work directory" \
    "$(order_of restore_clean '^    (for f in|while read|if lim 30 zpool list|pid=|rm -rf)')" \
    "for while lim pid=\$(cat rm "
is "restore_clean: the export and the umounts under lim" \
    "$(body_of restore_clean | grep -cE 'lim 60 umount "\$mp"|lim 120 zpool export "\$pool" \|\| lim 120 zpool export -f "\$pool"')" 2
for c in online events mounts target writer; do
    is "restore_c_controls: ctl_c_$c's fault between its two captures" \
        "$(body_of restore_c_controls | grep -nE "cstate ctl_c_$c-(b|a)" | cut -d: -f2 | sed 's/^ *//' | tr '\n' ' ')" \
        "cstate ctl_c_$c-b cstate ctl_c_$c-a "
done
# ctl_c_events' online is its fault's second half, before its after-capture.
is "restore_c_controls: each fault undone after its after-capture" \
    "$(order_of restore_c_controls '^    (cstate ctl_c_[a-z]+-a|z 60 zpool online|z 60 zfs mount|z 30 umount|kill -CONT)')" \
    "cstate z z cstate cstate z cstate z cstate kill "
is "cstate: status and events under lim with their status kept, the writer's count either side of iostat" \
    "$(order_of cstate '^    (lim|cat|echo)')" \
    "lim echo cat cat lim cat lim echo "
is "cut-record.sh's cleanup runs the course's own before node A's export" \
    "$(sed -n '/^cleanup() {$/,/^}$/p' "$CUT" | grep -nE 'AT_CLEANUP|lim 120 zpool export -f "\$POOL"' | cut -d: -f2 | sed 's/^ *//; s/ .*//' | tr '\n' ' ')" \
    "[ [ "
is "the workflow gives the course the launcher, the tool and the clone's skyzfsd" \
    "$(grep -cE '^ +CUT_LAUNCHER="\$LAUNCHER" CUT_REGUID="\$REGUID" CUT_CLONE_SKYZFSD="\$CLONE_SKYZFSD" \\$' "$WF")" 1

is "rlater: a failed publish and a missing snap/T go to verdicts.tsv for the check, not out of the course" \
    "$(body_of rec_rlater | grep -cE 'verdict publish_(exit|ref) ')$(body_of rec_rlater | grep -c 'rig_error "the agent.s publish')" 20
is "rlater: the thaw waits for a cut at or past the hold's synced group (later.tsv's third field)" \
    "$(body_of rec_rlater | grep -cE 'synced=\$\(cut -f 3 "\$CDIR/later.tsv"\)$|nudge_until restore-cut.txt cut_group "\$synced" 60')" 2
is "rlater: no cut past the hold's group in 60 s is the rig's error, not a thaw on a cut too early" \
    "$(body_of rec_rlater | grep -cE '^        \|\| rig_error "no cut at or past group \$synced, ')" 1
is "restore_after: a quota set after T, which the restore cannot inherit away" \
    "$(body_of restore_after | grep -c '^    z 60 zfs set quota=1G "\$POOL/a/b"$')" 1
is "send_recv: zfs send -p of SRC@s, SRC destroyed, the stream received as DST with the options given, DST@s destroyed" \
    "$(body_of send_recv | grep -oE '^    z 60 (zfs (snapshot|destroy -r|destroy)|sh -c .(zfs send -p|d=\$1 f=\$2; shift 2; zfs receive))' | sed -E 's/^    z 60 (sh -c .)?//' | tr '\n' ,)" \
    "zfs snapshot,zfs send -p,zfs destroy -r,d=\$1 f=\$2; shift 2; zfs receive,zfs destroy,"
is "send_recv: the receive takes the caller's options before DST" \
    "$(body_of send_recv | grep -c "^    z 60 sh -c 'd=\$1 f=\$2; shift 2; zfs receive \"\$@\" \"\$d\" < \"\$f\"' sh \"\$dst\" \"\$CDIR/rcv.stream\" \"\$@\"$")" 1
is "restore_before: a member made by zfs receive, its mount point, quota and count limits received, or the rig's error" \
    "$(body_of restore_before | grep -cE '^    (\[ "\$\(cut -f2 "\$CDIR/rcv-sources.tsv" .* = .received received received received . \] \\|z 60 zfs create -o mountpoint=/skz-rcv -o quota=512M -o filesystem_limit=8 -o snapshot_limit=64 "\$POOL/rsrc"|send_recv "\$POOL/rsrc" "\$POOL/rcv")$')" 3
is "restore_before: rcvx received with -x mountpoint, its place its parent's, or the rig's error" \
    "$(body_of restore_before | grep -cE '^    send_recv "\$POOL/xsrc" "\$POOL/rcvx" -x mountpoint$|^        = "\$MNT/rcvx inherited from \$POOL" \] \|\| rig_error ')" 2
is "restore_before: rcvoff with canmount=off and its mount point received, or the rig's error" \
    "$(body_of restore_before | grep -cE '^    (z 60 zfs set canmount=off "\$POOL/osrc"|send_recv "\$POOL/osrc" "\$POOL/rcvoff")$|^        = .mountpoint=/skz-rcvoff:received canmount=off:received . \] \\$')" 3
is "restore_before: rcvn with snapshot_limit=none received, or the rig's error" \
    "$(body_of restore_before | grep -cE '^    (z 60 zfs create -o snapshot_limit=none "\$POOL/nsrc"|send_recv "\$POOL/nsrc" "\$POOL/rcvn")$|= .snapshot_limit=none:received. \] \\$')" 3
is "restore_after: rcvn's received snapshot_limit overridden locally after T (#230)" \
    "$(body_of restore_after | grep -c '^    z 60 zfs set snapshot_limit=7 "\$POOL/rcvn"$')" 1
is "restore_facts: what is in force as received at T recorded, -p" \
    "$(body_of restore_facts | grep -c 'zfs get -r -H -p -s received -t filesystem,volume -o name,property,value all "\$POOL" > "\$CDIR/t-received.tsv"')" 1
is "restore_facts: canmount at T recorded; files read only of a filesystem with canmount on" \
    "$(body_of restore_facts | grep -cE 'o name,value canmount "\$POOL" > "\$CDIR/t-canmount.tsv"|\[\[ \$mp == /\* && \$cm == on \]\] \|\| continue$|o name,mountpoint,canmount "\$POOL"\)$')" 3
is "restore_after: rcv's received mount point overridden locally after T (review of #230, R1)" \
    "$(body_of restore_after | grep -c '^    z 60 zfs set mountpoint=/skz-rcv2 "\$POOL/rcv"$')" 1
is "restore_before: a quota on a and a reservation on m at T, which the rollback step sets back" \
    "$(body_of restore_before | grep -cE '^    z 60 zfs (create -o compression=lz4 -o quota=256M "\$POOL/a"|set reservation=16M "\$POOL/m")$')" 2
is "restore_after: a's quota and m's reservation changed after T" \
    "$(body_of restore_after | grep -cE '^    z 60 zfs set (quota=384M "\$POOL/a"|reservation=8M "\$POOL/m")$')" 2
is "restore_after: the hold is the agent's tag" \
    "$(sed -n '/^restore_after() {$/,/^}$/p' "$SCRIPT" | grep -c 'zfs hold -r "\$HOLD_TAG"')" 1
is "restore_facts reads each file through .zfs/snapshot/T" \
    "$(sed -n '/^restore_facts() {$/,/^}$/p' "$SCRIPT" | grep -c '"\$mp/.zfs/snapshot/\$t"')" 1

# Wiring.
is "cut-record.sh knows rlater by name only, with the uploads" \
    "$(grep -c '^RESTORE_NAMED="rlater"$' "$CUT")" 1
is "cut-record.sh serves rlater as the agent courses" \
    "$(grep -cE '^ +aplain\|.*\|rlater\) SERVE_ARGS=\("\$\{AGENT_SERVE\[@\]\}"\) ;;$' "$CUT")" 1
is "cut-record.sh sources the course" \
    "$(grep -c '^\. "\$HERE/restore-record.sh"$' "$CUT")" 1
is "the workflow records rlater with restore_check.py as its check" \
    "$(grep -c 'CUT_CHECK="python3 -I \$PWD/tests/kernel/restore_check.py"' "$WF")" 1
is "the workflow names the course" \
    "$(grep -cE 'cut-record.sh "\$PWD/restore-out" /mnt/skz-cut rlater$' "$WF")" 1

if [ "$fails" = 0 ]; then echo "all passed"; else echo "$fails failed"; exit 1; fi
