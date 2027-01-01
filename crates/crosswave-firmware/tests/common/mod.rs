//! Builds miniature containers in the same formats as the real update.

use aes::cipher::{Block, BlockCipherEncrypt, KeyInit, KeyIvInit, StreamCipher};
use aes::{Aes128, Aes256};
use crosswave_firmware::{pup, sce};
use hmac::{Hmac, Mac};
use miniz_oxide::deflate::compress_to_vec_zlib;
use sha1::Sha1;

pub fn hmac(key: &[u8; 64], data: &[u8]) -> [u8; 20] {
    Hmac::<Sha1>::new(&(*key).into()).chain_update(data).finalize().into_bytes().into()
}

fn ctr(key: [u8; 16], iv: [u8; 16], data: &mut [u8]) {
    ctr::Ctr128BE::<Aes128>::new(&key.into(), &iv.into()).apply_keystream(data);
}

fn put32(out: &mut [u8], at: usize, v: u32) {
    out[at..at + 4].copy_from_slice(&v.to_be_bytes());
}

fn put64(out: &mut [u8], at: usize, v: u64) {
    out[at..at + 8].copy_from_slice(&v.to_be_bytes());
}

/// Repeatable pseudo-random bytes.
pub struct Random(pub u64);

impl Random {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    pub fn bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| self.next() as u8).collect()
    }
}

/// Header flavour of a tar entry.
#[derive(Clone, Copy, PartialEq)]
pub enum Flavour {
    Gnu,
    Posix,
}

