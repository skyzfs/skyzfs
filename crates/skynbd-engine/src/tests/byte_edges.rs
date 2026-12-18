//! The widened read at every byte about a frame's edge and a segment's
//! end (the review of #342; E-T10 reads at the sector, k·F ± 512). The
//! engine's own I/O is in sectors (`check_io` refuses any other offset or
//! length, and every piece of a segment a commit records starts and ends
//! on one), so ±1 byte cannot be asked of `Engine::read`. The pieces are
//! given instead to `Engine::read_cold`, the read's second pass, on byte
//! ranges: the widening, the merge of pieces that share a frame, the GET,
//! the frames opened and each piece copied out. An encrypted engine's
//! answer must be a plain engine's on the same segments, byte for byte,
//! and both the plaintext's; a piece past a segment's end fails on both.

use bytes::Bytes;
use proptest::prelude::*;
use proptest::test_runner::{Config, TestCaseError, TestRunner};
use skynbd_refs::{MemoryRefStore, ObjectRefStore};
use skynbd_store::MemoryStore;
use skynbd_types::SegmentId;

use super::segments::create_sealed;
use super::*;
use crate::{maintenance, new_segment_id, ColdRange, Engine, EngineError};

type Result<T> = std::result::Result<T, String>;

const KIB: u64 = 1024;
/// F, the test key's frame size.
const F: u64 = 64 * KIB;

/// The segments' plaintext lengths: shorter than a frame, a byte either
/// side of one and two frames, a short last frame, and whole frames.
const LENGTHS: [u64; 8] = [1, F - 1, F, F + 1, 2 * F - 1, 2 * F + 1, 150 * KIB, 4 * F];

/// The same segments, by the same ids, in an encrypted engine's store
/// and a plain one's, each PUT by its engine's `put_segment`; and their
/// plaintexts.
struct Pair {
    sealed: Engine<MemoryStore, ObjectRefStore<MemoryStore>>,
    plain: Engine<MemoryStore, MemoryRefStore>,
    segments: Vec<(SegmentId, Vec<u8>)>,
}

/// `n` bytes that count, with a period that is no divisor of F, so that
/// no two frames' plaintexts are equal.
fn plaintext(seed: u8, n: u64) -> Vec<u8> {
    (0..n)
        .map(|i| (i % 251) as u8 ^ seed.wrapping_mul(37))
        .collect()
}

async fn pair() -> Result<Pair> {
    let k = key();
    let sealed = create_sealed(&MemoryStore::new(), vol(0x60), &k, sealed_cfg(&k)).await?;
    let cfg = EngineConfig {
        shard_bytes: SHARD,
        ..EngineConfig::default()
    };
    let plain = named(
        "a plain create",
        Engine::create_volume(
            MemoryStore::new(),
            MemoryRefStore::new(),
            vol(0x50),
            SIZE,
            cfg,
        )
        .await,
    )?;
    let mut segments = Vec::new();
    for (i, n) in LENGTHS.into_iter().enumerate() {
        let id = named("a segment id", new_segment_id())?;
        let bytes = plaintext(i as u8, n);
        let b = Bytes::from(bytes.clone());
        named("a sealed segment", sealed.put_segment(id, &b).await)?;
        named("a plain segment", plain.put_segment(id, &b).await)?;
        segments.push((id, bytes));
    }
    Ok(Pair {
        sealed,
        plain,
        segments,
    })
}

/// A piece of a read: segment `seg` (an index into [`LENGTHS`]), the
/// bytes `[start, end)` of its plaintext.
type Piece = (usize, u64, u64);

/// `pieces` read by `e`'s second pass, laid one after the other in the
/// output.
async fn read_pieces<S: skynbd_store::ObjectStore, R: skynbd_refs::RefStore>(
    e: &Engine<S, R>,
    segments: &[(SegmentId, Vec<u8>)],
    pieces: &[Piece],
) -> std::result::Result<Vec<u8>, EngineError> {
    let mut cold = Vec::new();
    let mut dst = 0usize;
    for &(seg, start, end) in pieces {
        cold.push(ColdRange {
            obj: maintenance::DataKey::Seg(segments[seg].0),
            offset: start,
            len: end - start,
            dst,
        });
        dst += (end - start) as usize;
    }
    let mut out = vec![0u8; dst];
    e.read_cold(cold, &mut out).await?;
    Ok(out)
}

