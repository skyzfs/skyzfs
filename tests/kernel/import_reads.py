#!/usr/bin/env python3
"""What each import read, from skyzfsd's request log alone (design §5.2,
"An import that goes back is known by what it reads"), told without the
daemon's own judgement of it.

An import reads every block of the uberblock rings in the four labels (a
pass), then the root block of the state it opens. For each pass that a
read outside the labels follows, before any write there, passes() says
what that read was:

- `newest`: exactly a copy of the root block of the newest state, the
  last one written;
- `older`: of a state in the rings that is not the newest, with its group;
- `other`: of neither.

A pass that a write or a write-zeroes outside the labels follows is no
import (`zdb -l` on a live pool), and a discard says nothing. The rings
are followed from the log's `label` lines, which hold the bytes of every
write to a label, so the log must begin with the device: a course's own.
A write is taken at its receipt, and not once it is applied: an import
reads what was written before it began, so nothing turns on it.

Usage: import_reads.py REQUESTS.TSV DEV_BYTES prints one line a pass:
NS, KIND, GROUP, OFFSET, BYTES.
"""
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import cut_daemon_check  # noqa: E402
import cut_ref  # noqa: E402

BLOCK, SECTOR = 4096, 512
# Where a vdev's allocations begin: after two labels and the boot block
# (VDEV_LABEL_START_SIZE). A block pointer's offset counts from here.
START = 4 << 20


def root_copies(rootbp):
    """A root block pointer's words -> {(offset on the device, bytes)} of
    its copies, none in a gang block (blkptr_t: three DVAs of two words,
    the allocated size and the offset, then the properties, whose bits 16
    to 31 are the physical size less one, in sectors)."""
    size = (((rootbp[6] >> 16) & 0xffff) + 1) * SECTOR
    size = -(-size // BLOCK) * BLOCK
    out = set()
    for k in range(3):
        lo, hi = rootbp[2 * k], rootbp[2 * k + 1]
        if lo & 0xffffff and not hi >> 63:
            out.add((START + hi * SECTOR, size))
    return out


def passes(lines, dev_bytes):
    """The request log's lines, every instance's in order -> [(ns, kind,
    group, offset, bytes)], one for each pass that a read judges."""
    labels = cut_ref.label_offsets(dev_bytes)
    rings = [(lo + cut_ref.RING_START, lo + cut_ref.LABEL) for lo in labels]
    every = {b for lo, hi in rings for b in range(lo // BLOCK, hi // BLOCK)}
    view, newest, recv = {}, None, {}      # view: a slot's offset -> (group, root)
    seen, whole, out = set(), False, []
    for ln in lines:
        if ln['event'] == 'label' and ln['tag'] in recv:
            off = recv[ln['tag']]
            data = bytes.fromhex(ln['result'])
            for at in [a for a in view if off <= a < off + len(data)]:
                del view[at]
            for _, at, ub in cut_ref.uberblocks_in(off, data, labels):
                if ub['txg']:
                    view[at] = newest = (ub['txg'], ub['rootbp'])
            continue
        if ln['event'] != 'recv' or ln['op'] not in ('read', 'write', 'write_zeroes'):
            continue
        off, n = int(ln['sector']) * SECTOR, int(ln['sectors']) * SECTOR
        if ln['op'] == 'write':
            recv[ln['tag']] = off
        # Between the two pairs of labels, or past the last.
        outside = max(off, labels[1] + cut_ref.LABEL) < min(off + n, labels[2]) or off + n > labels[3] + cut_ref.LABEL
        if ln['op'] != 'read':
            whole = whole and not outside
            continue
        if whole and outside:
            whole = False
            read = (off, n)
            older = [s for s in view.values() if s != newest and read in root_copies(s[1])]
            if newest is not None and read in root_copies(newest[1]):
                out.append((ln['ns'], 'newest', newest[0], *read))
            elif older:
                out.append((ln['ns'], 'older', max(s[0] for s in older), *read))
            else:
                out.append((ln['ns'], 'other', None, *read))
        seen |= every & set(range(off // BLOCK, (off + n - 1) // BLOCK + 1))
        if seen == every:
            whole, seen = True, set()
    return out


def main():
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    with open(sys.argv[1], errors='replace') as f:
        instances = cut_daemon_check.parse_log(f.read(), [])
    for p in passes([ln for inst in instances for ln in inst['lines']], int(sys.argv[2])):
        print('\t'.join(str(x) for x in p))


if __name__ == '__main__':
    main()
