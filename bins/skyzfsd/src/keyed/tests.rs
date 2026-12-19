//! Step f7's tests of `demote`'s and `rebase`'s look with the key (D-T18:
//! "`demote` and `rebase` on a replayed head refused by the mark"):
//! `crate::rebase::look_checked`, which both read object storage through
//! (`rebase`'s [`crate::rebase::InStorage`], `demote`'s
//! `look_keyed_within`), on an encrypted volume in a `MemoryStore`.

use std::sync::Arc;
use std::time::Duration;

use skynbd_store::{MemoryStore, ObjectStore as _};
use skyzfs_upload::mark::{read_mark, Mark, MarkFile, MarkFiles as _};

use super::testing::SealedVolume;
use super::Sealed;
use crate::cli::Exit;
use crate::encrypted::DirFiles;
use crate::rebase::look_checked;

/// The volume's mark in `dir`, of the refs version the bucket holds now.
fn marked(volume: &SealedVolume, dir: &std::path::Path) -> Sealed {
    let identity =
        crate::encrypted::identity_of(volume.remote.id, &volume.key).expect("an identity");
    let view = volume
        .block_on(volume.refs().version_view(volume.remote.id))
        .expect("read")
        .expect("a version");
    let file = MarkFile::of(identity, &view).expect("a mark");
    DirFiles(dir.to_path_buf())
        .write(&file.encode())
        .expect("written");
    let mark = Mark::new(
        identity,
        Some(file),
        Box::new(DirFiles(dir.to_path_buf())),
        Duration::from_secs(1),
    )
    .expect("the mark");
    Sealed {
        key: Arc::clone(&volume.key),
        mark,
    }
}

/// D-T18: the look of `demote` and `rebase` with the key reads head
/// where the bucket's refs are as new as the mark; where an older refs
/// object is put back (a replay), it is refused (exit 20), the refusal
/// recorded in `refs.mark`, and refused again once the newer one is
/// back (the refusal is sticky until `accept-refs`). With no key it is
/// refused before any request ("no request made").
#[test]
fn demote_and_rebase_refuse_a_replayed_head() {
    let volume = SealedVolume::new(Arc::new(MemoryStore::new()), "pg-data", 64 << 20, 7);
    let vol = volume.remote.id;
    volume.write(1, 0x11);
    let refs_key = skynbd_refs::refs_key(vol);
    let older = volume
        .block_on(volume.store.get(&refs_key, None))
        .expect("the refs object");
    let head = volume.write(2, 0x22);
    let newer = volume
        .block_on(volume.store.get(&refs_key, None))
        .expect("the refs object");
    let keep = tempfile::tempdir().expect("a directory");
    let sealed = marked(&volume, keep.path());
    let look = |sealed: Option<&Sealed>| {
        volume.block_on(look_checked(
            Arc::clone(&volume.store),
            volume.refs(),
            &volume.remote,
            sealed,
        ))
    };
    let looked = look(Some(&sealed)).expect("the look");
    assert_eq!(looked.head, head);
    // No key: plain refs for an encrypted volume would be another store;
    // the look given none is refused before a request.
    let plain = volume.block_on(look_checked(
        Arc::clone(&volume.store),
        Arc::new(skynbd_refs::ObjectRefStore::new(Arc::clone(&volume.store))),
        &volume.remote,
        None,
    ));
    assert!(
        matches!(&plain, Err(r) if r.exit == Exit::Error && r.why.contains("no request made")),
        "{plain:?}"
    );
    // A replay of the older refs object.
    volume
        .block_on(volume.store.put(&refs_key, older))
        .expect("put back");
    let replayed = look(Some(&sealed));
    assert!(
        matches!(&replayed, Err(r) if r.exit.status() == 20 && r.why.contains("refs refused")),
        "{replayed:?}"
    );
    let file = read_mark(&DirFiles(keep.path().to_path_buf()))
        .expect("read")
        .expect("a mark");
    assert!(file.refused.is_some(), "the refusal is recorded: {file:?}");
    // The newer one back: still refused.
    volume
        .block_on(volume.store.put(&refs_key, newer))
        .expect("put back");
    let again = look(Some(&sealed));
    assert!(
        matches!(&again, Err(r) if r.exit.status() == 20),
        "{again:?}"
    );
}
