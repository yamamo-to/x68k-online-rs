//! D88 disk images, which store each sector with its own ID (disk_d88.c).
//! The image is kept in its file layout and indexed by sector offsets.

use super::Id;

pub const TRACKS: usize = 164;
const TABLE: usize = 0x20;
const HEADER: usize = TABLE + TRACKS * 4;
const SECTOR: usize = 16;
/// Upper bound for an image, also when software reformats tracks.
pub const MAX_SIZE: usize = 4 << 20;
const MAX_SECTORS: usize = 255;
const MAX_TRACK_BYTES: usize = 0x4000;

/// Flags of a sector, as reported to the controller.
pub const DELETED: u8 = 1;
pub const ID_CRC: u8 = 2;
pub const DATA_CRC: u8 = 4;
pub const NO_DATA: u8 = 8;

/// Offsets of the sector headers on each track.
pub type Index = Vec<Vec<usize>>;

fn le16(d: &[u8], at: usize) -> usize {
    u16::from_le_bytes([d[at], d[at + 1]]) as usize
}

fn le32(d: &[u8], at: usize) -> usize {
    u32::from_le_bytes([d[at], d[at + 1], d[at + 2], d[at + 3]]) as usize
}

/// Number of entries in the track table. Older images stop at 160.
fn table_len(d: &[u8]) -> usize {
    (0..160)
        .map(|t| le32(d, TABLE + t * 4))
        .filter(|&p| p != 0)
        .min()
        .filter(|&p| (0x2a0..HEADER).contains(&p))
        .map_or(TRACKS, |p| (p - TABLE) / 4)
}

/// Parses the track table. Returns the index and the length of this disk.
pub fn parse(d: &[u8]) -> Option<(Index, usize)> {
    if d.len() < 0x2a0 || !matches!(d[0x1a], 0 | 0x10) || !matches!(d[0x1b], 0 | 0x10 | 0x20 | 0x30)
    {
        return None;
    }
    let size = le32(d, 0x1c);
    if !(0x2a0..=MAX_SIZE).contains(&size) || size > d.len() {
        return None;
    }
    let d = &d[..size];
    let count = table_len(d);
    let start = TABLE + count * 4;
    if start > size {
        return None;
    }
    let mut index = vec![Vec::new(); TRACKS];
    for (t, track) in index.iter_mut().enumerate().take(count) {
        let mut at = le32(d, TABLE + t * 4);
        if at == 0 {
            continue;
        }
        if at < start || at + SECTOR > size {
            return None;
        }
        let n = le16(d, at + 4);
        if n > MAX_SECTORS {
            return None;
        }
        for _ in 0..n {
            if at + SECTOR > size || d[at + 3] > 7 {
                return None;
            }
            let end = at + SECTOR + le16(d, at + 14);
            if end > size {
                return None;
            }
            track.push(at);
            at = end;
        }
    }
    index.iter().any(|t| !t.is_empty()).then_some((index, size))
}

pub fn protected(d: &[u8]) -> bool {
    d[0x1a] != 0
}

pub fn id(d: &[u8], at: usize) -> Id {
    Id {
        c: d[at],
        h: d[at + 1],
        r: d[at + 2],
        n: d[at + 3],
    }
}

pub fn flags(d: &[u8], at: usize) -> u8 {
    let deleted = if d[at + 7] & 0x10 != 0 { DELETED } else { 0 };
    deleted
        | match d[at + 8] {
            0xa0 => ID_CRC,
            0xb0 => DATA_CRC,
            0xf0 => NO_DATA,
            _ => 0,
        }
}

pub fn body(d: &[u8], at: usize) -> std::ops::Range<usize> {
    at + SECTOR..at + SECTOR + le16(d, at + 14)
}

/// Copies a sector into `buf`, zeroing whatever the image does not hold.
pub fn read(d: &[u8], at: usize, buf: &mut [u8], want: usize) {
    let r = body(d, at);
    let n = r.len().min(buf.len());
    buf[..n].copy_from_slice(&d[r.start..r.start + n]);
    let want = want.min(buf.len());
    if n < want {
        buf[n..want].fill(0);
    }
}

/// Returns whether anything changed.
pub fn write(d: &mut [u8], at: usize, buf: &[u8], deleted: bool) -> bool {
    let r = body(d, at);
    let n = r.len().min(128 << d[at + 3]);
    let r = r.start..r.start + n;
    let mark = if deleted { 0x10 } else { 0 };
    if d[r.clone()] == buf[..n] && (d[at + 7] & 0x10 != 0) == deleted {
        return false;
    }
    d[r].copy_from_slice(&buf[..n]);
    d[at + 7] = mark;
    true
}

/// Replaces one track with freshly formatted sectors and repacks the image.
pub fn format(d: &[u8], index: &Index, trk: usize, ids: &[u8], fill: u8) -> Option<Vec<u8>> {
    let num = ids.len() / 4;
    let mut fresh = Vec::new();
    for s in ids.as_chunks::<4>().0 {
        if s[3] > 7 {
            return None;
        }
        let len = 128usize << s[3];
        if fresh.len() + len > MAX_TRACK_BYTES {
            return None;
        }
        fresh.extend_from_slice(s);
        fresh.extend((num as u16).to_le_bytes());
        fresh.extend([0; 8]);
        fresh.extend((len as u16).to_le_bytes());
        fresh.resize(fresh.len() + len, fill);
    }
    let mut out = d[..TABLE].to_vec();
    out.resize(HEADER, 0);
    for (t, track) in index.iter().enumerate() {
        let at = out.len() as u32;
        if t == trk {
            out.extend_from_slice(&fresh);
        } else {
            for &s in track {
                out.extend_from_slice(&d[s..body(d, s).end]);
            }
        }
        if out.len() > at as usize {
            out[TABLE + t * 4..TABLE + t * 4 + 4].copy_from_slice(&at.to_le_bytes());
        }
    }
    if out.len() > MAX_SIZE {
        return None;
    }
    let len = out.len() as u32;
    out[0x1c..0x20].copy_from_slice(&len.to_le_bytes());
    Some(out)
}
