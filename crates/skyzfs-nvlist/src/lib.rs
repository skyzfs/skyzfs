//! ZFS's packed nvlists and the configuration in a vdev's labels, read
//! and written strictly (M3.4, M3 notes N4). No I/O.
//!
//! The agent writes the configuration that the clone's offline session
//! (`contrib/skyzfs-reguid`) imports the clone from, and reads the
//! clone's labels to write it: what the pool is, which top-level vdev
//! the clone is, how many there are. This crate is that codec, and only
//! as much of it as a configuration needs: seven of libnvpair's types,
//! and every other refused.
//!
//! # The encoding, as this crate reads and writes it
//!
//! Cited from OpenZFS 2.4.1 (tag `zfs-2.4.1`), `module/nvpair/nvpair.c`
//! unless said otherwise; a line number is that tag's.
//!
//! - **A packed list** (`nvlist_common`, line 2590) is a header of four
//!   bytes, the encoding (1, XDR), the writer's byte order (1 little,
//!   0 big) and two zero bytes, then the list in XDR: big-endian 4-byte
//!   words. The byte-order byte does not change the XDR that follows;
//!   this crate reads either and writes 1, as amd64 and arm64 do.
//! - **A list** (`nvs_xdr_nvlist`, line 3205; `nvs_xdr_nvl_fini`, line
//!   3232) is its version (`NV_VERSION`, 0) and its flags, then its
//!   pairs, then two zero words. Every list ZFS writes has the flags
//!   `NV_UNIQUE_NAME` (1, `fnvlist_alloc`); this crate reads no other
//!   (the conservative reading: a list of another kind is not one a
//!   configuration has).
//! - **A pair** (`nvs_xdr_nvpair`, line 3612; `nvs_xdr_nvp_op`, line
//!   3299) is its encode size and decode size (words), its name (an XDR
//!   string: a length word, the bytes, zeros to a whole word), its type
//!   and element count (words), and its value. With no element (an
//!   empty array) no value is written at all.
//! - **The values**: a boolean flag (type 1, no element, nothing); a
//!   boolean value (21, a word, 0 or 1); a uint64 (8, two words); a
//!   string (9, an XDR string); a uint64 array (16: a count word, then
//!   the words); a list (19: the list as above); a list array (20: the
//!   lists one after another, no count).
//! - **The encode size** (`nvs_xdr_nvp_size`, line 3485) is 4 + 4 + 4 +
//!   the name rounded up to a word + 4 + 4, plus: 0 for a flag; 4 for a
//!   boolean value; 8 for a uint64; 4 + the string rounded up to a word;
//!   4 + 8 an element for a uint64 array, the 4 counted even when the
//!   array is empty and its count is not written; a list's own size (8
//!   for its version and flags, its pairs, 8 for its end); the lists'
//!   sizes for a list array. Decoding does not read it; this crate
//!   refuses a stream whose encode size is not this.
//! - **The decode size** is the size of the pair in memory
//!   (`NVP_SIZE_CALC`; `i_get_value_size`, line 1007): 16 + the name +
//!   its NUL rounded up to 8, plus the value's size rounded up to 8: 0
//!   for a flag, 4 for a boolean value, 8 for a uint64, the string and
//!   its NUL, 8 an element for a uint64 array, 24 for a list, 32 an
//!   element for a list array.
//! - **Depth**: a list may embed lists twenty deep and no deeper
//!   (`nvpair_max_recursion`, line 151, the kernel's; userland's is 100):
//!   the kernel, which reads a pool's configuration, refuses the 21st.
//! - **A name added again** (`nvlist_add_common`, line 1146) replaces
//!   the old pair, and the new one goes to the end: [`NvList::set`] does
//!   the same, so that a list built here packs as libnvpair packs the
//!   same calls.
//!
//! Strict: a stream is read only if it is the one this crate would write
//! for the list it holds (bar the byte-order byte): sizes, padding,
//! counts and the end, one pair to a name, names and strings of UTF-8
//! with no NUL. So a list read here and written again is the same bytes,
//! and equal lists are equal streams.
//!
//! # The labels
//!
//! [`read_labels`] reads the four `vdev_phys_t` areas of a vdev
//! (`include/sys/vdev_impl.h` lines 481 and 502: 112 KiB, the packed
//! list and then zeros, the label checksum in its last 40 bytes), holds
//! each to its checksum and each pair (0 and 2, 1 and 3) to itself, and
//! gives the fields of [`Config`] from the pair a cut's group reads. [`import_config`] writes the configuration the
//! offline session imports from, as `skyzfs-reguid-trials config` writes it.

use skyzfs_uberblock::{label_checksum_holds, Labels, ECK_LEN, LABELS};

mod config;
mod xdr;

