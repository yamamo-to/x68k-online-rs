//! SASI hard disk interface (sasi.c). One drive is attached as unit 0.

use crate::irq::Irq;
use std::collections::BTreeSet;

const BLOCK: usize = 256;
/// Granularity of the changes kept against the original image.
pub const CHUNK: usize = 16 << 10;
/// Largest accepted image. SASI drives for the X68000 hold up to 40 MB.
pub const MAX_SIZE: usize = 64 << 20;
/// Bytes moved per time slice at normal pace, about 300 KB/s.
/// px68k moves one, which is no faster than a floppy drive.
pub const BYTES: u32 = 6;
/// Bytes moved per time slice with fast loading.
pub const FAST_BYTES: u32 = 64;

/// Whether `len` can be the size of an HDF image.
pub fn is_supported(len: usize) -> bool {
    (1 << 20..=MAX_SIZE).contains(&len) && len.is_multiple_of(BLOCK)
}

/// Size of a 40 MB drive.
pub const BLANK_SIZE: usize = 0x2793000;

/// An unformatted 40 MB drive, to be prepared with FORMAT.X.
pub fn blank_disk() -> Vec<u8> {
    vec![0; BLANK_SIZE]
}

/// Identifies an original image.
fn fingerprint(data: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325 ^ data.len() as u64;
    for w in data.chunks_exact(8) {
        h = (h ^ u64::from_le_bytes(w.try_into().unwrap())).wrapping_mul(0x100_0000_01b3);
        h ^= h >> 29;
    }
    h
}

fn range(len: usize, chunk: u32) -> std::ops::Range<usize> {
    let at = chunk as usize * CHUNK;
    at..(at + CHUNK).min(len)
}

pub struct HardDisk {
    base: Vec<u8>,
    id: u64,
    pub data: Vec<u8>,
    /// Chunks that may differ from `base`.
    changed: BTreeSet<u32>,
    /// Chunks written since the host last looked.
    pending: BTreeSet<u32>,
}

/// Chunks that differ from an original image, as (index, contents).
pub type Changes = Vec<(u32, Vec<u8>)>;

/// Encodes changes as records of a 4-byte index followed by the chunk.
pub fn encode(changes: &Changes) -> Vec<u8> {
    let mut out = Vec::new();
    for (i, c) in changes {
        out.extend(i.to_le_bytes());
        out.extend(c);
    }
    out
}

/// Decodes `encode`d changes for an image of `len` bytes.
pub fn decode(mut b: &[u8], len: usize) -> Option<Changes> {
    let mut out = Vec::new();
    while !b.is_empty() {
        let (i, rest) = b.split_first_chunk::<4>()?;
        let i = u32::from_le_bytes(*i);
        if i as usize >= len.div_ceil(CHUNK) {
            return None;
        }
        let (c, rest) = rest.split_at_checked(range(len, i).len())?;
        out.push((i, c.to_vec()));
        b = rest;
    }
    Some(out)
}

impl HardDisk {
    pub fn new(image: Vec<u8>) -> Option<Self> {
        is_supported(image.len()).then(|| Self {
            id: fingerprint(&image),
            data: image.clone(),
            base: image,
            changed: BTreeSet::new(),
            pending: BTreeSet::new(),
        })
    }

    fn write(&mut self, block: u32, bytes: &[u8]) {
        let at = block as usize * BLOCK;
        let dst = &mut self.data[at..at + BLOCK];
        if dst != bytes {
            dst.copy_from_slice(bytes);
            let i = (at / CHUNK) as u32;
            self.changed.insert(i);
            self.pending.insert(i);
        }
    }

    fn chunk(&self, i: u32) -> (u32, Vec<u8>) {
        (i, self.data[range(self.data.len(), i)].to_vec())
    }

    /// Everything that differs from the original image.
    pub fn changes(&self) -> Changes {
        let len = self.data.len();
        self.changed
            .iter()
            .filter(|&&i| self.data[range(len, i)] != self.base[range(len, i)])
            .map(|&i| self.chunk(i))
            .collect()
    }

    pub fn is_dirty(&self) -> bool {
        !self.pending.is_empty()
    }

    /// Chunks written since the last call.
    pub fn take_pending(&mut self) -> Changes {
        std::mem::take(&mut self.pending)
            .into_iter()
            .map(|i| self.chunk(i))
            .collect()
    }

