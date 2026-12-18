//! The plants of steps e2 to e6 (the engine plan's §5.2): each set in turn, and
//! the check the plan names must fail under it, with the failure named
//! here. The same checks pass with no plant set (their own tests), so
//! each failure here is the plant's.

use super::clones::{
    check_a_clone_reads_its_bases_segments_in_the_bases_namespace,
    check_a_clones_superblock_and_base_are_its_own,
};
use super::emap_cas::{check_no_cas_on_an_encrypted_volume, check_no_emap_on_an_encrypted_volume};
use super::encrypted::{
    check_a_chain_is_one_lineage_all_plain_or_all_encrypted,
    check_an_encrypted_create_takes_the_superblock_there,
    check_an_encrypted_open_reads_nothing_before_the_mac, check_the_expectation_is_the_configs,
};
use super::manifests::{
    check_every_manifest_an_encrypted_engine_writes_is_sealed,
    check_the_old_gc_is_refused_on_an_encrypted_engine,
};
use super::meter::check_the_meter_counts_crypto_bytes;
use super::rebuild::check_rebuild_and_recover_refuse_an_encrypted_volume;
use super::refusals::check_the_plain_only_functions_check_the_refs_store;
use super::segments::{
    check_a_frame_is_fetched_once_per_read, check_encrypted_reads_equal_the_model,
    check_segment_puts_are_conditional,
    check_segments_are_sealed_and_their_meta_is_of_stored_bytes,
};
use crate::plant::{plant, Plant};

/// Run `check` with `which` planted: it must fail, and with the failure
/// named by `expect` (a part of its message), so that each plant's reason
/// stays pinned and not any failure will do.
fn caught(which: Plant, check: fn() -> Result<(), String>, expect: &str) {
    let planted = plant(which);
    let got = check();
    drop(planted);
    match got {
        Err(why) => {
            assert!(
                why.contains(expect),
                "{which:?} failed, but not as expected ({expect:?}): {why}"
            );
            eprintln!("{which:?} caught: {why}");
        }
        Ok(()) => panic!("{which:?} was not caught"),
    }
}

/// P5 `act-before-mac`, caught by E-T5: an open of a superblock with a
/// flipped bit reads `head` from the refs store before the MAC fails.
#[test]
fn p5_act_before_mac_is_caught_by_e_t5() {
    caught(
        Plant::ActBeforeMac,
        check_an_encrypted_open_reads_nothing_before_the_mac,
        "a flipped bit: Open: Err(Format(Crypt(Auth(Superblock)))); requests [\"GETV ",
    );
}

/// P8 `trust-bucket-scheme`, caught by E-T6: a sealed config takes the
/// SSUP v2 it finds and opens the volume plain.
#[test]
fn p8_trust_bucket_scheme_is_caught_by_e_t6() {
    caught(
        Plant::TrustBucketScheme,
        check_the_expectation_is_the_configs,
        "a sealed config on SSUP v2: Ok(",
    );
}

/// P9 `unconditional-sb`, caught by E-T7: `create_volume` with a key
/// PUTs `sb/0`.
#[test]
fn p9_unconditional_sb_is_caught_by_e_t7() {
    caught(
        Plant::UnconditionalSb,
        check_an_encrypted_create_takes_the_superblock_there,
        "create_volume with a key: requests [\"PUT skynbd/v1/30C5H66S35CSKPGTBADDP6TVKF/sb/0\"",
    );
}

/// P21 `mixed-chain`, caught by E-T8: an encrypted clone of a plain base
/// opens.
#[test]
fn p21_mixed_chain_is_caught_by_e_t8() {
    caught(
        Plant::MixedChain,
        check_a_chain_is_one_lineage_all_plain_or_all_encrypted,
        "a plain base under an encrypted clone: Open: opened",
    );
}

/// P-E4 `base-sb-unread`, caught by E-T8: a clone whose base is of
/// another VK opens, its base's superblock never read.
#[test]
fn pe4_base_sb_unread_is_caught_by_e_t8() {
    caught(
        Plant::BaseSbUnread,
        check_a_chain_is_one_lineage_all_plain_or_all_encrypted,
        "a base of another VK: Open: opened",
    );
}