pub use config::{import_config, ConfigError, MAX_CHILDREN};
pub use xdr::{decode, decode_area, encode, pair_sizes};

/// How many lists deep a list may embed: the kernel's
/// `nvpair_max_recursion`.
pub const MAX_DEPTH: usize = 20;

/// The size of a label's `vdev_phys_t`: the packed configuration, zeros,
/// and the label checksum.
pub const PHYS_SIZE: usize = 112 << 10;

/// Where a label's `vdev_phys_t` lies in it: after `vl_pad1` and
/// `vl_be`, 8 KiB each.
pub const PHYS_AT: u64 = 16 << 10;

/// A value of one of the seven types this crate takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    /// `DATA_TYPE_BOOLEAN`: a name with no value (a feature's name in
    /// `features_for_read`).
    Flag,
    /// `DATA_TYPE_BOOLEAN_VALUE`.
    Bool(bool),
    /// `DATA_TYPE_UINT64`.
    U64(u64),
    /// `DATA_TYPE_STRING`.
    Str(String),
    /// `DATA_TYPE_UINT64_ARRAY`.
    U64s(Vec<u64>),
    /// `DATA_TYPE_NVLIST`.
    List(NvList),
    /// `DATA_TYPE_NVLIST_ARRAY`.
    Lists(Vec<NvList>),
}

impl Value {
    /// libnvpair's number for the type (`data_type_t`).
    pub fn type_number(&self) -> i32 {
        match self {
            Value::Flag => 1,
            Value::U64(_) => 8,
            Value::Str(_) => 9,
            Value::U64s(_) => 16,
            Value::List(_) => 19,
            Value::Lists(_) => 20,
            Value::Bool(_) => 21,
        }
    }
}

/// A list of pairs with unique names (`NV_UNIQUE_NAME`), in their order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NvList {
    pairs: Vec<(String, Value)>,
}

impl NvList {
    /// An empty list.
    pub fn new() -> Self {
        Self::default()
    }

    /// The pairs, in order.
    pub fn pairs(&self) -> &[(String, Value)] {
        &self.pairs
    }

    /// The value named `name`.
    pub fn get(&self, name: &str) -> Option<&Value> {
        self.pairs.iter().find(|(n, _)| n == name).map(|(_, v)| v)
    }

    /// The uint64 named `name`, if there is one of that type.
    pub fn u64(&self, name: &str) -> Option<u64> {
        match self.get(name) {
            Some(Value::U64(v)) => Some(*v),
            _ => None,
        }
    }

    /// The string named `name`, if there is one of that type.
    pub fn str(&self, name: &str) -> Option<&str> {
        match self.get(name) {
            Some(Value::Str(v)) => Some(v),
            _ => None,
        }
    }

    /// The list named `name`, if there is one of that type.
    pub fn list(&self, name: &str) -> Option<&NvList> {
        match self.get(name) {
            Some(Value::List(v)) => Some(v),
            _ => None,
        }
    }

    /// The list array named `name`, if there is one of that type.
    pub fn lists(&self, name: &str) -> Option<&[NvList]> {
        match self.get(name) {
            Some(Value::Lists(v)) => Some(v),
            _ => None,
        }
    }

    /// Add `value` as `name`, as `fnvlist_add_*` does with
    /// `NV_UNIQUE_NAME`: a pair of that name is removed first, and the
    /// new pair goes to the end. Names are checked when the list is
    /// encoded.
    pub fn set(&mut self, name: &str, value: Value) {
        self.remove(name);
        self.pairs.push((name.to_string(), value));
    }

    /// Remove the pair named `name` and give its value.
    pub fn remove(&mut self, name: &str) -> Option<Value> {
        let at = self.pairs.iter().position(|(n, _)| n == name)?;
        Some(self.pairs.remove(at).1)
    }

    /// Append a pair whose name the caller knows is not in the list.
    fn push(&mut self, name: String, value: Value) {
        self.pairs.push((name, value));
    }
}

