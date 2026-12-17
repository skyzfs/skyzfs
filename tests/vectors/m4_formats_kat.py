#!/usr/bin/env python3
"""Known answers for the encryption's formats (M4.5d), from an
implementation independent of the Rust code.

Written from `docs/skyzfs-m4-encryption-design.md` §3.2 (the normative
encodings) and `docs/skyzfs-m4-encryption-formats-plan.md` §1 (the
formats, byte by byte), not from `crates/skynbd-format`. Python's
standard library only: AES-256 and GCM are implemented here from FIPS 197
and NIST SP 800-38D, HKDF from RFC 5869 over `hmac`, and postcard's
encoding of the bodies from its specification, so that CI needs nothing
installed and the vectors are pinned by code that shares nothing with
the crates. Each primitive is checked against its standard's vector
before any vector is made.

The sealed small objects (step d3): SREF v2, SSNP v2, SCLN v2 and `SZMN`
v1, each sealed with a fixed salt under the test key the crates' tests
use (VK = 00..1f, lineage 40..4f, volume 60..6f, key id 1).

SSUP v3, the encrypted superblock (step d4, formats plan §1.2): its
1131 bytes as made from given plain fields and two passphrase slots with
fixed salts, under a stand-in KDF (SHA-512 of the passphrase, the salt
and m, t, p four bytes big-endian each: the crates' test KDF `Counting`),
so that the Rust tests can also unlock it; the same superblock for a
clone (volume 70..7f), and with its slot at position 1 removed.

    python3 tests/vectors/m4_formats_kat.py            # print the vectors
    python3 tests/vectors/m4_formats_kat.py --write    # write the file
    python3 tests/vectors/m4_formats_kat.py --check    # diff with the file

`--check` exits 1, with a diff, when the committed file
`tests/vectors/m4_formats_kat.txt` (which the Rust tests read) differs
from what this program makes: CI runs it, so the two cannot drift.
"""

import difflib
import hashlib
import hmac
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
VECTORS = os.path.join(HERE, "m4_formats_kat.txt")

# ------------------------------------------------------------- AES-256


def _xtime(a):
    a <<= 1
    return (a ^ 0x1B) & 0xFF if a & 0x100 else a


def _gmul(a, b):
    r = 0
    while b:
        if b & 1:
            r ^= a
        a = _xtime(a)
        b >>= 1
    return r


def _sbox():
    """FIPS 197 §5.1.1: the multiplicative inverse in GF(2^8), then the
    affine transformation."""
    box = []
    for x in range(256):
        inv = 0
        if x:
            for y in range(1, 256):
                if _gmul(x, y) == 1:
                    inv = y
                    break
        s = inv
        for shift in range(1, 5):
            s ^= ((inv << shift) | (inv >> (8 - shift))) & 0xFF
        box.append(s ^ 0x63)
    return box


SBOX = _sbox()


def _expand_key(key):
    """FIPS 197 §5.2 for Nk = 8, Nr = 14: 60 words."""
    assert len(key) == 32
    words = [list(key[4 * i : 4 * i + 4]) for i in range(8)]
    rcon = 1
    for i in range(8, 60):
        t = list(words[i - 1])
        if i % 8 == 0:
            t = t[1:] + t[:1]
            t = [SBOX[b] for b in t]
            t[0] ^= rcon
            rcon = _xtime(rcon)
        elif i % 8 == 4:
            t = [SBOX[b] for b in t]
        words.append([a ^ b for a, b in zip(words[i - 8], t)])
    return [sum(words[4 * r : 4 * r + 4], []) for r in range(15)]