    /// Makes the contents equal to the original plus `changes`.
    /// `notify` reports the affected chunks to the host.
    pub fn set_changes(&mut self, changes: &Changes, notify: bool) {
        let len = self.data.len();
        let mut touched = std::mem::take(&mut self.changed);
        for &i in &touched {
            self.data[range(len, i)].copy_from_slice(&self.base[range(len, i)]);
        }
        for (i, c) in changes {
            if (*i as usize) < len.div_ceil(CHUNK) && c.len() == range(len, *i).len() {
                self.data[range(len, *i)].copy_from_slice(c);
                self.changed.insert(*i);
                touched.insert(*i);
            }
        }
        if notify {
            self.pending.extend(touched);
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
enum Phase {
    #[default]
    Free,
    Select,
    Command,
    Read,
    Write,
    Sense,
    Params,
    Status,
    Message,
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub struct Sasi {
    #[serde(skip)]
    pub disk: Option<HardDisk>,
    phase: Phase,
    cmd: [u8; 6],
    ptr: u16,
    block: u32,
    left: u32,
    unit: u8,
    status: u8,
    error: u8,
    sense: [u8; 4],
    #[serde(with = "crate::state::bytes")]
    buf: Vec<u8>,
    /// Data bytes moved since the host last looked.
    #[serde(skip)]
    pub moved: u32,
}

/// What a save state keeps of the drive.
#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct Saved {
    id: u64,
    sasi: Sasi,
    #[serde(with = "crate::state::bytes")]
    changes: Vec<u8>,
}

impl Sasi {
    pub fn reset(&mut self) {
        *self = Self {
            disk: self.disk.take(),
            ..Self::default()
        };
    }

    pub fn data_ready(&self) -> bool {
        matches!(
            self.phase,
            Phase::Command | Phase::Read | Phase::Write | Phase::Sense
        )
    }

    pub(crate) fn save(&self) -> Option<Saved> {
        let d = self.disk.as_ref()?;
        Some(Saved {
            id: d.id,
            sasi: Self {
                disk: None,
                cmd: self.cmd,
                sense: self.sense,
                buf: self.buf.clone(),
                ..*self
            },
            changes: encode(&d.changes()),
        })
    }

    /// Checks that a saved drive belongs to the attached one.
    pub(crate) fn accepts(&self, s: &Saved) -> Option<Changes> {
        let d = self.disk.as_ref().filter(|d| d.id == s.id)?;
        let c = &s.sasi;
        let ok = match c.phase {
            Phase::Command => c.ptr < 6,
            Phase::Sense => c.ptr < 4,
            Phase::Params => c.ptr < 10,
            Phase::Read | Phase::Write => {
                (c.ptr as usize) < BLOCK
                    && c.buf.len() == BLOCK
                    && c.left > 0
                    && (c.block as u64 + c.left as u64) * BLOCK as u64 <= d.data.len() as u64
            }
            _ => true,
        };
        if ok {
            decode(&s.changes, d.data.len())
        } else {
            None
        }
    }

    pub(crate) fn same_disk(&self, s: &Saved) -> bool {
        self.disk.as_ref().is_some_and(|d| d.id == s.id)
    }

    pub(crate) fn restore(&mut self, s: Saved, changes: &Changes) {
        let mut d = self.disk.take();
        if let Some(d) = &mut d {
            d.set_changes(changes, true);
        }
        *self = Self { disk: d, ..s.sasi };
    }

    fn finish(&mut self, irq: &mut Irq) {
        self.phase = Phase::Status;
        irq.hdd_int();
    }

    fn fail(&mut self, code: u8, irq: &mut Irq) {
        self.error = code;
        self.status = 2;
        self.finish(irq);
    }

    fn load(&mut self) {
        let at = self.block as usize * BLOCK;
        let d = self.disk.as_ref().unwrap();
        self.buf.clear();
        self.buf.extend_from_slice(&d.data[at..at + BLOCK]);
    }

    fn command(&mut self, irq: &mut Irq) {
        let c = self.cmd;
        self.unit = (c[1] >> 5) & 1;
        self.ptr = 0;
        self.status = 0;
        let addr = ((c[1] as u32 & 0x1f) << 16) | (c[2] as u32) << 8 | c[3] as u32;
        if c[0] == 0x03 {
            let s = self.block.to_be_bytes();
            self.sense = [self.error, (self.unit << 5) | (s[1] & 0x1f), s[2], s[3]];
            self.error = 0;
            self.phase = Phase::Sense;
            return;
        }
        if self.unit != 0 {
            // Drive parameters still have to be taken off the bus.
            if c[0] == 0xc2 {
                self.phase = Phase::Params;
            } else {
                self.fail(0x7f, irq);
            }
            return;
        }
        let size = (self.disk.as_ref().unwrap().data.len() / BLOCK) as u32;
        match c[0] {
            0x00 => self.finish(irq),
            0x01 => {
                self.block = 0;
                self.finish(irq);
            }
            0x0b => {
                self.block = addr;
                self.finish(irq);
            }
            0x08 | 0x0a => {
                self.block = addr;
                self.left = if c[4] == 0 { 256 } else { c[4] as u32 };
                if addr + self.left > size {
                    return self.fail(0x0f, irq);
                }
                self.load();
                self.phase = if c[0] == 0x08 {
                    Phase::Read
                } else {
                    Phase::Write
                };
            }
            0xc2 => self.phase = Phase::Params,
            0x06 => {
                // Format one track of 33 blocks.
                let d = self.disk.as_mut().unwrap();
                for b in addr..(addr + 33).min(size) {
                    d.write(b, &[0; BLOCK]);
                }
                self.finish(irq);
            }
            0x04 => {
                let d = self.disk.as_mut().unwrap();
                for b in 0..size {
                    d.write(b, &[0; BLOCK]);
                }
                self.finish(irq);
            }
            _ => self.finish(irq),
        }
    }

    fn next_block(&mut self, irq: &mut Irq) {
        self.ptr = 0;
        self.left -= 1;
        if self.left == 0 {
            self.finish(irq);
        } else {
            self.block += 1;
            if self.phase == Phase::Read {
                self.load();
            }
        }
    }

    pub fn read(&mut self, adr: u32, irq: &mut Irq) -> u8 {
        if self.disk.is_none() {
            return 0;
        }
        match adr {
            0xe96003 => match self.phase {
                Phase::Free => 0,
                Phase::Select => 0x02,
                Phase::Command => 0x0b,
                Phase::Write | Phase::Params => 0x03,
                Phase::Read | Phase::Sense => 0x07,
                Phase::Status => 0x0f,
                Phase::Message => 0x1f,
            },
            0xe96001 => match self.phase {
                Phase::Read => {
                    let v = self.buf[self.ptr as usize];
                    self.ptr += 1;
                    self.moved = self.moved.saturating_add(1);
                    if self.ptr as usize == BLOCK {
                        self.next_block(irq);
                    }
                    v
                }
                Phase::Sense => {
                    let v = self.sense[self.ptr as usize];
                    self.ptr += 1;
                    if self.ptr == 4 {
                        self.finish(irq);
                    }
                    v
                }
                Phase::Status => {
                    self.phase = Phase::Message;
                    self.status
                }
                Phase::Message => {
                    self.phase = Phase::Free;
                    0
                }
                _ => 0,
            },
            _ => 0,
        }
    }

    pub fn write(&mut self, adr: u32, v: u8, irq: &mut Irq) {
        if self.disk.is_none() {
            return;
        }
        match (adr, self.phase) {
            (0xe96007, Phase::Free) if v & 1 != 0 => {
                self.phase = Phase::Select;
                self.ptr = 0;
            }
            (0xe96003, Phase::Select) => self.phase = Phase::Command,
            (0xe96005, _) => self.reset(),
            (0xe96001, Phase::Command) => {
                self.cmd[self.ptr as usize] = v;
                self.ptr += 1;
                if self.ptr == 6 {
                    self.command(irq);
                }
            }
            (0xe96001, Phase::Write) => {
                self.buf[self.ptr as usize] = v;
                self.ptr += 1;
                self.moved = self.moved.saturating_add(1);
                if self.ptr as usize == BLOCK {
                    self.disk.as_mut().unwrap().write(self.block, &self.buf);
                    self.next_block(irq);
                }
            }
            (0xe96001, Phase::Params) => {
                self.ptr += 1;
                if self.ptr == 10 {
                    if self.unit != 0 {
                        self.fail(0x7f, irq);
                    } else {
                        self.finish(irq);
                    }
                }
            }
            _ => {}
        }
    }
}
