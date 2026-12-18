# The file `remote`, as `skyzfsd` writes it

Fixtures of the file `remote` in a volume's directory
(`bins/skyzfsd/src/remote.rs`, M2.4c; version 2, M4.5f):

- `v1`: version 1, five lines, as a daemon before M4.5f step f5 wrote
  every place. Still read, as a plain volume.
- `v2-plain`: version 2 with `encryption none`, as a plain `create` and
  `clone` write it since step f5.
- `v2-encrypted`: version 2 with an encrypted volume's expectation.

`skyzfsd`'s test `the_readers_of_the_file_take_what_this_daemon_writes`
holds each to what the daemon writes, and requires every other reader of
the file (the agent's `volume_id`, the clone rig's `clone_check.py`) to
be tested on all three.