/// Why a stream was not read or a list not written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    /// The stream ends before what it says is in it.
    Short,
    /// The header is not XDR (byte 0 not 1, byte 1 not 0 or 1, or bytes
    /// 2 and 3 not zero).
    Header([u8; 4]),
    /// A list's version is not 0.
    Version(i32),
    /// A list's flags are not `NV_UNIQUE_NAME`.
    Flags(u32),
    /// A type other than the seven.
    Type(i32),
    /// An element count the type does not take: a flag has none, the
    /// other non-arrays one, an array not fewer than none.
    Elements { ty: i32, n: i32 },
    /// An array's own count disagrees with its pair's.
    ArrayCount { said: i32, found: u32 },
    /// A pair's sizes (encode, decode) are not those libnvpair writes.
    Sizes {
        found: (i32, i32),
        canonical: (i32, i32),
    },
    /// A list does not end with two zero words.
    End,
    /// Padding that is not zero.
    Padding,
    /// A NUL in a name or a string.
    Nul,
    /// A name or a string that is not UTF-8.
    NotUtf8,
    /// A pair with an empty name.
    EmptyName,
    /// A name twice in one list.
    Duplicate(String),
    /// A boolean value other than 0 and 1.
    BoolValue(i32),
    /// Lists embedded deeper than [`MAX_DEPTH`].
    Depth,
    /// Bytes after the list (in an area: bytes other than zero).
    Trailing,
    /// A pair, or a list, larger than libnvpair takes (`INT32_MAX`).
    TooLarge,
    /// A name longer than [`MAX_NAME`] bytes: libnvpair keeps a name's
    /// length with its NUL in an `int16_t`, refuses to add a name of
    /// 32767 bytes or more (`nvlist_add_common`, `name_sz >= 1 << 15`),
    /// and reads such a name back as a length of 0 or less, which it
    /// refuses (`i_validate_nvpair_name`).
    NameTooLong(usize),
}

/// The longest name libnvpair takes, in bytes without its NUL.
pub const MAX_NAME: usize = 32766;

/// A refusal of the codec.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// A stream not read, and the byte offset in it where that was seen.
    Decode { at: usize, kind: Kind },
    /// A list not written.
    Encode(Kind),
}

/// The fields of a label's configuration that [`Config`] gives, each of
/// which a label must have with its type.
pub const FIELDS: [&str; 10] = [
    "version",
    "name",
    "state",
    "txg",
    "pool_guid",
    "top_guid",
    "guid",
    "vdev_children",
    "vdev_tree",
    "features_for_read",
];

/// What a label says: the fields the agent uses, and the whole list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// `version`: the pool's on-disk version (5000 for a feature pool).
    pub version: u64,
    /// `name`: the pool's name.
    pub name: String,
    /// `state`: the pool's state (`pool_state_t`: 0 active, 1 exported).
    pub state: u64,
    /// `txg`: the group the configuration was written in.
    pub txg: u64,
    /// `pool_guid`.
    pub pool_guid: u64,
    /// `top_guid`: the top-level vdev this device is in.
    pub top_guid: u64,
    /// `guid`: this device's.
    pub guid: u64,
    /// `vdev_children`: how many top-level vdevs the pool has.
    pub vdev_children: u64,
    /// `vdev_tree`: the top-level vdev this device is in.
    pub vdev_tree: NvList,
    /// `features_for_read`: the features a reader must know.
    pub features_for_read: NvList,
    /// The whole list, every field.
    pub list: NvList,
}

impl Config {
    /// The fields of `list`, a label's configuration; refuses a list
    /// that lacks one of [`FIELDS`] or has it with another type.
    pub fn from_list(list: NvList) -> Result<Self, LabelError> {
        let u64_of = |name: &'static str| list.u64(name).ok_or(LabelError::Field(name));
        let list_of = |name: &'static str| list.list(name).cloned().ok_or(LabelError::Field(name));
        Ok(Config {
            version: u64_of("version")?,
            name: list
                .str("name")
                .ok_or(LabelError::Field("name"))?
                .to_string(),
            state: u64_of("state")?,
            txg: u64_of("txg")?,
            pool_guid: u64_of("pool_guid")?,
            top_guid: u64_of("top_guid")?,
            guid: u64_of("guid")?,
            vdev_children: u64_of("vdev_children")?,
            vdev_tree: list_of("vdev_tree")?,
            features_for_read: list_of("features_for_read")?,
            list,
        })
    }
}

/// Why one label was not read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LabelError {
    /// The area is not [`PHYS_SIZE`] bytes.
    Size(usize),
    /// Its label checksum does not hold at its offset.
    Checksum,
    /// Its list was not read.
    List(Error),
    /// It lacks a field of [`FIELDS`], or has it with another type.
    Field(&'static str),
    /// Its configuration is not that of the other label of its pair
    /// (labels 0 and 2, 1 and 3; given at label 2 or 3), or the two
    /// pairs hold different configurations at one group (given at
    /// label 1).
    Disagrees,
    /// The two pairs name another pool or another vdev: the field
    /// (`pool_guid`, `guid` or `top_guid`) that differs. Given at
    /// label 1.
    ///
    /// The cut falls inside a change of the pool's identity or shape:
    /// `zpool reguid` (`pool_guid`), or `zpool attach` or `detach`
    /// (`top_guid`, `guid`) wrote the new pair, and the cut came before
    /// the old one was rewritten. As the lead ruled, such a cut is
    /// refused, not read by its newer pair: a restore refuses it, says
    /// this cause, and the user picks another snapshot. In the recorded
    /// pools these are three cuts of `config` (groups 20, 25 and 35),
    /// pinned by `every_recorded_cut_reads_its_labels`.
    OtherDevice(&'static str),
    /// Both pairs were written in a group after the cut's, which is
    /// given. Given at label 0.
    AfterGroup(u64),
    /// The two pairs differ and the even pair (labels 0 and 2) is at
    /// group 0, the group of a label written before the device's first
    /// sync (`vdev_label_init`). OpenZFS 2.4.1 takes the first label it
    /// reads, when that one is at group 0, as it is, whatever the other
    /// labels hold (`vdev_label_read_config`; a later label at group 0 it
    /// skips once it holds one), where this rule would take the newest
    /// pair not above the cut's group: refused, so that a restore never
    /// reads another configuration than ZFS would. Given at label 0.
    UnsyncedFirst,
}

/// Why a device's labels were not read: the first label, in their
/// order, that was not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LabelsError {
    /// 0 to 3.
    pub label: usize,
    /// Why.
    pub why: LabelError,
}