/// P-E5 `tuning-drops-key`, caught by E-T6: the tuned config is plain,
/// and its refs store's expectation is not.
#[test]
fn pe5_tuning_drops_key_is_caught_by_e_t6() {
    caught(
        Plant::TuningDropsKey,
        check_the_expectation_is_the_configs,
        "tuning() of a sealed config: Err(RefsExpectation { engine: Plain",
    );
}

/// P-E14 `refs-store-unchecked`, caught by E-T6: a sealed engine over a
/// plain refs store opens at the head of the SREF v1 a bucket writer
/// put there.
#[test]
fn pe14_refs_store_unchecked_is_caught_by_e_t6() {
    caught(
        Plant::RefsStoreUnchecked,
        check_the_expectation_is_the_configs,
        "a sealed engine over a plain refs store: Open: opened at the SREF v1's head",
    );
}

/// P11 `plaintext-seg-meta`, caught by E-T11: a segment's `SegmentMeta`
/// is of its plaintext, not of the bytes stored.
#[test]
fn p11_plaintext_seg_meta_is_caught_by_e_t11() {
    caught(
        Plant::PlaintextSegMeta,
        check_segments_are_sealed_and_their_meta_is_of_stored_bytes,
        "its SegmentMeta (len 133120) is not of the 133168 bytes stored",
    );
}

/// P15 `seg-put-overwrite`, caught by E-T13: an encrypted engine PUTs its
/// segments with `put`.
#[test]
fn p15_seg_put_overwrite_is_caught_by_e_t13() {
    caught(
        Plant::SegPutOverwrite,
        check_segment_puts_are_conditional,
        "a sealed commit's segment requests: [\"PUT skynbd/v1/",
    );
}

/// P-E6 `seg-412-taken`, caught by E-T13: a segment's 412 is taken as
/// landed without reading the object back, and a reused id is committed.
#[test]
fn pe6_seg_412_taken_is_caught_by_e_t13() {
    caught(
        Plant::Seg412Taken,
        check_segment_puts_are_conditional,
        "another object at a segment's id: the commit: Ok(\"landed\")",
    );
}

/// P-E7 `frames-fetched-twice`, caught by E-T14: two cold ranges of one
/// segment that share a frame are fetched apart.
#[test]
fn pe7_frames_fetched_twice_is_caught_by_e_t14() {
    caught(
        Plant::FramesFetchedTwice,
        check_a_frame_is_fetched_once_per_read,
        "two ranges that share frame 0: 2 GETs of the segment, want 1",
    );
}

/// P-E8 `read-not-widened`, caught by E-T10: the plaintext range is
/// asked of the store as stored offsets, and its frames do not open.
#[test]
fn pe8_read_not_widened_is_caught_by_e_t10() {
    caught(
        Plant::ReadNotWidened,
        check_encrypted_reads_equal_the_model,
        ": Crypt(Auth(Frame))",
    );
}

/// P-E14 `refs-store-unchecked`, caught too by the check of the plain-only
/// functions (the review of #340): `recover_head` over an encrypted
/// volume's sealed refs store makes a request. Before step e5 it moved the
/// head; since e5 its read of `sb/0` (B4) refuses the encrypted volume
/// next, so the plant costs that one request.
#[test]
fn pe14_refs_store_unchecked_is_caught_by_the_plain_only_functions() {
    caught(
        Plant::RefsStoreUnchecked,
        check_the_plain_only_functions_check_the_refs_store,
        "RecoverHead with a sealed refs store: Err(Encrypted(\"recover_head adopts commits by listing\")); requests [\"GET skynbd/v1/",
    );
}

/// P-E9 `namespace-own`, caught by E-T15: a clone opens its base's
/// segments under its own id, and their frames fail their tags.
#[test]
fn pe9_namespace_own_is_caught_by_e_t15() {
    caught(
        Plant::NamespaceOwn,
        check_a_clone_reads_its_bases_segments_in_the_bases_namespace,
        "a clone of a written base: a read of 0+1048576: Crypt(Auth(Frame))",
    );
}

