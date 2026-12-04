//! The XDR stream: decoding, encoding and the two sizes of a pair (see
//! the crate's documentation for the format).

use crate::{Error, Kind, NvList, Value, MAX_DEPTH, MAX_NAME};

const HEADER: [u8; 4] = [1, 1, 0, 0];
const NV_VERSION: i32 = 0;
const NV_UNIQUE_NAME: u32 = 1;

const T_FLAG: i32 = 1;
const T_U64: i32 = 8;
const T_STR: i32 = 9;
const T_U64S: i32 = 16;
const T_LIST: i32 = 19;
const T_LISTS: i32 = 20;
const T_BOOL: i32 = 21;

fn align4(n: u64) -> u64 {
    n.div_ceil(4) * 4
}

fn align8(n: u64) -> u64 {
    n.div_ceil(8) * 8
}

/// A list's encoded size: version and flags, its pairs, its end.
fn list_size(list: &NvList) -> Result<u64, Kind> {
    let mut size = 8 + 8;
    for (name, value) in list.pairs() {
        size += encode_size(name, value)?;
    }
    Ok(size)
}

/// A name libnvpair takes for its length: see [`Kind::NameTooLong`].
fn name_fits(name: &str) -> Result<(), Kind> {
    if name.len() > MAX_NAME {
        return Err(Kind::NameTooLong(name.len()));
    }
    Ok(())
}

fn encode_size(name: &str, value: &Value) -> Result<u64, Kind> {
    name_fits(name)?;
    let head = 4 + 4 + 4 + align4(name.len() as u64) + 4 + 4;
    let value = match value {
        Value::Flag => 0,
        Value::Bool(_) => 4,
        Value::U64(_) => 8,
        Value::Str(s) => 4 + align4(s.len() as u64),
        Value::U64s(words) => 4 + 8 * words.len() as u64,
        Value::List(list) => list_size(list)?,
        Value::Lists(lists) => {
            let mut size = 0;
            for list in lists {
                size += list_size(list)?;
            }
            size
        }
    };
    let size = head + value;
    if size > i32::MAX as u64 {
        return Err(Kind::TooLarge);
    }
    Ok(size)
}

/// Every caller asks [`encode_size`] first, which refuses a name too
/// long.
fn decode_size(name: &str, value: &Value) -> Result<u64, Kind> {
    let value = match value {
        Value::Flag => 0,
        Value::Bool(_) => 4,
        Value::U64(_) => 8,
        Value::Str(s) => s.len() as u64 + 1,
        Value::U64s(words) => 8 * words.len() as u64,
        Value::List(_) => 24,
        Value::Lists(lists) => 32 * lists.len() as u64,
    };
    let size = align8(16 + name.len() as u64 + 1) + align8(value);
    if size > i32::MAX as u64 {
        return Err(Kind::TooLarge);
    }
    Ok(size)
}

/// The encode size and decode size libnvpair writes for a pair of
/// `name` and `value`.
pub fn pair_sizes(name: &str, value: &Value) -> Result<(u32, u32), Error> {
    let enc = encode_size(name, value).map_err(Error::Encode)?;
    let dec = decode_size(name, value).map_err(Error::Encode)?;
    // Both are at most i32::MAX.
    Ok((enc as u32, dec as u32))
}

