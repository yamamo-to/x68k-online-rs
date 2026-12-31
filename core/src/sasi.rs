//! SASI hard disk interface (sasi.c). Up to 16 drives: controller ID 0-7, unit 0-1.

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

/// Controller IDs 0-7, each with units 0 and 1. Slot n is ID n/2, unit n%2.
pub const SLOTS: usize = 16;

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
    pub disks: [Option<HardDisk>; SLOTS],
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
    /// Selected controller ID. Kept out of the old single-disk save layout.
    #[serde(skip)]
    device: u8,
    /// Data bytes moved since the host last looked.
    #[serde(skip)]
    pub moved: u32,
}

/// What a save state keeps of one attached drive.
#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct Saved {
    id: u64,
    sasi: Sasi,
    #[serde(with = "crate::state::bytes")]
    changes: Vec<u8>,
}

/// What a save state keeps when more than slot 0 is attached.
#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct SavedMany {
    device: u8,
    sasi: Sasi,
    drives: Vec<SavedDrive>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct SavedDrive {
    slot: u8,
    id: u64,
    #[serde(with = "crate::state::bytes")]
    changes: Vec<u8>,
}

impl Sasi {
    pub fn reset(&mut self) {
        *self = Self {
            disks: std::mem::take(&mut self.disks),
            ..Self::default()
        };
    }

    pub fn any(&self) -> bool {
        self.disks.iter().any(Option::is_some)
    }

    /// Slot 0 only, the layout of the older single-disk save.
    pub fn only_first(&self) -> bool {
        self.disks[0].is_some() && self.disks[1..].iter().all(Option::is_none)
    }

    fn slot(&self) -> usize {
        self.device as usize * 2 + self.unit as usize
    }

    fn disk(&self) -> Option<&HardDisk> {
        self.disks.get(self.slot()).and_then(Option::as_ref)
    }

    fn disk_mut(&mut self) -> Option<&mut HardDisk> {
        let slot = self.slot();
        self.disks.get_mut(slot).and_then(Option::as_mut)
    }

    pub fn data_ready(&self) -> bool {
        matches!(
            self.phase,
            Phase::Command | Phase::Read | Phase::Write | Phase::Sense
        )
    }

    fn snapshot(&self) -> Sasi {
        Self {
            cmd: self.cmd,
            sense: self.sense,
            buf: self.buf.clone(),
            phase: self.phase,
            ptr: self.ptr,
            block: self.block,
            left: self.left,
            unit: self.unit,
            status: self.status,
            error: self.error,
            ..Self::default()
        }
    }

    pub(crate) fn save(&self) -> Option<Saved> {
        if !self.only_first() {
            return None;
        }
        let d = self.disks[0].as_ref()?;
        Some(Saved {
            id: d.id,
            sasi: self.snapshot(),
            changes: encode(&d.changes()),
        })
    }

    pub(crate) fn save_many(&self) -> Option<SavedMany> {
        if !self.any() || self.only_first() {
            return None;
        }
        Some(SavedMany {
            device: self.device,
            sasi: self.snapshot(),
            drives: self
                .disks
                .iter()
                .enumerate()
                .filter_map(|(slot, d)| {
                    let d = d.as_ref()?;
                    Some(SavedDrive {
                        slot: slot as u8,
                        id: d.id,
                        changes: encode(&d.changes()),
                    })
                })
                .collect(),
        })
    }

    fn phase_ok(c: &Sasi, len: usize) -> bool {
        match c.phase {
            Phase::Command => c.ptr < 6,
            Phase::Sense => c.ptr < 4,
            Phase::Params => c.ptr < 10,
            Phase::Read | Phase::Write => {
                (c.ptr as usize) < BLOCK
                    && c.buf.len() == BLOCK
                    && c.left > 0
                    && (c.block as u64 + c.left as u64) * BLOCK as u64 <= len as u64
            }
            _ => true,
        }
    }

    /// Checks that a saved drive belongs to the attached one.
    pub(crate) fn accepts(&self, s: &Saved) -> Option<Changes> {
        let d = self.disks[0].as_ref().filter(|d| d.id == s.id)?;
        if !self.only_first() || !Self::phase_ok(&s.sasi, d.data.len()) {
            return None;
        }
        decode(&s.changes, d.data.len())
    }

