//! The present map's model test (M3.1a): the map as the store drives
//! it, on a file that a power cut can leave as a volatile cache allows,
//! with a death of the daemon and power cuts after every step of random
//! programs.
//!
//! A program writes blocks (each write's data returns, then its marks
//! are set and their pages written, and only then is it acknowledged),
//! and flushes: the image's sync begins and takes the tentative bits,
//! writes go on, the sync ends and makes those bits firm, the pages are
//! written, the map's sync begins, writes go on and write pages, and
//! the map's sync ends, which completes the flush.
//!
//! After a death of the daemon, every write in the file has reached
//! the device, and a start in the same boot must find present exactly
//! the blocks acknowledged (R9). After a power cut, a write no sync
//! covered is there, gone or torn, and a start in another boot must
//! find present every block a completed flush covered (R10) and no
//! block that no completed sync of the image covered (whose content
//! the device may have lost: a present block is read from the image).

use std::collections::BTreeSet;

use super::*;

const ID: [u8; 16] = *b"the model's map.";
const OLD: [u8; 16] = *b"a boot before...";
const BOOT: [u8; 16] = *b"the boot it runs";
const LATER: [u8; 16] = *b"a boot after it.";
const SECTOR: usize = 512;

/// A volume of the model and the chunks its programs write.
#[derive(Debug, Clone, Copy)]
struct Volume {
    chunks: u64,
    hot: &'static [u64],
}

impl Volume {
    fn shape(&self) -> Shape {
        Shape::for_volume(ID, (self.chunks - 1) * CHUNK_BLOCKS + 40)
    }
}

/// One page of slots.
const SMALL: Volume = Volume {
    chunks: 3,
    hot: &[0, 1, 2],
};

/// Seven pages of slots, written on four.
const LARGE: Volume = Volume {
    chunks: 320,
    hot: &[0, 1, 49, 50, 170, 319],
};

/// splitmix64.
#[derive(Debug, Clone)]
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// The map's file. A write a completed sync covered is on the disk; a
/// later one, at a power cut, is there, gone, or torn.
#[derive(Debug, Clone)]
struct MapFile {
    durable: Vec<u8>,
    issued: Vec<(u64, Vec<u8>)>,
}

impl MapFile {
    fn write(&mut self, writes: Vec<(u64, Buf)>) {
        for (at, image) in writes {
            self.issued.push((at, image.to_vec()));
        }
    }

    fn sync_end(&mut self, covered: usize) {
        for (at, image) in self.issued.drain(..covered) {
            put(&mut self.durable, at, &image);
        }
    }

    fn after_death(&self) -> Vec<u8> {
        let mut bytes = self.durable.clone();
        for (at, image) in &self.issued {
            put(&mut bytes, *at, image);
        }
        bytes
    }

    fn after_power_cut(&self, rng: &mut Rng) -> Vec<u8> {
        let mut bytes = self.durable.clone();
        for (at, image) in &self.issued {
            match rng.below(3) {
                0 => put(&mut bytes, *at, image),
                1 => {}
                _ => {
                    let mut torn = image.clone();
                    let sector = rng.below((PAGE / SECTOR) as u64) as usize * SECTOR;
                    torn[sector..sector + SECTOR].fill(0);
                    put(&mut bytes, *at, &torn);
                }
            }
        }
        bytes
    }
}

fn put(bytes: &mut [u8], at: u64, image: &[u8]) {
    bytes[at as usize..at as usize + image.len()].copy_from_slice(image);
}

#[derive(Debug, Clone, Copy)]
enum Step {
    /// Write blocks `from .. from + n`.
    Write(u64, u64),
    /// The image's sync begins, ends, or the map's sync ends: whichever
    /// is next in the flush.
    Flush,
}

fn program(volume: Volume, rng: &mut Rng, len: usize) -> Vec<Step> {
    let blocks = volume.shape().blocks;
    (0..len)
        .map(|_| {
            if rng.below(3) == 0 {
                return Step::Flush;
            }
            let chunk = volume.hot[rng.below(volume.hot.len() as u64) as usize];
            let first = (chunk * CHUNK_BLOCKS + rng.below(CHUNK_BLOCKS)).min(blocks - 1);
            let most = if rng.below(8) == 0 { 300 } else { 6 };
            Step::Write(first, 1 + rng.below(most))
        })
        .collect()
}

/// Where a flush stands.
#[derive(Debug, Clone)]
enum Flush {
    Idle,
    /// The image's sync runs; it began with these bits.
    Imaging(Firming),
    /// The map's sync runs; it covers the file's first `covered`
    /// writes, and completes a flush of these blocks.
    Mapping(usize, BTreeSet<u64>),
}

fn blocks_of(firming: &Firming) -> BTreeSet<u64> {
    let mut blocks = BTreeSet::new();
    for (&chunk, bits) in &firming.bits {
        for bit in 0..CHUNK_BLOCKS {
            let (word, mask) = place(bit);
            if bits[word] & mask != 0 {
                blocks.insert(chunk * CHUNK_BLOCKS + bit);
            }
        }
    }
    blocks
}

fn present_blocks(map: &PresentMap) -> BTreeSet<u64> {
    let mut blocks = BTreeSet::new();
    for (&chunk, &index) in &map.by_chunk {
        for bit in 0..CHUNK_BLOCKS {
            if map.slots[index].present(bit) {
                blocks.insert(chunk * CHUNK_BLOCKS + bit);
            }
        }
    }
    blocks
}

