//! External SCSI board (CZ-6BS1). The board ROM writes the SCSI call number
//! to `$e9f800`. The MB89352 SPC sits at `$ea0001-$ea001f`. Disk images are
//! raw HDS files. IDs 0-6 hold disks; ID 7 is the host.

use crate::sasi::{Changes, CHUNK};
use std::collections::BTreeSet;

/// Highest accepted image, matching the usual HDS limit.
pub const MAX_SIZE: usize = 900 << 20;
/// IDs that can hold a disk.
pub const IDS: usize = 7;
/// Size of a blank disk offered for FORMAT.
pub const BLANK_SIZE: usize = 40 << 20;

const MAGIC: &[u8; 8] = b"X68SCSI1";

/// Whether `len` can be the size of an HDS image.
pub fn is_supported(len: usize) -> bool {
    (1 << 20..=MAX_SIZE).contains(&len) && len.is_multiple_of(256)
}

/// An unformatted disk, to be prepared with FORMAT.
pub fn blank_disk() -> Vec<u8> {
    vec![0; BLANK_SIZE]
}

fn fingerprint(data: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325 ^ data.len() as u64;
    for w in data.chunks_exact(8) {
        h = (h ^ u64::from_le_bytes(w.try_into().unwrap())).wrapping_mul(0x100_0000_01b3);
        h ^= h >> 29;
    }
    h
}

fn block_size(data: &[u8]) -> usize {
    if data.starts_with(MAGIC) {
        let bs = u16::from_be_bytes([data[8], data[9]]) as usize;
        if matches!(bs, 256 | 512 | 1024) {
            return bs;
        }
        return 1024;
    }
    if data.len().is_multiple_of(512) {
        512
    } else {
        256
    }
}

fn range(len: usize, chunk: u32) -> std::ops::Range<usize> {
    let at = chunk as usize * CHUNK;
    at..(at + CHUNK).min(len)
}

/// One attached SCSI disk.
pub struct Disk {
    base: Vec<u8>,
    id: u64,
    pub data: Vec<u8>,
    pub block: usize,
    changed: BTreeSet<u32>,
    pending: BTreeSet<u32>,
}

impl Disk {
    pub fn new(image: Vec<u8>) -> Option<Self> {
        is_supported(image.len()).then(|| Self {
            block: block_size(&image),
            id: fingerprint(&image),
            data: image.clone(),
            base: image,
            changed: BTreeSet::new(),
            pending: BTreeSet::new(),
        })
    }

    pub fn read(&self, lba: u32, n: u32, size: usize) -> Option<Vec<u8>> {
        let at = lba as usize * size;
        let len = n as usize * size;
        self.data.get(at..at + len).map(|s| s.to_vec())
    }

    pub fn format(&mut self) {
        self.data.fill(0);
        self.changed = (0..self.data.len().div_ceil(CHUNK) as u32).collect();
        self.pending = self.changed.clone();
        self.block = block_size(&self.data);
    }

    pub fn write(&mut self, lba: u32, bytes: &[u8], size: usize) -> bool {
        let at = lba as usize * size;
        let Some(dst) = self.data.get_mut(at..at + bytes.len()) else {
            return false;
        };
        if dst != bytes {
            dst.copy_from_slice(bytes);
            let first = (at / CHUNK) as u32;
            let last = ((at + bytes.len() - 1) / CHUNK) as u32;
            for i in first..=last {
                self.changed.insert(i);
                self.pending.insert(i);
            }
        }
        true
    }

    fn chunk(&self, i: u32) -> (u32, Vec<u8>) {
        (i, self.data[range(self.data.len(), i)].to_vec())
    }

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

    pub fn take_pending(&mut self) -> Changes {
        std::mem::take(&mut self.pending)
            .into_iter()
            .map(|i| self.chunk(i))
            .collect()
    }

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
        self.block = block_size(&self.data);
        if notify {
            self.pending.extend(touched);
        }
    }
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub struct Scsi {
    #[serde(skip)]
    pub disks: [Option<Disk>; IDS],
    /// Data bytes moved since the host last looked.
    #[serde(skip)]
    pub moved: u32,
    /// Data bytes moved since reset. For tests.
    #[serde(skip)]
    pub transferred: u32,
    #[serde(skip)]
    iocs: Option<u8>,
    #[serde(skip)]
    action: Option<u8>,
    /// Install after the board ROM returns, so restored registers stay intact.
    #[serde(skip)]
    pub install: bool,
    /// How many times the board ROM asked to boot. For tests.
    #[serde(skip)]
    pub boot_calls: u32,
    #[serde(skip)]
    spc: Spc,
}