    pub(crate) fn same_disk(&self, s: &Saved) -> bool {
        self.only_first() && self.disks[0].as_ref().is_some_and(|d| d.id == s.id)
    }

    pub(crate) fn restore(&mut self, s: Saved, changes: &Changes) {
        let mut disks = std::mem::take(&mut self.disks);
        if let Some(d) = &mut disks[0] {
            d.set_changes(changes, true);
        }
        *self = Self {
            disks,
            device: 0,
            ..s.sasi
        };
    }

    pub(crate) fn accepts_many(&self, s: &SavedMany) -> Option<Vec<(usize, Changes)>> {
        if s.device >= 8 || s.drives.len() != self.disks.iter().flatten().count() {
            return None;
        }
        let mut out = Vec::new();
        let mut seen = [false; SLOTS];
        for drive in &s.drives {
            let slot = drive.slot as usize;
            if slot >= SLOTS || seen[slot] {
                return None;
            }
            let d = self.disks[slot].as_ref().filter(|d| d.id == drive.id)?;
            seen[slot] = true;
            let changes = decode(&drive.changes, d.data.len())?;
            out.push((slot, changes));
        }
        let selected = s.device as usize * 2 + (s.sasi.unit as usize & 1);
        let len = self.disks.get(selected).and_then(Option::as_ref).map_or(0, |d| d.data.len());
        if matches!(s.sasi.phase, Phase::Read | Phase::Write) && len == 0 {
            return None;
        }
        if !Self::phase_ok(&s.sasi, len.max(BLOCK)) {
            return None;
        }
        Some(out)
    }

    pub(crate) fn same_many(&self, s: &SavedMany) -> bool {
        if self.only_first() || s.drives.len() != self.disks.iter().flatten().count() {
            return false;
        }
        s.drives.iter().all(|drive| {
            self.disks
                .get(drive.slot as usize)
                .and_then(Option::as_ref)
                .is_some_and(|d| d.id == drive.id)
        })
    }

    pub(crate) fn restore_many(&mut self, s: SavedMany, changes: &[(usize, Changes)]) {
        let mut disks = std::mem::take(&mut self.disks);
        for (slot, c) in changes {
            if let Some(d) = &mut disks[*slot] {
                d.set_changes(c, true);
            }
        }
        *self = Self {
            disks,
            device: s.device,
            ..s.sasi
        };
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
        let slot = self.slot();
        let mut data = [0; BLOCK];
        data.copy_from_slice(&self.disks[slot].as_ref().unwrap().data[at..at + BLOCK]);
        self.buf.clear();
        self.buf.extend_from_slice(&data);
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
        let Some(size) = self.disk().map(|d| (d.data.len() / BLOCK) as u32) else {
            // Drive parameters still have to be taken off the bus.
            if c[0] == 0xc2 {
                self.phase = Phase::Params;
            } else {
                self.fail(0x7f, irq);
            }
            return;
        };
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
                let d = self.disk_mut().unwrap();
                for b in addr..(addr + 33).min(size) {
                    d.write(b, &[0; BLOCK]);
                }
                self.finish(irq);
            }
            0x04 => {
                let d = self.disk_mut().unwrap();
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
        if !self.any() {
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
        if !self.any() {
            return;
        }
        match (adr, self.phase) {
            (0xe96007, Phase::Free) if v != 0 => {
                let id = v.trailing_zeros() as u8;
                let base = id as usize * 2;
                if id < 8 && (self.disks[base].is_some() || self.disks[base + 1].is_some()) {
                    self.device = id;
                    self.phase = Phase::Select;
                    self.ptr = 0;
                }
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
                    let block = self.block;
                    let buf = self.buf.clone();
                    self.disk_mut().unwrap().write(block, &buf);
                    self.next_block(irq);
                }
            }
            (0xe96001, Phase::Params) => {
                self.ptr += 1;
                if self.ptr == 10 {
                    if self.disk().is_none() {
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