/// P-E10 `clone-sb-copied`, caught by E-T16: the clone's `sb/0` is its
/// source's bytes, whose MAC holds for the source's id only.
#[test]
fn pe10_clone_sb_copied_is_caught_by_e_t16() {
    caught(
        Plant::CloneSbCopied,
        check_a_clones_superblock_and_base_are_its_own,
        "the clone's sb/0 under the clone's id: Crypt(Auth(Superblock))",
    );
}

/// P12 `rebuild-allowed`, caught by E-T19: `rebuild_refs` with no key
/// goes on past an encrypted volume's superblock, adopts a head by
/// listing its plaintext commits and writes it into an SREF v1, the
/// stray writer the formats plan's §3.3 names.
#[test]
fn p12_rebuild_allowed_is_caught_by_e_t19() {
    caught(
        Plant::RebuildAllowed,
        check_rebuild_and_recover_refuse_an_encrypted_volume,
        "RebuildRefs with no refs object: Ok(RebuildReport { head_rebuilt: true",
    );
}

/// P13 `emap-taken` (the encrypted half), caught by E-T17: a sealed open
/// with `use_emap` asks for the emap planted at its head.
#[test]
fn p13_emap_taken_is_caught_by_e_t17() {
    caught(
        Plant::EmapTaken,
        check_no_emap_on_an_encrypted_volume,
        "a sealed open with use_emap true asked for an emap: [\"GET skynbd/v1/",
    );
}

/// P14 `cas-allowed`, caught by E-T18: an encrypted volume's read GETs a
/// CAS piece and gives its bytes.
#[test]
fn p14_cas_allowed_is_caught_by_e_t18() {
    caught(
        Plant::CasAllowed,
        check_no_cas_on_an_encrypted_volume,
        "a CAS leaf's read on an encrypted volume: Ok(8192 bytes); requests of obj/ [\"GET skynbd/v1/",
    );
}

/// P-E11 `manifest-plain`, caught by E-T20: `snapshot_alias` writes an
/// SSNP v1 on an encrypted engine.
#[test]
fn pe11_manifest_plain_is_caught_by_e_t20() {
    caught(
        Plant::ManifestPlain,
        check_every_manifest_an_encrypted_engine_writes_is_sealed,
        "snapshot_alias's manifest: PlainWhereSealed",
    );
}

/// P-E12 `old-gc-allowed`, caught by E-T21: `Engine::gc` runs on an
/// encrypted engine; it meets the snapshot's sealed manifest, which it
/// would have skipped and so deleted before e5.
#[test]
fn pe12_old_gc_allowed_is_caught_by_e_t21() {
    caught(
        Plant::OldGcAllowed,
        check_the_old_gc_is_refused_on_an_encrypted_engine,
        "Engine::gc on an encrypted engine: Err(Format(SealedWherePlain",
    );
}

/// P-E13 `crypto-by-kind-off`, caught by E-T22 at a plain volume: the
/// engine's crypto function, given a plain volume's expectation, counts
/// its bytes as an encrypted volume's.
#[test]
fn pe13_crypto_by_kind_off_is_caught_by_e_t22_on_a_plain_volume() {
    caught(
        Plant::CryptoByKindOff,
        check_the_meter_counts_crypto_bytes,
        "a plain volume: put_bytes_crypto 280, want 0",
    );
}

/// P-E13 `crypto-by-kind-off`, caught by E-T22 at an SSNP: the function
/// counts an `SZMN`'s 56 for a SkyNBD snapshot manifest, and the
/// encrypted volume's meter is off by 8 for each of its three.
#[test]
fn pe13_crypto_by_kind_off_is_caught_by_e_t22_at_an_ssnp() {
    caught(
        Plant::CryptoByKindOff,
        check_the_meter_counts_crypto_bytes,
        "an SSNP: 56 crypto bytes, want 48",
    );
}
