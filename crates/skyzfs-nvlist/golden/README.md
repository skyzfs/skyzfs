# Goldens: libnvpair's own output

Packed nvlists written by libnvpair from OpenZFS 2.4.1 (the release
`contrib/skyzfs-reguid/build.sh` pins), which the crate's tests compare
its encoding with byte for byte.

| File | Made by | What it is |
|---|---|---|
| `types.nv` | `skyzfs-reguid-trials golden types.nv` | A list with every type the codec takes, each edge of the padding and of the arrays, lists 20 deep, UTF-8 (`golden_list` in `src/tests.rs`) |
| `config-slog-placeholders.nv` | `skyzfs-reguid-trials config slog.img config-slog-placeholders.nv /dev/clone` | The import configuration for the recorded pool `slog`: its log the "missing" placeholder, empty `spares` and `l2cache` arrays under the root |

`slog.img` is a sparse image of the recorded pool `slog`'s device with
every write of its record that carries data applied
(`tests/fixtures/pools/slog/requests.tsv.gz`: the label writes), which
is all `zpool_read_label` reads:

```python
import gzip, sys
with gzip.open('tests/fixtures/pools/slog/requests.tsv.gz', 'rt') as f, open('slog.img', 'wb') as o:
    for line in f:
        if line.startswith('# dev_bytes'):
            o.truncate(int(line.split()[2]))
        if line.startswith('#'):
            continue
        i, op, off, n, data = line.rstrip('\n').split('\t')
        if op.startswith('write') and data != '-':
            o.seek(int(off)); o.write(bytes.fromhex(data))
```

The ignored test `libnvpair_reads_and_repacks_what_the_codec_writes`
does the other direction with no golden: it encodes these lists and 300
random ones and has `skyzfs-reguid-trials repack` unpack and pack each with
libnvpair, which must give the same bytes:

```
SKYZFS_REGUID=WORKDIR/skyzfs-reguid-trials cargo test -p skyzfs-nvlist -- --ignored
```