// --- decoding ----------------------------------------------------------------

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn fail<T>(&self, kind: Kind) -> Result<T, Error> {
        Err(Error::Decode { at: self.at, kind })
    }

    fn left(&self) -> usize {
        self.bytes.len() - self.at
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], Error> {
        if self.left() < n {
            return self.fail(Kind::Short);
        }
        let out = &self.bytes[self.at..self.at + n];
        self.at += n;
        Ok(out)
    }

    fn word(&mut self) -> Result<[u8; 4], Error> {
        let mut w = [0; 4];
        w.copy_from_slice(self.take(4)?);
        Ok(w)
    }

    fn i32(&mut self) -> Result<i32, Error> {
        Ok(i32::from_be_bytes(self.word()?))
    }

    fn u32(&mut self) -> Result<u32, Error> {
        Ok(u32::from_be_bytes(self.word()?))
    }

    fn u64(&mut self) -> Result<u64, Error> {
        let mut w = [0; 8];
        w.copy_from_slice(self.take(8)?);
        Ok(u64::from_be_bytes(w))
    }

    /// An XDR string: its length, its bytes, zeros to a whole word; UTF-8
    /// with no NUL.
    fn string(&mut self) -> Result<String, Error> {
        let len = self.u32()? as usize;
        let start = self.at;
        let bytes = self.take(len)?;
        let pad = (4 - len % 4) % 4;
        if self.take(pad)?.iter().any(|&b| b != 0) {
            return Err(Error::Decode {
                at: start + len,
                kind: Kind::Padding,
            });
        }
        if bytes.contains(&0) {
            return Err(Error::Decode {
                at: start,
                kind: Kind::Nul,
            });
        }
        String::from_utf8(bytes.to_vec()).map_err(|_| Error::Decode {
            at: start,
            kind: Kind::NotUtf8,
        })
    }

    fn list(&mut self, depth: usize) -> Result<NvList, Error> {
        let version = self.i32()?;
        if version != NV_VERSION {
            return self.fail(Kind::Version(version));
        }
        let flags = self.u32()?;
        if flags != NV_UNIQUE_NAME {
            return self.fail(Kind::Flags(flags));
        }
        let mut list = NvList::new();
        loop {
            let start = self.at;
            let enc = self.i32()?;
            let dec = self.i32()?;
            if dec == 0 {
                // libnvpair ends a list at a decode size of 0 whatever the
                // encode size; this crate also wants the encode size 0.
                if enc != 0 {
                    return Err(Error::Decode {
                        at: start,
                        kind: Kind::End,
                    });
                }
                return Ok(list);
            }
            let name_at = self.at;
            let name = self.string()?;
            if name.is_empty() {
                return Err(Error::Decode {
                    at: name_at,
                    kind: Kind::EmptyName,
                });
            }
            if let Err(kind) = name_fits(&name) {
                return Err(Error::Decode { at: name_at, kind });
            }
            let ty = self.i32()?;
            let n = self.i32()?;
            let value = self.value(ty, n, depth)?;
            let canonical = (encode_size(&name, &value), decode_size(&name, &value));
            let (Ok(ce), Ok(cd)) = canonical else {
                return Err(Error::Decode {
                    at: start,
                    kind: Kind::TooLarge,
                });
            };
            // Both are at most i32::MAX.
            let canonical = (ce as i32, cd as i32);
            if (enc, dec) != canonical {
                return Err(Error::Decode {
                    at: start,
                    kind: Kind::Sizes {
                        found: (enc, dec),
                        canonical,
                    },
                });
            }
            if list.get(&name).is_some() {
                return Err(Error::Decode {
                    at: name_at,
                    kind: Kind::Duplicate(name),
                });
            }
            list.push(name, value);
        }
    }

    fn value(&mut self, ty: i32, n: i32, depth: usize) -> Result<Value, Error> {
        let one = match ty {
            T_FLAG => n == 0,
            T_U64 | T_STR | T_LIST | T_BOOL => n == 1,
            T_U64S | T_LISTS => n >= 0,
            _ => return self.fail(Kind::Type(ty)),
        };
        if !one {
            return self.fail(Kind::Elements { ty, n });
        }
        // n is not negative here.
        let n = n as usize;
        Ok(match ty {
            T_FLAG => Value::Flag,
            T_BOOL => match self.i32()? {
                0 => Value::Bool(false),
                1 => Value::Bool(true),
                other => return self.fail(Kind::BoolValue(other)),
            },
            T_U64 => Value::U64(self.u64()?),
            T_STR => Value::Str(self.string()?),
            T_U64S if n == 0 => Value::U64s(Vec::new()),
            T_U64S => {
                let count = self.u32()?;
                if count as usize != n {
                    return self.fail(Kind::ArrayCount {
                        said: n as i32,
                        found: count,
                    });
                }
                if self.left() / 8 < n {
                    return self.fail(Kind::Short);
                }
                let mut words = Vec::with_capacity(n);
                for _ in 0..n {
                    words.push(self.u64()?);
                }
                Value::U64s(words)
            }
            T_LIST => Value::List(self.embedded(depth)?),
            _ => {
                // T_LISTS: each list is at least 16 bytes.
                if self.left() / 16 < n {
                    return self.fail(Kind::Short);
                }
                let mut lists = Vec::with_capacity(n);
                for _ in 0..n {
                    lists.push(self.embedded(depth)?);
                }
                Value::Lists(lists)
            }
        })
    }

    fn embedded(&mut self, depth: usize) -> Result<NvList, Error> {
        if depth >= MAX_DEPTH {
            return self.fail(Kind::Depth);
        }
        self.list(depth + 1)
    }
}

fn decode_prefix(bytes: &[u8]) -> Result<(NvList, usize), Error> {
    if bytes.len() < 4 {
        return Err(Error::Decode {
            at: 0,
            kind: Kind::Short,
        });
    }
    let header = [bytes[0], bytes[1], bytes[2], bytes[3]];
    if header[0] != 1 || header[1] > 1 || header[2] != 0 || header[3] != 0 {
        return Err(Error::Decode {
            at: 0,
            kind: Kind::Header(header),
        });
    }
    let mut reader = Reader { bytes, at: 4 };
    let list = reader.list(0)?;
    Ok((list, reader.at))
}

/// The size `nvlist_pack` gives a packed list: the header and the
/// list's encode size, which is longer than the stream by 4 bytes for
/// each empty uint64 array (its count is counted but not written); the
/// buffer is zeroed (`nv_mem_zalloc`), so those bytes are zeros after
/// the stream.
fn packed_size(list: &NvList) -> Result<u64, Kind> {
    Ok(HEADER.len() as u64 + list_size(list)?)
}