def _encrypt_block(round_keys, block):
    """FIPS 197 §5.1: the cipher, on a state of 16 bytes in column order."""
    s = [b ^ k for b, k in zip(block, round_keys[0])]
    for rnd in range(1, 15):
        s = [SBOX[b] for b in s]
        # ShiftRows: row r of column c is byte 4c + r.
        s = [s[(4 * (c + r) + r) % 16] for c in range(4) for r in range(4)]
        if rnd != 14:
            out = []
            for c in range(4):
                a = s[4 * c : 4 * c + 4]
                out += [
                    _gmul(a[0], 2) ^ _gmul(a[1], 3) ^ a[2] ^ a[3],
                    a[0] ^ _gmul(a[1], 2) ^ _gmul(a[2], 3) ^ a[3],
                    a[0] ^ a[1] ^ _gmul(a[2], 2) ^ _gmul(a[3], 3),
                    _gmul(a[0], 3) ^ a[1] ^ a[2] ^ _gmul(a[3], 2),
                ]
            s = out
        s = [b ^ k for b, k in zip(s, round_keys[rnd])]
    return bytes(s)


# ----------------------------------------------------------------- GCM


def _ghash_mul(x, y):
    """SP 800-38D §6.3, on 128-bit integers, bit 0 the most significant."""
    r = 0xE1 << 120
    z = 0
    v = y
    for i in range(127, -1, -1):
        if (x >> i) & 1:
            z ^= v
        v = (v >> 1) ^ r if v & 1 else v >> 1
    return z


def _ghash(h, data):
    y = 0
    for i in range(0, len(data), 16):
        y = _ghash_mul(y ^ int.from_bytes(data[i : i + 16], "big"), h)
    return y


def _pad16(b):
    return b + bytes(-len(b) % 16)