/// The pieces read by both engines: equal to each other and to the
/// plaintexts where every piece is inside its segment, and an error from
/// both (never bytes) where one passes its segment's end.
async fn check(pair: &Pair, pieces: &[Piece]) -> Result<()> {
    let sealed = read_pieces(&pair.sealed, &pair.segments, pieces).await;
    let plain = read_pieces(&pair.plain, &pair.segments, pieces).await;
    let inside = pieces
        .iter()
        .all(|&(seg, _, end)| end <= pair.segments[seg].1.len() as u64);
    if !inside {
        return match (&sealed, &plain) {
            (
                Err(EngineError::Crypt(_) | EngineError::Corrupt(_)),
                Err(EngineError::Corrupt(_)),
            ) => Ok(()),
            _ => Err(format!(
                "{pieces:?}, past a segment's end: sealed {:?}, plain {:?}",
                sealed.map(|b| b.len()),
                plain.map(|b| b.len())
            )),
        };
    }
    let model: Vec<u8> = pieces
        .iter()
        .flat_map(|&(seg, start, end)| {
            pair.segments[seg].1[start as usize..end as usize]
                .iter()
                .copied()
        })
        .collect();
    let plain = plain.map_err(|e| format!("{pieces:?}: plain: {e:?}"))?;
    if plain != model {
        return Err(format!("{pieces:?}: the plain read is not the plaintext"));
    }
    let sealed = sealed.map_err(|e| format!("{pieces:?}: sealed: {e:?}"))?;
    match sealed.iter().zip(&model).position(|(a, b)| a != b) {
        _ if sealed.len() != model.len() => Err(format!(
            "{pieces:?}: the sealed read is {} bytes, the plain {}",
            sealed.len(),
            model.len()
        )),
        Some(at) => Err(format!(
            "{pieces:?}: the sealed read differs from the plain at byte {at}"
        )),
        None => Ok(()),
    }
}

/// The bytes within one of a frame's edge or of the segment's end, for
/// a segment of `n` bytes: k·F − 1, k·F, k·F + 1 for every edge up to
/// the last frame's end, and n − 1, n, n + 1.
fn edges(n: u64) -> Vec<u64> {
    let mut out: Vec<u64> = (0..=n.div_ceil(F))
        .map(|k| k * F)
        .chain([n])
        .flat_map(|b| [b.saturating_sub(1), b, b + 1])
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// Every one-piece read from an edge to an edge (within a byte of a
/// frame's edge or of the segment's end, both ends) of every segment.
#[test]
fn a_sealed_read_from_every_byte_edge_to_every_byte_edge_is_the_plain_one() {
    let got: Result<usize> = run(async {
        let pair = pair().await?;
        let mut reads = 0;
        for (seg, n) in LENGTHS.into_iter().enumerate() {
            let points = edges(n);
            for &start in points.iter().filter(|&&s| s < n) {
                for &end in points.iter().filter(|&&e| e > start) {
                    check(&pair, &[(seg, start, end)]).await?;
                    reads += 1;
                }
            }
        }
        Ok(reads)
    });
    match got {
        Ok(reads) => assert!(reads >= 300, "only {reads} reads were made"),
        Err(why) => panic!("{why}"),
    }
}

/// One piece of a property case in segment `seg`: a start at an edge or
/// at any byte, and an end at an edge or up to two frames and a byte on.
fn piece_of(seg: usize) -> impl Strategy<Value = Piece> {
    (any::<bool>(), any::<bool>(), any::<u64>()).prop_flat_map(
        move |(start_at_edge, end_at_edge, pick)| {
            let n = LENGTHS[seg];
            let points = edges(n);
            let starts: Vec<u64> = points.iter().copied().filter(|&s| s < n).collect();
            let start = if start_at_edge {
                starts[(pick as usize) % starts.len()]
            } else {
                pick % n
            };
            let ends: Vec<u64> = points.iter().copied().filter(|&e| e > start).collect();
            let end_strategy = if end_at_edge && !ends.is_empty() {
                proptest::sample::select(ends).boxed()
            } else {
                (start + 1..=start + 2 * F + 1).boxed()
            };
            end_strategy.prop_map(move |end| (seg, start, end))
        },
    )
}

/// A property case: one to four pieces of any segments, or two to four
/// of one segment (which share its frames, and so a GET, more often).
fn pieces() -> impl Strategy<Value = Vec<Piece>> {
    prop_oneof![
        proptest::collection::vec((0..LENGTHS.len()).prop_flat_map(piece_of), 1..=4),
        (0..LENGTHS.len()).prop_flat_map(|seg| proptest::collection::vec(piece_of(seg), 2..=4)),
    ]
}

/// The property: one to four pieces of the segments, many of them
/// sharing a frame of one segment (and so one GET), at or near the
/// frames' edges and the segments' ends to the byte, read by the
/// encrypted engine as by the plain one and as the plaintexts say.
#[test]
fn sealed_reads_of_byte_ranges_equal_the_plain_ones() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a current-thread runtime");
    let pair = rt.block_on(pair()).expect("the segments");
    let mut runner = TestRunner::new(Config::with_cases(512));
    let got = runner.run(&pieces(), |pieces| {
        rt.block_on(check(&pair, &pieces))
            .map_err(TestCaseError::fail)
    });
    if let Err(why) = got {
        panic!("{why}");
    }
}