/// Phases the target presents on the SCSI bus.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Phase {
    #[default]
    Free,
    Command,
    DataIn,
    DataOut,
    Status,
    MessageIn,
    MessageOut,
}

/// MB89352 protocol controller, plus one disk target.
struct Spc {
    bdid: u8,
    sctl: u8,
    scmd: u8,
    ints: u8,
    pctl: u8,
    sdgc: u8,
    temp: u8,
    tch: u8,
    tcm: u8,
    tcl: u8,
    phase: Phase,
    target: u8,
    connected: bool,
    busy: bool,
    atn: bool,
    ack: bool,
    req: bool,
    xfer: bool,
    /// Bytes still expected by the current hardware transfer.
    left: u32,
    cmd: Vec<u8>,
    data: Vec<u8>,
    data_at: usize,
    status: u8,
    message: u8,
    sense: [u8; 18],
    writing: bool,
}

impl Default for Spc {
    fn default() -> Self {
        Self {
            bdid: 0,
            sctl: 0x80,
            scmd: 0,
            ints: 0,
            pctl: 0,
            sdgc: 0,
            temp: 0,
            tch: 0,
            tcm: 0,
            tcl: 0,
            phase: Phase::Free,
            target: 0,
            connected: false,
            busy: false,
            atn: false,
            ack: false,
            req: false,
            xfer: false,
            left: 0,
            cmd: Vec::new(),
            data: Vec::new(),
            data_at: 0,
            status: 0,
            message: 0,
            sense: [0; 18],
            writing: false,
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct Saved {
    drives: Vec<SavedDrive>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct SavedDrive {
    id: u8,
    fingerprint: u64,
    #[serde(with = "crate::state::bytes")]
    changes: Vec<u8>,
}

impl Scsi {
    pub fn reset(&mut self) {
        *self = Self {
            disks: std::mem::take(&mut self.disks),
            ..Self::default()
        };
    }

    pub fn any(&self) -> bool {
        self.disks.iter().any(Option::is_some)
    }

    pub fn note_write(&mut self, adr: u32, v: u8) {
        match adr {
            0xe9f800 => self.iocs = Some(v),
            0xe9f802 if v == 1 => {
                self.action = Some(1);
                self.boot_calls += 1;
            }
            0xe9f802 if v == 2 => self.install = true,
            _ => {}
        }
    }

    pub fn take_iocs(&mut self) -> Option<u8> {
        self.iocs.take()
    }

    pub fn take_action(&mut self) -> Option<u8> {
        self.action.take()
    }

    pub(crate) fn save(&self) -> Option<Saved> {
        self.any().then(|| Saved {
            drives: self
                .disks
                .iter()
                .enumerate()
                .filter_map(|(id, d)| {
                    let d = d.as_ref()?;
                    Some(SavedDrive {
                        id: id as u8,
                        fingerprint: d.id,
                        changes: crate::sasi::encode(&d.changes()),
                    })
                })
                .collect(),
        })
    }

    pub(crate) fn same(&self, s: &Saved) -> bool {
        s.drives.len() == self.disks.iter().flatten().count()
            && s.drives.iter().all(|d| {
                self.disks
                    .get(d.id as usize)
                    .and_then(Option::as_ref)
                    .is_some_and(|disk| disk.id == d.fingerprint)
            })
    }

    pub(crate) fn accepts(&self, s: &Saved) -> Option<Vec<(usize, Changes)>> {
        if !self.same(s) {
            return None;
        }
        let mut seen = [false; IDS];
        let mut out = Vec::new();
        for d in &s.drives {
            let id = d.id as usize;
            if id >= IDS || seen[id] {
                return None;
            }
            let disk = self.disks[id].as_ref()?;
            seen[id] = true;
            out.push((id, crate::sasi::decode(&d.changes, disk.data.len())?));
        }
        Some(out)
    }

    pub(crate) fn restore(&mut self, changes: &[(usize, Changes)]) {
        for (id, c) in changes {
            if let Some(d) = &mut self.disks[*id] {
                d.set_changes(c, true);
            }
        }
        self.iocs = None;
        self.action = None;
        self.install = false;
        self.spc = Spc::default();
    }

    /// True when the external board should raise its interrupt.
    pub fn irq_pending(&self) -> bool {
        self.spc.ints != 0 && self.spc.sctl & 1 != 0 && self.spc.sctl & 0x80 == 0
    }

    /// Read an SPC register. `adr` is the odd bus address.
    pub fn spc_read(&mut self, adr: u32) -> u8 {
        match adr & 0x1f {
            0x01 => 1 << (self.spc.bdid & 7),
            0x03 => self.spc.sctl,
            0x05 => self.spc.scmd,
            0x09 => self.spc.ints,
            0x0b => self.psns(),
            0x0d => self.ssts(),
            0x0f => 0,
            0x11 => self.spc.pctl,
            0x13 => self.spc.tcl & 0x0f,
            0x15 => self.dreg_read(),
            0x17 => self.spc.temp,
            0x19 => self.spc.tch,
            0x1b => self.spc.tcm,
            0x1d => self.spc.tcl,
            _ => 0xff,
        }
    }

    /// Write an SPC register. `adr` is the odd bus address.
    pub fn spc_write(&mut self, adr: u32, v: u8) {
        match adr & 0x1f {
            0x01 => self.spc.bdid = v & 7,
            0x03 => {
                self.spc.sctl = v;
                if v & 0x80 != 0 {
                    let id = self.spc.bdid;
                    self.spc = Spc::default();
                    self.spc.bdid = id;
                    self.spc.sctl = v;
                } else if v & 0x40 != 0 {
                    self.spc.xfer = false;
                    self.spc.busy = false;
                    self.spc.left = 0;
                }
            }
            0x05 => self.command(v),
            0x09 => self.spc.ints &= !v,
            0x0b => self.spc.sdgc = v,
            0x11 => self.spc.pctl = v,
            0x15 => self.dreg_write(v),
            0x17 => self.spc.temp = v,
            0x19 => self.spc.tch = v,
            0x1b => self.spc.tcm = v,
            0x1d => self.spc.tcl = v,
            _ => {}
        }
    }

    fn count(&self) -> u32 {
        (u32::from(self.spc.tch) << 16) | (u32::from(self.spc.tcm) << 8) | u32::from(self.spc.tcl)
    }

    fn set_count(&mut self, n: u32) {
        self.spc.tch = (n >> 16) as u8;
        self.spc.tcm = (n >> 8) as u8;
        self.spc.tcl = n as u8;
    }

    fn psns(&self) -> u8 {
        if !self.spc.connected {
            return 0;
        }
        let mut v = 0x08; // BSY
        if self.spc.req {
            v |= 0x80;
        }
        if self.spc.ack {
            v |= 0x40;
        }
        if self.spc.atn {
            v |= 0x20;
        }
        v | match self.spc.phase {
            Phase::DataIn => 0x01,
            Phase::Command => 0x02,
            Phase::Status => 0x03,
            Phase::MessageOut => 0x06,
            Phase::MessageIn => 0x07,
            _ => 0,
        }
    }

    fn ssts(&self) -> u8 {
        let mut v = 0;
        if self.spc.connected {
            v |= 0x80;
        }
        if self.spc.busy {
            v |= 0x20;
        }
        if self.spc.xfer || (self.spc.connected && self.spc.req) {
            v |= 0x10;
        }
        if self.count() == 0 {
            v |= 0x04;
        }
        // One waiting byte leaves the FIFO neither empty nor full.
        if !(self.spc.xfer && self.input_phase() && self.byte_ready()) {
            v |= 0x01;
        }
        v
    }

    fn input_phase(&self) -> bool {
        matches!(
            self.spc.phase,
            Phase::DataIn | Phase::Status | Phase::MessageIn
        )
    }

    fn phase_len(&self) -> usize {
        match self.spc.phase {
            Phase::Command => self.cmd_need(),
            Phase::DataIn | Phase::DataOut => self.spc.data.len(),
            Phase::Status | Phase::MessageIn | Phase::MessageOut => 1,
            Phase::Free => 0,
        }
    }

    fn cmd_need(&self) -> usize {
        match self.spc.cmd.first().map(|op| op >> 5) {
            Some(1 | 2) => 10,
            Some(5) => 12,
            Some(_) => 6,
            None => 1,
        }
    }

    fn byte_ready(&self) -> bool {
        self.spc.req && self.input_phase() && self.spc.data_at < self.phase_len()
    }

    fn current_byte(&self) -> u8 {
        match self.spc.phase {
            Phase::DataIn => self.spc.data.get(self.spc.data_at).copied().unwrap_or(0),
            Phase::Status => self.spc.status,
            Phase::MessageIn => self.spc.message,
            _ => 0,
        }
    }

    fn dreg_read(&mut self) -> u8 {
        if !(self.spc.xfer && self.input_phase()) {
            return 0;
        }
        let v = self.current_byte();
        self.take_byte(v);
        v
    }

    fn dreg_write(&mut self, v: u8) {
        if self.spc.xfer && !self.input_phase() {
            self.take_byte(v);
        }
    }

    fn take_byte(&mut self, v: u8) {
        if !self.spc.req {
            return;
        }
        match self.spc.phase {
            Phase::Command => self.spc.cmd.push(v),
            Phase::DataOut => {
                if let Some(slot) = self.spc.data.get_mut(self.spc.data_at) {
                    *slot = v;
                }
            }
            Phase::MessageOut => self.spc.message = v,
            Phase::DataIn | Phase::Status | Phase::MessageIn => {}
            Phase::Free => return,
        }
        self.spc.data_at += 1;
        if self.spc.xfer && self.spc.left != 0 {
            self.spc.left -= 1;
            self.set_count(self.spc.left);
        }
        if matches!(self.spc.phase, Phase::DataIn | Phase::DataOut) {
            self.moved = self.moved.saturating_add(1);
            self.transferred = self.transferred.saturating_add(1);
        }
        self.spc.req = false;
        if self.spc.data_at >= self.phase_len() {
            self.finish_phase();
        } else if self.spc.xfer && self.spc.left == 0 {
            self.spc.xfer = false;
            self.spc.busy = false;
            self.spc.ints |= 0x10;
        }
        // Manual transfers keep REQ low until ACK is released.
        if !self.spc.ack {
            self.present();
        }
    }

    fn present(&mut self) {
        if self.spc.phase == Phase::Free || self.spc.ack {
            self.spc.req = false;
            return;
        }
        self.spc.req = true;
        if self.input_phase() {
            self.spc.temp = self.current_byte();
        }
    }

    fn finish_phase(&mut self) {
        self.spc.data_at = 0;
        match self.spc.phase {
            Phase::MessageOut => {
                self.spc.atn = false;
                self.spc.phase = Phase::Command;
                self.spc.cmd.clear();
            }
            Phase::Command => {
                if self.spc.cmd.len() >= self.cmd_need() {
                    self.execute();
                }
            }
            Phase::DataIn | Phase::DataOut => {
                if self.spc.writing {
                    self.commit_write();
                }
                self.spc.phase = Phase::Status;
                self.spc.temp = self.spc.status;
            }
            Phase::Status => {
                self.spc.phase = Phase::MessageIn;
                self.spc.message = 0;
                self.spc.temp = 0;
            }
            Phase::MessageIn => self.release(),
            Phase::Free => {}
        }
        if self.spc.xfer {
            if self.spc.left == 0 {
                self.spc.xfer = false;
                self.spc.busy = false;
                self.spc.ints |= 0x10;
            } else if self.phase_bits() != self.spc.pctl & 7 {
                self.spc.xfer = false;
                self.spc.busy = false;
                self.spc.ints |= 0x08;
            }
        } else {
            self.spc.busy = false;
        }
        if !self.spc.ack {
            self.present();
        }
    }

    fn phase_bits(&self) -> u8 {
        match self.spc.phase {
            Phase::DataIn => 1,
            Phase::Command => 2,
            Phase::Status => 3,
            Phase::MessageOut => 6,
            Phase::MessageIn => 7,
            _ => 0,
        }
    }

    fn release(&mut self) {
        self.spc.connected = false;
        self.spc.phase = Phase::Free;
        self.spc.req = false;
        self.spc.busy = false;
        self.spc.xfer = false;
        self.spc.ack = false;
        if self.spc.pctl & 0x80 != 0 {
            self.spc.ints |= 0x20;
        }
    }

    fn command(&mut self, v: u8) {
        self.spc.scmd = v;
        if v & 0x10 != 0 {
            self.release();
            self.spc.ints |= 0x01;
            return;
        }
        if self.spc.sctl & 0x80 != 0 {
            return;
        }
        match v & 0xe0 {
            0x00 => self.release(),
            0x20 => self.select(),
            0x40 => self.spc.atn = false,
            0x60 => self.spc.atn = true,
            0x80 => self.start_xfer(),
            0xc0 => self.reset_ack(),
            0xe0 => self.set_ack(),
            _ => {}
        }
    }

    fn select(&mut self) {
        self.spc.busy = true;
        let own = 1 << (self.spc.bdid & 7);
        let bits = self.spc.temp & !own;
        let id = bits.trailing_zeros();
        let present = id < IDS as u32 && self.disks[id as usize].is_some() && bits == 1 << id;
        // Some software writes only the target bit.
        let id = if present {
            id
        } else {
            let only = self.spc.temp.trailing_zeros();
            if only < IDS as u32 && self.disks[only as usize].is_some() && self.spc.temp == 1 << only {
                only
            } else {
                self.spc.busy = false;
                self.spc.ints |= 0x04;
                return;
            }
        };
        self.spc.target = id as u8;
        self.spc.connected = true;
        self.spc.busy = false;
        self.spc.cmd.clear();
        self.spc.data.clear();
        self.spc.data_at = 0;
        self.spc.writing = false;
        self.spc.phase = if self.spc.atn {
            Phase::MessageOut
        } else {
            Phase::Command
        };
        self.spc.ints |= 0x10;
        self.present();
    }

    fn start_xfer(&mut self) {
        if !self.spc.connected {
            self.spc.ints |= 0x08;
            return;
        }
        if self.phase_bits() != self.spc.pctl & 7 {
            self.spc.ints |= 0x08;
            return;
        }
        self.spc.left = self.count();
        self.spc.xfer = true;
        self.spc.busy = true;
        self.present();
        if self.spc.left == 0 {
            self.spc.xfer = false;
            self.spc.busy = false;
            self.spc.ints |= 0x10;
        }
    }

    fn set_ack(&mut self) {
        self.spc.ack = true;
        if self.spc.connected && self.spc.req && !self.spc.xfer {
            let v = if self.input_phase() {
                self.current_byte()
            } else {
                self.spc.temp
            };
            self.take_byte(v);
        }
    }

    fn reset_ack(&mut self) {
        self.spc.ack = false;
        if self.spc.connected && !self.spc.xfer {
            self.present();
        }
    }

    fn execute(&mut self) {
        let cmd = self.spc.cmd.clone();
        let op = cmd[0];
        let id = self.spc.target as usize;
        self.spc.writing = false;
        self.spc.status = 0;
        self.spc.data.clear();
        let Some(disk) = self.disks.get(id).and_then(Option::as_ref) else {
            self.fail(0x02, 0x04);
            return;
        };
        let block = disk.block.max(1);
        let blocks = (disk.data.len() / block) as u32;
        match op {
            0x00 | 0x01 => {}
            0x03 => {
                let n = cmd.get(4).copied().unwrap_or(0) as usize;
                let n = if n == 0 { 4 } else { n }.min(self.spc.sense.len());
                self.spc.data = self.spc.sense[..n].to_vec();
                self.spc.sense = [0; 18];
                self.spc.sense[0] = 0x70;
            }
            0x08 | 0x0a | 0x28 | 0x2a => {
                let (lba, n) = if op < 0x20 {
                    let lba = (u32::from(cmd[1] & 0x1f) << 16)
                        | (u32::from(cmd[2]) << 8)
                        | u32::from(cmd[3]);
                    let n = if cmd[4] == 0 { 256 } else { u32::from(cmd[4]) };
                    (lba, n)
                } else {
                    let lba = u32::from_be_bytes(cmd[2..6].try_into().unwrap());
                    let n = u32::from(u16::from_be_bytes(cmd[7..9].try_into().unwrap()));
                    (lba, n)
                };
                let bytes = n as usize * block;
                if n == 0 {
                    // READ(10)/WRITE(10) with length 0 transfers nothing.
                } else if lba.checked_add(n).is_none_or(|end| end > blocks) || bytes > 16 << 20 {
                    self.fail(0x05, 0x21);
                    return;
                } else if op == 0x08 || op == 0x28 {
                    self.spc.data = disk.read(lba, n, block).unwrap_or_default();
                } else {
                    self.spc.data = vec![0; bytes];
                    self.spc.writing = true;
                    self.spc.cmd = cmd;
                }
            }
            0x12 => {
                let lun = cmd.get(1).copied().unwrap_or(0) >> 5;
                let n = cmd.get(4).copied().unwrap_or(0) as usize;
                let mut inq = vec![0u8; 36];
                if lun != 0 {
                    inq[0] = 0x7f;
                } else {
                    inq[2] = 0x02;
                    inq[3] = 0x02;
                    inq[4] = 31;
                    inq[8..16].copy_from_slice(b"X68K    ");
                    inq[16..32].copy_from_slice(b"SCSI DISK IMAGE ");
                }
                inq.truncate(if n == 0 { 36 } else { n.min(36) });
                self.spc.data = inq;
            }
            0x1a => {
                let n = cmd.get(4).copied().unwrap_or(0) as usize;
                let mut mode = vec![0u8; 12];
                mode[0] = 11;
                mode[3] = 8;
                mode[5..8].copy_from_slice(&blocks.to_be_bytes()[1..]);
                mode[9..12].copy_from_slice(&(block as u32).to_be_bytes()[1..]);
                mode.truncate(if n == 0 { 12 } else { n.min(12) });
                self.spc.data = mode;
            }
            0x25 => {
                let mut cap = [0u8; 8];
                cap[..4].copy_from_slice(&blocks.saturating_sub(1).to_be_bytes());
                cap[4..].copy_from_slice(&(block as u32).to_be_bytes());
                self.spc.data = cap.to_vec();
            }
            _ => {
                self.fail(0x05, 0x20);
                return;
            }
        }
        self.spc.data_at = 0;
        if self.spc.data.is_empty() {
            self.spc.phase = Phase::Status;
            self.spc.temp = self.spc.status;
        } else if self.spc.writing {
            self.spc.phase = Phase::DataOut;
        } else {
            self.spc.phase = Phase::DataIn;
            self.spc.temp = self.current_byte();
        }
    }

    fn commit_write(&mut self) {
        let cmd = self.spc.cmd.clone();
        if cmd.len() < 6 {
            return;
        }
        let id = self.spc.target as usize;
        let Some(disk) = self.disks.get_mut(id).and_then(Option::as_mut) else {
            return;
        };
        let block = disk.block.max(1);
        let lba = if cmd[0] < 0x20 {
            (u32::from(cmd[1] & 0x1f) << 16) | (u32::from(cmd[2]) << 8) | u32::from(cmd[3])
        } else if cmd.len() >= 6 {
            u32::from_be_bytes(cmd[2..6].try_into().unwrap())
        } else {
            return;
        };
        let data = std::mem::take(&mut self.spc.data);
        disk.write(lba, &data, block);
        self.spc.writing = false;
    }

    fn fail(&mut self, key: u8, asc: u8) {
        self.spc.sense = [0; 18];
        self.spc.sense[0] = 0x70;
        self.spc.sense[2] = key;
        self.spc.sense[7] = 10;
        self.spc.sense[12] = asc;
        self.spc.status = 0x02;
        self.spc.data.clear();
        self.spc.phase = Phase::Status;
        self.spc.temp = 0x02;
    }
}

/// Driver bytes Human68k should load from a prepared SCSI disk, or none.
pub(crate) fn driver_image(disk: &Disk) -> Option<Vec<u8>> {
    let data = &disk.data;
    if data.len() < 0x8000 || !data.starts_with(MAGIC) || &data[0x800..0x804] != b"X68K" {
        return None;
    }
    let mut units = 0u8;
    let mut first = data.len();
    for i in 0..8 {
        let at = 0x810 + i * 16;
        let length = u32::from_be_bytes(data[at + 12..at + 16].try_into().ok()?);
        if length == 0 || data[at + 8] == 1 {
            continue;
        }
        let start = u32::from_be_bytes(data[at + 8..at + 12].try_into().ok()?) & 0x00ff_ffff;
        let off = start as usize * 1024;
        if off < 0x0c00 || off > data.len() {
            continue;
        }
        first = first.min(off);
        units += 1;
    }
    if units == 0 || first <= 0x0c00 + 24 {
        return None;
    }
    let mut driver = data[0x0c00..first].to_vec();
    if driver[..4] != [0xff, 0xff, 0xff, 0xff] {
        return None;
    }
    let strat = u32::from_be_bytes(driver[6..10].try_into().ok()?) as usize;
    let intr = u32::from_be_bytes(driver[10..14].try_into().ok()?) as usize;
    if !(24..driver.len()).contains(&strat) || !(24..driver.len()).contains(&intr) {
        return None;
    }
    driver[22] = units;
    Some(driver)
}

/// Board image at `$ea0000`. SPC registers are served separately. The header matches
/// CZ-6BS1: boot handles at `$ea0020`, init at `$ea0040`, `SCSIEX` at `$ea0044`.
/// Init installs IOCS `$f5`; the handler writes the call number to `$e9f800`.
/// Init also records SRAM `$ed006f='V'` and `$ed0070`: ID 7 plus bit 3, which
/// selects this external board. The installer calls init and writes 2 to
/// `$e9f802`. The boot routine writes 1.
pub const ROM: [u8; 0x102] = [
    0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
    0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
    0x00, 0xea, 0x00, 0xf8, 0x00, 0xea, 0x00, 0xf8, 0x00, 0xea, 0x00, 0xf8, 0x00, 0xea, 0x00, 0xf8,
    0x00, 0xea, 0x00, 0xf8, 0x00, 0xea, 0x00, 0xf8, 0x00, 0xea, 0x00, 0xf8, 0x00, 0xea, 0x00, 0xf8,
    0x00, 0xea, 0x00, 0x60, 0x53, 0x43, 0x53, 0x49, 0x45, 0x58, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x20, 0x3c, 0x00, 0x00, 0x00, 0x80, 0x22, 0x3c, 0x00, 0x00, 0x01, 0xf5, 0x43, 0xfa, 0x00, 0x34,
    0x4e, 0x4f, 0x13, 0xfc, 0x00, 0x31, 0x00, 0xe8, 0xe0, 0x0d, 0x0c, 0x39, 0x00, 0x56, 0x00, 0xed,
    0x00, 0x6f, 0x67, 0x16, 0x13, 0xfc, 0x00, 0x56, 0x00, 0xed, 0x00, 0x6f, 0x13, 0xfc, 0x00, 0x0f,
    0x00, 0xed, 0x00, 0x70, 0x42, 0x39, 0x00, 0xed, 0x00, 0x71, 0x42, 0x39, 0x00, 0xe8, 0xe0, 0x0d,
    0x4e, 0x75, 0x13, 0xc1, 0x00, 0xe9, 0xf8, 0x00, 0x4e, 0x75, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x48, 0xe7, 0xff, 0xfe, 0x4e, 0xb9, 0x00, 0xea, 0x00, 0x60, 0x13, 0xfc, 0x00, 0x02, 0x00, 0xe9,
    0xf8, 0x02, 0x4c, 0xdf, 0x7f, 0xff, 0x4e, 0x75, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x4e, 0x75, 0x00, 0x00, 0x53, 0x43, 0x53, 0x49, 0x00, 0xea, 0x00, 0xb0, 0x00, 0xea, 0x00, 0xa2,
    0x48, 0x75, 0x6d, 0x61, 0x6e, 0x36, 0x38, 0x6b, 0x13, 0xfc, 0x00, 0x01, 0x00, 0xe9, 0xf8, 0x02,
    0x4e, 0x75,
];