def aes256_gcm_seal(key, iv, aad, plaintext):
    """SP 800-38D §7.1 with a 96-bit IV: ciphertext ‖ 16-byte tag."""
    assert len(iv) == 12
    rk = _expand_key(key)
    h = int.from_bytes(_encrypt_block(rk, bytes(16)), "big")
    j0 = iv + b"\x00\x00\x00\x01"
    out = bytearray()
    for i in range(0, len(plaintext), 16):
        counter = (2 + i // 16) & 0xFFFFFFFF
        stream = _encrypt_block(rk, iv + counter.to_bytes(4, "big"))
        chunk = plaintext[i : i + 16]
        out += bytes(a ^ b for a, b in zip(chunk, stream))
    lengths = (8 * len(aad)).to_bytes(8, "big") + (8 * len(out)).to_bytes(8, "big")
    s = _ghash(h, _pad16(aad) + _pad16(bytes(out)) + lengths)
    tag = (s ^ int.from_bytes(_encrypt_block(rk, j0), "big")).to_bytes(16, "big")
    return bytes(out) + tag


# ---------------------------------------------------------------- HKDF


def hkdf_sha256(salt, ikm, info, length):
    """RFC 5869 §2.2 and §2.3."""
    prk = hmac.new(salt, ikm, hashlib.sha256).digest()
    okm, t, n = b"", b"", 1
    while len(okm) < length:
        t = hmac.new(prk, t + info + bytes([n]), hashlib.sha256).digest()
        okm += t
        n += 1
    return okm[:length]


def self_test():
    # FIPS 197 Appendix C.3: AES-256.
    rk = _expand_key(bytes(range(32)))
    got = _encrypt_block(rk, bytes.fromhex("00112233445566778899aabbccddeeff"))
    assert got.hex() == "8ea2b7ca516745bfeafc49904b496089", got.hex()
    # The GCM specification's test case 16 (AES-256, 96-bit IV, AAD).
    got = aes256_gcm_seal(
        bytes.fromhex("feffe9928665731c6d6a8f9467308308" * 2),
        bytes.fromhex("cafebabefacedbaddecaf888"),
        bytes.fromhex("feedfacedeadbeeffeedfacedeadbeefabaddad2"),
        bytes.fromhex(
            "d9313225f88406e5a55909c5aff5269a86a7a9531534f7da2e4c303d8a318a72"
            "1c3c0c95956809532fcf0e2449a6b525b16aedf5aa0de657ba637b39"
        ),
    )
    assert got.hex() == (
        "522dc1f099567d07f47f37a32a84427d643a8cdcbfe5c0c97598a2bd2555d1aa"
        "8cb08e48590dbb3da7b08b1056828838c5f61e6393ba7a0abcc9f66276fc6ece"
        "0f4e1768cddf8853bb2d551b"
    ), got.hex()
    # RFC 5869, test case 1.
    got = hkdf_sha256(bytes(range(13)), b"\x0b" * 22, bytes(range(0xF0, 0xFA)), 42)
    assert got.hex() == (
        "3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf"
        "34007208d5b887185865"
    ), got.hex()


# ------------------------------------------------------------ postcard
#
# postcard's wire format: unsigned integers wider than a byte as LEB128
# varints, u8 as itself, a string or a sequence as a varint length then
# its items, an option as 0 or 1 then the value, a unit enum variant as
# its index's varint, a fixed array and a tuple or struct as their items
# one after another, a newtype as its inner value. A ULID is serialized
# as its 26-character Crockford base32 string.


def varint(n):
    assert n >= 0
    out = bytearray()
    while True:
        b = n & 0x7F
        n >>= 7
        if n:
            out.append(b | 0x80)
        else:
            out.append(b)
            return bytes(out)


def pc_str(s):
    b = s.encode()
    return varint(len(b)) + b


def pc_bytes(b):
    return varint(len(b)) + bytes(b)


def pc_option(v, enc):
    return b"\x00" if v is None else b"\x01" + enc(v)


CROCKFORD = "0123456789ABCDEFGHJKMNPQRSTVWXYZ"


def pc_ulid(b16):
    n = int.from_bytes(b16, "big")
    text = "".join(CROCKFORD[(n >> (5 * i)) & 31] for i in range(25, -1, -1))
    return pc_str(text)


def ids(start):
    return bytes(range(start, start + 16))


# --------------------------------------------------------- the formats

VK = bytes(range(32))
LINEAGE = ids(0x40)
VOLUME = ids(0x60)
KEY_ID = 1
SALT = bytes(range(0xC0, 0xE0))


def frame(magic, version, flags=0):
    """The frame every object has: magic, version and flags, u16 little-
    endian (the formats plan §1.1)."""
    return magic + version.to_bytes(2, "little") + flags.to_bytes(2, "little")


def seal(header, kind, volume, body, salt):
    """A sealed small object (design §3.2, formats plan §1.1): frame ‖
    salt ‖ AES-256-GCM(body) ‖ tag. The key is HKDF-SHA256(VK, lineage,
    "skyzfs/obj/v1" ‖ kind ‖ volume ‖ key id BE ‖ salt); the nonce twelve
    zero bytes; the associated data the frame header ‖ kind ‖ volume ‖
    key id BE."""
    kid = KEY_ID.to_bytes(4, "big")
    info = b"skyzfs/obj/v1" + bytes([kind]) + volume + kid + salt
    assert len(info) == 66
    key = hkdf_sha256(LINEAGE, VK, info, 32)
    aad = header + bytes([kind]) + volume + kid
    assert len(aad) == 29
    return header + salt + aes256_gcm_seal(key, bytes(12), aad, body)


def refs_body():
    """The rows of the KAT's SREF v2, as `RefsObject` (refs, pins, meta,
    owner), then `seq` (formats plan §1.3)."""
    refs = [("head", b"\x11" * 32, 7), ("snap/nightly", b"\x22" * 32, 1)]
    pins = [("snap/nightly", "clone:c1")]
    meta = [("skyzfs/snap/t", bytes([1, 2, 3, 0xFF]))]
    owner = ("node-a:0123", 3, 1_753_000_030_000)
    seq = 300
    out = varint(len(refs))
    for name, commit, gen in refs:
        out += pc_str(name) + commit + varint(gen)
    out += varint(len(pins))
    for name, holder in pins:
        out += pc_str(name) + pc_str(holder)
    out += varint(len(meta))
    for name, value in meta:
        out += pc_str(name) + pc_bytes(value)
    out += pc_option(owner, lambda o: pc_str(o[0]) + varint(o[1]) + varint(o[2]))
    return out + varint(seq)


def manifest_body():
    """The KAT's SSNP v2 body, `SnapshotManifest` as v1's (formats plan
    §1.4): snap_id, vol_id, ref_name, commit, parent_snap, kind (Rpo is
    variant 1), created_at_ms."""
    return (
        pc_ulid(ids(0xA0))
        + pc_ulid(VOLUME)
        + pc_str("snap/nightly")
        + b"\x07" * 32
        + pc_option(ids(0xB0), pc_ulid)
        + varint(1)
        + varint(1_753_000_000_000)
    )


def clone_base_body():
    """The KAT's SCLN v2 body, `CloneBase` as v1's (formats plan §1.5):
    base_vol, base_commit, created_at_ms. Sealed for the clone, VOLUME."""
    return pc_ulid(ids(0x50)) + b"\x05" * 32 + varint(1_753_000_000_000)


def zfs_manifest():
    """The KAT's ZFS manifest: raw bytes, the envelope's length gives it
    (formats plan §1.6)."""
    return b"a ZFS manifest\n" + bytes(range(256))


# -------------------------------------------------------------- SSUP v3
#
# The fixed layout of the formats plan §1.2: the frame, then big-endian
# fields at fixed offsets, eight positions of 125 bytes, and the MAC over
# every byte before it. Design §3.1 and §3.2 give the slot's wrap, the KCV
# and the MAC key.

KID = KEY_ID.to_bytes(4, "big")
SUITE = 1
F = 65536
OPERATOR = b"the operator's passphrase"
RECOVERY = b"the recovery passphrase"
DEFAULT = (256 * 1024, 3, 4)
GENERATED = (64 * 1024, 3, 4)
OTHER_VOLUME = ids(0x70)


def be(n, width):
    return n.to_bytes(width, "big")


def stand_in_kdf(passphrase, salt, params):
    """The crates' test KDF `Counting` in place of Argon2id: SHA-512 of the
    passphrase, the salt, and m, t, p four bytes big-endian each; the KEK
    is the first 32 bytes, the check the last 32 (design §3.1)."""
    m, t, p = params
    return hashlib.sha512(passphrase + salt + be(m, 4) + be(t, 4) + be(p, 4)).digest()


def passphrase_slot(passphrase, salt, position, params):
    """A passphrase slot as a position holds it (formats plan §1.2): kind
    1, m, t, p, the salt, the check, VK wrapped. The wrap is AES-256-GCM
    under the KEK with nonce 0 and associated data "skyzfs/slot/v1" ‖
    lineage ‖ position ‖ kind ‖ m t p ‖ key id (design §3.1, §3.2)."""
    m, t, p = params
    mtp = be(m, 4) + be(t, 4) + be(p, 4)
    out = stand_in_kdf(passphrase, salt, params)
    kek, check = out[:32], out[32:]
    aad = b"skyzfs/slot/v1" + LINEAGE + bytes([position, 1]) + mtp + KID
    assert len(aad) == 48
    wrapped = aes256_gcm_seal(kek, bytes(12), aad, VK)
    assert len(wrapped) == 48
    slot = bytes([1]) + mtp + salt + check + wrapped
    assert len(slot) == 125
    return slot


def kcv():
    """The first 16 bytes of HMAC-SHA256(HKDF(VK, lineage, "skyzfs/kcv/v1"),
    lineage ‖ key id) (design §3.1)."""
    key = hkdf_sha256(LINEAGE, VK, b"skyzfs/kcv/v1", 32)
    return hmac.new(key, LINEAGE + KID, hashlib.sha256).digest()[:16]


def ssup3(volume, plain, generation, positions):
    """An SSUP v3 of `volume`: plain = (size, format_major, created_at_ms,
    shard_bytes); positions, eight, each None or a slot's 125 bytes. The
    MAC is HMAC-SHA256 under HKDF(VK, lineage, "skyzfs/sb/v1" ‖ volume ‖
    key id) over bytes [0, 1099)."""
    size, major, created, shard = plain
    out = frame(b"SSUP", 3)
    out += volume + be(size, 8) + be(major, 2) + be(created, 8) + be(shard, 8)
    out += bytes([SUITE]) + be(F, 4) + LINEAGE + KID + kcv() + be(generation, 8)
    assert len(out) == 99
    assert len(positions) == 8
    for slot in positions:
        out += bytes(125) if slot is None else slot
    assert len(out) == 1099
    key = hkdf_sha256(LINEAGE, VK, b"skyzfs/sb/v1" + volume + KID, 32)
    out += hmac.new(key, out, hashlib.sha256).digest()
    assert len(out) == 1131
    return out


def ssup3_vectors():
    slot0 = passphrase_slot(OPERATOR, bytes(range(0x80, 0xA0)), 0, DEFAULT)
    slot1 = passphrase_slot(RECOVERY, bytes(range(0xA0, 0xC0)), 1, GENERATED)
    plain = (1 << 40, 1, 1_753_000_000_000, 64 << 20)
    clone_plain = (1 << 41, 1, 1_753_000_100_000, 64 << 20)
    both = [slot0, slot1] + [None] * 6
    stored = ssup3(VOLUME, plain, 1, both)
    clone = ssup3(OTHER_VOLUME, clone_plain, 1, both)
    removed = ssup3(VOLUME, plain, 2, [slot0] + [None] * 7)
    return [
        "# SSUP v3: the stand-in KDF is SHA-512(passphrase, salt, m, t, p).",
        f"ssup3.passphrase0 {OPERATOR.hex()}",
        f"ssup3.passphrase1 {RECOVERY.hex()}",
        f"ssup3.slot0 {slot0.hex()}",
        f"ssup3.slot1 {slot1.hex()}",
        f"ssup3.kcv {kcv().hex()}",
        f"ssup3.stored {stored.hex()}",
        f"ssup3.mac {stored[1099:].hex()}",
        f"ssup3_clone.stored {clone.hex()}",
        f"ssup3_removed1.stored {removed.hex()}",
    ]


def vectors():
    objects = [
        ("sref2", b"SREF", 2, 1, refs_body()),
        ("ssnp2", b"SSNP", 2, 2, manifest_body()),
        ("scln2", b"SCLN", 2, 4, clone_base_body()),
        ("szmn1", b"SZMN", 1, 3, zfs_manifest()),
    ]
    lines = [
        "# Known answers of the encryption's sealed formats (M4.5d).",
        "# Made by tests/vectors/m4_formats_kat.py; do not edit by hand.",
        "# VK 00..1f, lineage 40..4f, volume 60..6f, key id 1.",
    ]
    for name, magic, version, kind, body in objects:
        header = frame(magic, version)
        stored = seal(header, kind, VOLUME, body, SALT)
        assert len(stored) == len(body) + 56
        lines += [
            f"{name}.header {header.hex()}",
            f"{name}.salt {SALT.hex()}",
            f"{name}.body {body.hex()}",
            f"{name}.stored {stored.hex()}",
        ]
    lines += ssup3_vectors()
    return "\n".join(lines) + "\n"


def main(argv):
    self_test()
    text = vectors()
    if argv[1:] == ["--write"]:
        with open(VECTORS, "w", encoding="ascii") as f:
            f.write(text)
        return 0
    if argv[1:] == ["--check"]:
        with open(VECTORS, encoding="ascii") as f:
            committed = f.read()
        if committed == text:
            print(f"{VECTORS}: as this program makes them")
            return 0
        sys.stdout.writelines(
            difflib.unified_diff(
                committed.splitlines(keepends=True),
                text.splitlines(keepends=True),
                "committed",
                "made",
            )
        )
        return 1
    if argv[1:]:
        print(__doc__, file=sys.stderr)
        return 2
    sys.stdout.write(text)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