struct Run {
    shape: Shape,
    map: PresentMap,
    file: MapFile,
    flush: Flush,
    /// Blocks whose write was acknowledged.
    acked: BTreeSet<u64>,
    /// Blocks a completed sync of the image covered.
    imaged: BTreeSet<u64>,
    /// Blocks a completed flush covered.
    promised: BTreeSet<u64>,
    mutants: Mutants,
}

impl Run {
    /// A map made in an older boot, taken up in this one, synced.
    fn new(volume: Volume, mutants: Mutants) -> Self {
        let shape = volume.shape();
        let mut old = PresentMap::new(shape, OLD, mutants);
        let mut durable = vec![0; shape.file_len() as usize];
        for (at, image) in old.write_begin() {
            put(&mut durable, at, &image);
        }
        let mut map = PresentMap::read(&durable, shape, mutants).unwrap_or(old);
        map.take_up(BOOT);
        let mut file = MapFile {
            durable,
            issued: Vec::new(),
        };
        file.write(map.write_begin());
        map.sync_begin();
        file.sync_end(file.issued.len());
        map.synced(true);
        Self {
            shape,
            map,
            file,
            flush: Flush::Idle,
            acked: BTreeSet::new(),
            imaged: BTreeSet::new(),
            promised: BTreeSet::new(),
            mutants,
        }
    }

    fn step(&mut self, step: Step) {
        match step {
            Step::Write(first, n) => {
                if self.map.mark(first, n).is_err() {
                    return;
                }
                self.file.write(self.map.write_begin());
                let end = (first + n).min(self.shape.blocks);
                self.acked.extend(first..end);
            }
            Step::Flush => match std::mem::replace(&mut self.flush, Flush::Idle) {
                Flush::Idle => self.flush = Flush::Imaging(self.map.firm_begin()),
                Flush::Imaging(firming) => {
                    let blocks = blocks_of(&firming);
                    self.imaged.extend(blocks.iter().copied());
                    self.map.firm(firming);
                    self.file.write(self.map.write_begin());
                    self.map.sync_begin();
                    self.flush = Flush::Mapping(self.file.issued.len(), blocks);
                }
                Flush::Mapping(covered, blocks) => {
                    self.file.sync_end(covered);
                    self.map.synced(true);
                    self.promised.extend(blocks);
                }
            },
        }
    }

    fn check(&self, rng: &mut Rng, tries: u64) -> Result<(), String> {
        let mut after_death = PresentMap::read(&self.file.after_death(), self.shape, self.mutants)
            .map_err(|e| format!("after a death: {e}"))?;
        after_death.take_up(BOOT);
        let found = present_blocks(&after_death);
        if found != self.acked {
            let lost: Vec<_> = self.acked.difference(&found).take(4).collect();
            let extra: Vec<_> = found.difference(&self.acked).take(4).collect();
            return Err(format!(
                "after a death, acknowledged blocks lost {lost:?}, unwritten found {extra:?}"
            ));
        }
        for _ in 0..tries {
            let bytes = self.file.after_power_cut(rng);
            let mut map = PresentMap::read(&bytes, self.shape, self.mutants)
                .map_err(|e| format!("after a power cut: {e}"))?;
            map.take_up(LATER);
            let found = present_blocks(&map);
            if let Some(block) = self.promised.difference(&found).next() {
                return Err(format!(
                    "after a power cut, block {block} a flush covered is absent"
                ));
            }
            if let Some(block) = found.difference(&self.imaged).next() {
                return Err(format!(
                    "after a power cut, block {block} no image sync covered is present"
                ));
            }
        }
        Ok(())
    }
}

fn programs(seeds: std::ops::Range<u64>, mutants: u128) -> Result<(), String> {
    for volume in [SMALL, LARGE] {
        for seed in seeds.clone() {
            let steps = program(volume, &mut Rng(seed), 50);
            let mut run = Run::new(volume, Mutants(mutants));
            let mut rng = Rng(seed ^ 0x5eed);
            for (i, &step) in steps.iter().enumerate() {
                run.step(step);
                run.check(&mut rng, 3).map_err(|e| {
                    format!(
                        "{} chunks, seed {seed}, after step {i} ({step:?}): {e}",
                        volume.chunks
                    )
                })?;
            }
        }
    }
    Ok(())
}

/// N1's rules on the map's own file: after a death and after a power
/// cut at every step of random programs, a start finds what R9 and R10
/// ask of it.
#[test]
fn after_a_death_or_a_power_cut_the_marks_are_what_was_promised() {
    programs(0..80, 0).unwrap_or_else(|e| panic!("{e}"));
}

/// Each defect of the map's rules fails the model test.
#[test]
fn the_model_test_notices_each_defect_of_the_map() {
    for mutant in [
        Mutants::PRESENT_TORN_TRUSTED,
        Mutants::PRESENT_BOOT_UNRECORDED,
        Mutants::PRESENT_TENTATIVE_TRUSTED,
        Mutants::PRESENT_MARK_UNWRITTEN,
        Mutants::PRESENT_FIRM_UNSNAPPED,
        Mutants::PRESENT_TWO_COPIES,
    ] {
        assert!(
            programs(0..80, mutant).is_err(),
            "the defect {mutant:#x} passed"
        );
    }
}