/// Read a packed list that is the whole of `bytes`, as `nvlist_pack`
/// writes it: the stream, then zeros to its packed size (see
/// [`encode`]).
pub fn decode(bytes: &[u8]) -> Result<NvList, Error> {
    let (list, end) = decode_prefix(bytes)?;
    let size = packed_size(&list).map_err(|kind| Error::Decode { at: 0, kind })?;
    let len = bytes.len() as u64;
    if len < size {
        return Err(Error::Decode {
            at: bytes.len(),
            kind: Kind::Short,
        });
    }
    if len > size {
        return Err(Error::Decode {
            at: size as usize,
            kind: Kind::Trailing,
        });
    }
    if let Some(at) = bytes[end..].iter().position(|&b| b != 0) {
        return Err(Error::Decode {
            at: end + at,
            kind: Kind::Trailing,
        });
    }
    Ok(list)
}

/// Read a packed list at the start of `bytes`, an area the list was
/// written into (a label's `vp_nvlist`): every byte after it must be
/// zero.
pub fn decode_area(bytes: &[u8]) -> Result<NvList, Error> {
    let (list, end) = decode_prefix(bytes)?;
    if let Some(at) = bytes[end..].iter().position(|&b| b != 0) {
        return Err(Error::Decode {
            at: end + at,
            kind: Kind::Trailing,
        });
    }
    Ok(list)
}

// --- encoding ----------------------------------------------------------------

fn put_i32(out: &mut Vec<u8>, v: i32) {
    out.extend_from_slice(&v.to_be_bytes());
}

fn put_string(out: &mut Vec<u8>, s: &str) -> Result<(), Kind> {
    if s.as_bytes().contains(&0) {
        return Err(Kind::Nul);
    }
    let len = u32::try_from(s.len()).map_err(|_| Kind::TooLarge)?;
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(s.as_bytes());
    out.resize(out.len() + (4 - s.len() % 4) % 4, 0);
    Ok(())
}

fn put_list(out: &mut Vec<u8>, list: &NvList, depth: usize) -> Result<(), Kind> {
    put_i32(out, NV_VERSION);
    out.extend_from_slice(&NV_UNIQUE_NAME.to_be_bytes());
    for (name, value) in list.pairs() {
        if name.is_empty() {
            return Err(Kind::EmptyName);
        }
        let enc = encode_size(name, value)?;
        let dec = decode_size(name, value)?;
        // Both are at most i32::MAX.
        put_i32(out, enc as i32);
        put_i32(out, dec as i32);
        put_string(out, name)?;
        put_i32(out, value.type_number());
        let n = match value {
            Value::Flag => 0,
            Value::U64s(words) => i32::try_from(words.len()).map_err(|_| Kind::TooLarge)?,
            Value::Lists(lists) => i32::try_from(lists.len()).map_err(|_| Kind::TooLarge)?,
            _ => 1,
        };
        put_i32(out, n);
        match value {
            Value::Flag => {}
            Value::Bool(b) => put_i32(out, i32::from(*b)),
            Value::U64(v) => out.extend_from_slice(&v.to_be_bytes()),
            Value::Str(s) => put_string(out, s)?,
            Value::U64s(words) if words.is_empty() => {}
            Value::U64s(words) => {
                put_i32(out, n);
                for w in words {
                    out.extend_from_slice(&w.to_be_bytes());
                }
            }
            Value::List(inner) => put_embedded(out, inner, depth)?,
            Value::Lists(lists) => {
                for inner in lists {
                    put_embedded(out, inner, depth)?;
                }
            }
        }
    }
    put_i32(out, 0);
    put_i32(out, 0);
    Ok(())
}

fn put_embedded(out: &mut Vec<u8>, list: &NvList, depth: usize) -> Result<(), Kind> {
    if depth >= MAX_DEPTH {
        return Err(Kind::Depth);
    }
    put_list(out, list, depth + 1)
}

/// Pack `list` as `nvlist_pack` packs it with `NV_ENCODE_XDR` on a
/// little-endian host: the stream, then a zero word for each empty
/// uint64 array anywhere in it (the buffer is the encode size, which
/// counts a count word such an array does not write). Refuses a list
/// libnvpair would not read back: an empty name, a name longer than
/// [`MAX_NAME`], a NUL, lists deeper than [`MAX_DEPTH`], a pair larger
/// than `INT32_MAX`.
pub fn encode(list: &NvList) -> Result<Vec<u8>, Error> {
    let mut out = HEADER.to_vec();
    put_list(&mut out, list, 0).map_err(Error::Encode)?;
    let size = packed_size(list).map_err(Error::Encode)?;
    let size = usize::try_from(size).map_err(|_| Error::Encode(Kind::TooLarge))?;
    out.resize(size, 0);
    Ok(out)
}