pub fn tar_entry(out: &mut Vec<u8>, flavour: Flavour, kind: u8, path: &str, data: &[u8]) {
    let mut h = [0; 512];
    let (prefix, name) = match flavour {
        Flavour::Posix => path.rsplit_once('/').unwrap_or(("", path)),
        Flavour::Gnu => ("", path),
    };
    h[..name.len()].copy_from_slice(name.as_bytes());
    h[345..345 + prefix.len()].copy_from_slice(prefix.as_bytes());
    h[124..136].copy_from_slice(format!("{:011o}\0", data.len()).as_bytes());
    h[156] = kind;
    let magic: &[u8] = match flavour {
        Flavour::Gnu => b"ustar  \0",
        Flavour::Posix => b"ustar\x0000",
    };
    h[257..265].copy_from_slice(magic);
    h[148..156].fill(b' ');
    let sum: u32 = h.iter().map(|&b| u32::from(b)).sum();
    h[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    out.extend(h);
    out.extend(data);
    out.resize(out.len().next_multiple_of(512), 0);
}

pub fn tar(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    for (path, data) in files {
        tar_entry(&mut out, Flavour::Gnu, b'0', path, data);
    }
    out.resize(out.len() + 1024, 0);
    out
}

/// Encrypts a package with a small plain section followed by a compressed one.
pub fn package(content: &[u8]) -> Vec<u8> {
    let mut random = Random(0x1234_5678_9abc_def1);
    let info = random.bytes(64);
    let packed = compress_to_vec_zlib(content, 6);
    let sections: [(Vec<u8>, bool); 2] = [(info, false), (packed, true)];

    const SLOTS: usize = 8; // Digest (2), HMAC key (4), cipher key, IV.
    let table_len = 32 + sections.len() * (48 + 16 * SLOTS);
    let header_len = 32 + 64 + table_len;
    let mut out = vec![0; header_len];
    out[..4].copy_from_slice(b"SCE\0");
    put32(&mut out, 4, 2);
    put32(&mut out, 8, 3); // Revision 0, type 3.
    put64(&mut out, 16, header_len as u64);
    put64(&mut out, 24, content.len() as u64);

    let mut table = vec![0; table_len];
    put32(&mut table, 12, sections.len() as u32);
    put32(&mut table, 16, (sections.len() * SLOTS) as u32);
    for (i, (mut data, compressed)) in sections.into_iter().enumerate() {
        let slot = i * SLOTS;
        let at = 32 + 48 * i;
        put64(&mut table, at, out.len() as u64);
        put64(&mut table, at + 8, data.len() as u64);
        let words = [i + 1, i, 2, slot, 3, slot + 6, slot + 7, 1 + usize::from(compressed)];
        for (n, word) in words.into_iter().enumerate() {
            put32(&mut table, at + 16 + 4 * n, word as u32);
        }
        let mac_key: [u8; 64] = random.bytes(64).try_into().unwrap();
        let key: [u8; 16] = random.bytes(16).try_into().unwrap();
        let iv: [u8; 16] = random.bytes(16).try_into().unwrap();
        let keys = 32 + 48 * 2 + 16 * slot;
        table[keys..keys + 20].copy_from_slice(&hmac(&mac_key, &data));
        table[keys + 32..keys + 96].copy_from_slice(&mac_key);
        table[keys + 96..keys + 112].copy_from_slice(&key);
        table[keys + 112..keys + 128].copy_from_slice(&iv);
        ctr(key, iv, &mut data);
        out.extend(data);
    }

    let key: [u8; 16] = random.bytes(16).try_into().unwrap();
    let iv: [u8; 16] = random.bytes(16).try_into().unwrap();
    ctr(key, iv, &mut table);
    out[96..header_len].copy_from_slice(&table);
    let mut previous = sce::PACKAGE_IV;
    let cipher = Aes256::new(&sce::PACKAGE_KEY.into());
    for (i, plain) in [key, [0; 16], iv, [0; 16]].into_iter().enumerate() {
        let mut block: Block<Aes256> = std::array::from_fn(|n| plain[n] ^ previous[n]).into();
        cipher.encrypt_block(&mut block);
        previous = block.into();
        out[32 + 16 * i..48 + 16 * i].copy_from_slice(&previous);
    }
    out
}

/// Builds an update file from `(id, content)` members.
pub fn update(members: &[(u64, &[u8])]) -> Vec<u8> {
    let signed_len = 48 + 64 * members.len();
    let mut out = vec![0; signed_len];
    out[..8].copy_from_slice(b"SCEUF\0\0\0");
    put64(&mut out, 8, 1);
    put64(&mut out, 16, 4242);
    put64(&mut out, 24, members.len() as u64);
    put64(&mut out, 32, signed_len as u64 + 32);
    put64(&mut out, 40, members.iter().map(|(_, data)| data.len() as u64).sum());
    let mut offset = signed_len as u64 + 32;
    for (i, (id, data)) in members.iter().enumerate() {
        let entry = 48 + 32 * i;
        put64(&mut out, entry, *id);
        put64(&mut out, entry + 8, offset);
        put64(&mut out, entry + 16, data.len() as u64);
        offset += data.len() as u64;
        let digest = 48 + 32 * (members.len() + i);
        put64(&mut out, digest, i as u64);
        out[digest + 8..digest + 28].copy_from_slice(&hmac(&pup::HMAC_KEY, data));
    }
    let digest = hmac(&pup::HMAC_KEY, &out);
    out.extend(digest);
    out.extend([0; 12]);
    for (_, data) in members {
        out.extend(*data);
    }
    out
}

/// Builds a resource archive image. Files are padded to 16 bytes with `0xEE`, which must never
/// show up in what is read back.
pub fn qrcf(files: &[(&str, &[u8])]) -> Vec<u8> {
    const STRINGS: &[u8] = b"qrc\0file-table\0file\0src\0id\0";
    const NONE: u32 = u32::MAX;
    let (mut tree, mut ids, mut data) = (Vec::new(), Vec::new(), Vec::new());
    let mut node = |words: &[u32]| {
        tree.extend(words.iter().flat_map(|w| w.to_be_bytes()));
        tree.len() as u32
    };
    let last = 56 + 60 * (files.len() as u32).saturating_sub(1);
    node(&[0, 0, NONE, NONE, NONE, 28, 28]);
    let mut at = node(&[4, 0, 0, NONE, NONE, 56, last]);
    for (i, (name, content)) in files.iter().enumerate() {
        let previous = if i == 0 { NONE } else { at - 60 };
        let next = if i + 1 == files.len() { NONE } else { at + 60 };
        let id = ids.len() as u32;
        ids.extend(at.to_be_bytes());
        ids.extend(name.as_bytes());
        ids.push(0);
        let place = (data.len() as u32, content.len() as u32);
        data.extend(*content);
        data.resize(data.len().next_multiple_of(16), 0xee);
        at = node(&[
            15, 2, 28, previous, next, NONE, NONE, //
            20, 6, place.0, place.1, //
            24, 7, id, 0,
        ]);
    }
    let mut out = vec![0; 64];
    out[..4].copy_from_slice(b"QRCF");
    put32(&mut out, 4, 0x110);
    let empty: &[u8] = &[];
    for (i, table) in [&tree[..], &ids, STRINGS, empty, empty, &data].into_iter().enumerate() {
        let start = out.len().next_multiple_of(16);
        out.resize(start, 0);
        put32(&mut out, 8 + 8 * i, start as u32);
        put32(&mut out, 12 + 8 * i, table.len() as u32);
        out.extend(table);
    }
    out
}

pub fn qrcc(image: &[u8]) -> Vec<u8> {
    let mut out = b"QRCC".to_vec();
    out.extend((image.len() as u32).to_be_bytes());
    out.extend(compress_to_vec_zlib(image, 6));
    out
}
