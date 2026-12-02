# PR #197 review notes (head b47095b, base zfs-topology 9666ce1)

Not committed. Working notes of the review session.

## Scope
6 files: two workflows, tests/bench/minio.sh, store_delay_check.py + test,
tests/obs/held-pool-obs.sh. No product code, no tests/kernel file changed.
bash -n and shellcheck 0.9.0 (-x) clean on both scripts. Unit tests: 10 OK.

## Judge plants (one change each on a copy; worktree untouched)
Caught: P1 pin bound ms/2; P2 wait=total-pretransfer (by the obs assertion);
P3 wait=start-connect (obs assertion); P4/P5 STORE tuple shrunk (KeyError in
fixture only); P5b pin skips small-reuse; P6 host pin always PASS; P8 removed
pin always PASS; P10 store_fast always holds; P11 control always CAUGHT;
P12 control on 'after'; P13 premise exit 2->1; P15 no size premise;
P16 no count premise; P18 median instead of every GET; P19 premise on 'after';
P20 ignores code.
Survived: P4b pin skips large GETs; P21 pin skips new-connection GETs;
P7 host bound ms/2 -> ms; P9 store_fast bound ms/2 -> ms; P14 reuse != 1 -> > 1;
P17 SAME removed from the exit-1 condition (control cannot reach exit 1).

## Judge on the PR run's own data (26.04 artifact, run 46980263965)
as-is exit 0; delayed=before (no delay) exit 1; host +10 ms exit 1;
MinIO +10 ms more (doubled) exit 0; +90 ms (tenfold) exit 0.
ctl_no_delay reads CAUGHT in every one of them.
time_connect under the delay is ~0.1 ms (docker-proxy accepts at once):
new connection waits 2 x MS after pretransfer.

## held-pool-obs offsets (checked against OpenZFS on-disk format)
- zdb prints DVA_GET_OFFSET (bytes; the 512-B field already shifted) and
  DVA_GET_ASIZE; one DVA at -ddddd. Physical = offset + 4 MiB on a ublk
  device given whole (libefi does not take /dev/ublkbN as a whole disk, so
  no partition; the other rigs use the same + 0x400000).
- +4096 is the second 4 KiB of the first L0 (asize 0x20000 here), inside the
  block; not a sector/ashift correction. Harmless, undocumented.
- Ring: label 0 at 0, ring at 128 KiB, slot 1 << MIN(MAX(ashift,10),13) = 4 KiB
  at ashift 12, 32 slots; slot = txg % 32 (no multihost, no raidz expansion).
- +12 is AHEAD: the slot of group X+12 where X is the export's last
  uberblock txg (import starts at X+1). Consistent. If X+12 is an empty
  group (no uberblock written) the first write to that slot is X+44.
- held in status = pump in-flight + delayed waiting (serve.rs:706): every
  request in flight, not the hook. With the writer running, held_at/release_at
  can latch on ordinary I/O; write course can break before the hold.