/// Where the four `vdev_phys_t` areas of a vdev that is a whole device
/// of `size` bytes lie; `None` for a device too small for four labels.
pub fn phys_offsets(size: u64) -> Option<[u64; LABELS]> {
    let labels = Labels::for_size(size);
    let mut out = [0; LABELS];
    for (label, at) in out.iter_mut().enumerate() {
        *at = labels.label_offset(label)? + PHYS_AT;
    }
    Some(out)
}

/// Read one label's configuration from `area`, its `vdev_phys_t`, which
/// lies at `offset` on the device: the label checksum must hold at that
/// offset, the list must be read strictly, and every byte after it zero.
pub fn read_label(offset: u64, area: &[u8]) -> Result<Config, LabelError> {
    if area.len() != PHYS_SIZE {
        return Err(LabelError::Size(area.len()));
    }
    if !label_checksum_holds(area, offset) {
        return Err(LabelError::Checksum);
    }
    let list = decode_area(&area[..PHYS_SIZE - ECK_LEN]).map_err(LabelError::List)?;
    Config::from_list(list)
}

/// Read a device's configuration, at a cut of group `group`, from its
/// four labels' areas, each with its offset (see [`phys_offsets`]).
///
/// The labels are read as two pairs, 0 and 2, 1 and 3, as ZFS writes
/// them (`vdev_config_sync`): the even labels, then the uberblocks and a
/// flush, then the odd labels. A cut can fall between the two halves,
/// so the pairs may hold two configurations, of two groups. Every label
/// must be read (its checksum, its list, its fields); the two labels of
/// a pair must hold the same configuration; two pairs that differ must
/// name the same pool (`pool_guid`), the same device (`guid`) and the
/// same top-level vdev (`top_guid`), at two groups. The configuration
/// is the pair's whose group (`txg`) is the newest not above `group`,
/// as ZFS reads the label of the newest group not above the one it
/// loads (`vdev_label_read_config`). ZFS reads one more case otherwise:
/// a first label at group 0 is taken as it is, so two pairs that differ
/// with the even one at group 0 are refused
/// ([`LabelError::UnsyncedFirst`]). Anything else is refused: this is
/// N4's "agreement between the labels", read per pair.
pub fn read_labels(areas: [(u64, &[u8]); LABELS], group: u64) -> Result<Config, LabelsError> {
    let mut read = Vec::with_capacity(LABELS);
    for (label, (offset, area)) in areas.into_iter().enumerate() {
        read.push(read_label(offset, area).map_err(|why| LabelsError { label, why })?);
    }
    let refuse = |label, why| Err(LabelsError { label, why });
    for (first, second) in [(0, 2), (1, 3)] {
        if read[first].list != read[second].list {
            return refuse(second, LabelError::Disagrees);
        }
    }
    let mut read = read.into_iter();
    let (Some(even), Some(odd)) = (read.next(), read.next()) else {
        return refuse(0, LabelError::Size(0));
    };
    if even.list != odd.list {
        let fields = [
            ("pool_guid", even.pool_guid, odd.pool_guid),
            ("guid", even.guid, odd.guid),
            ("top_guid", even.top_guid, odd.top_guid),
        ];
        if let Some((field, _, _)) = fields.into_iter().find(|(_, a, b)| a != b) {
            return refuse(1, LabelError::OtherDevice(field));
        }
        if even.txg == odd.txg {
            return refuse(1, LabelError::Disagrees);
        }
        if even.txg == 0 {
            return refuse(0, LabelError::UnsyncedFirst);
        }
    }
    [even, odd]
        .into_iter()
        .filter(|config| config.txg <= group)
        .max_by_key(|config| config.txg)
        .ok_or(LabelsError {
            label: 0,
            why: LabelError::AfterGroup(group),
        })
}

#[cfg(test)]
mod tests;
