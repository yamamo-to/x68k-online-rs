//! uPD72065 floppy controller, drives and XDF/DIM/D88 images
//! (fdc.c, fdd.c, disk_xdf.c, disk_dim.c).

#[path = "d88.rs"]
mod d88;

use crate::irq::Irq;

pub const XDF_SIZE: usize = 1_261_568;
pub const RAW_2HC_SIZE: usize = 1_228_800;
/// Frames between inserting a disk and the drive reporting ready.
pub const INSERT_DELAY: u8 = 3;

const CMD_TABLE: [u8; 32] = [
    0, 0, 8, 2, 1, 8, 8, 1, 0, 8, 1, 0, 8, 5, 0, 2, 0, 8, 0, 0, 0, 0, 0, 0, 0, 8, 0, 0, 0, 8, 0, 0,
];
const DAT_TABLE: [u8; 32] = [
    0, 0, 7, 0, 1, 7, 7, 0, 2, 7, 7, 0, 7, 7, 0, 0, 0, 7, 0, 0, 1, 0, 0, 0, 0, 7, 0, 0, 0, 7, 0, 0,
];

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub struct Id {
    pub c: u8,
    pub h: u8,
    pub r: u8,
    pub n: u8,
}

const DIM_HEADER: usize = 256;
const DIM_TRACKS: usize = 170;

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
enum Format {
    Hd,
    Hs,
    Hc,
    Hde,
    Hq,
    /// Layout given per sector by a D88 image.
    D88,
}

impl Format {
    fn from_dim(t: u8) -> Option<Self> {
        match t {
            0 => Some(Self::Hd),
            1 => Some(Self::Hs),
            2 => Some(Self::Hc),
            3 => Some(Self::Hde),
            9 => Some(Self::Hq),
            _ => None,
        }
    }

    /// (sectors per track, size code)
    fn layout(self) -> (usize, u8) {
        match self {
            Self::Hd | Self::D88 => (8, 3),
            Self::Hs | Self::Hde => (9, 3),
            Self::Hc => (15, 2),
            Self::Hq => (18, 2),
        }
    }

    fn sector_size(self) -> usize {
        128 << self.layout().1
    }

    fn track_size(self) -> usize {
        self.layout().0 * self.sector_size()
    }
}

/// Recognizes a DIM image by its signature or by a consistent header.
fn dim_format(data: &[u8]) -> Option<Format> {
    if data.len() < DIM_HEADER || data.len() == XDF_SIZE {
        return None;
    }
    let f = Format::from_dim(data[0])?;
    let flags = &data[1..=DIM_TRACKS];
    let count = flags.iter().filter(|&&b| b != 0).count();
    let exact = count > 0
        && flags.iter().all(|&b| b <= 1)
        && data.len() == DIM_HEADER + count * f.track_size();
    (exact || &data[0xab..0xb6] == b"DIFC HEADER").then_some(f)
}

/// Whether `data` looks like an XDF, raw 2HC, DIM or D88 image.
pub fn is_supported(data: &[u8]) -> bool {
    data.len() == XDF_SIZE
        || data.len() == RAW_2HC_SIZE
        || d88::parse(data).is_some()
        || dim_format(data).is_some_and(|f| dim_complete(data, f))
}

/// An empty, formatted 2HD data disk for Human68k.
pub fn blank_disk() -> Vec<u8> {
    let mut d = vec![0; XDF_SIZE];
    // Branch over the parameter block: 1024 bytes per sector, one sector per
    // cluster, one reserved sector, two FATs of two sectors, 192 root
    // entries, 1232 sectors, media 0xfe, 8 sectors per track, 2 heads.
    let head = [
        0x60, 0x3c, 0x90, b'X', b'6', b'8', b'I', b'P', b'L', b'3', b'0', 0x00, 0x04, 0x01, 0x01,
        0x00, 0x02, 0xc0, 0x00, 0xd0, 0x04, 0xfe, 0x02, 0x00, 0x08, 0x00, 0x02, 0x00,
    ];
    d[..head.len()].copy_from_slice(&head);
    d[0x2b..0x3e].copy_from_slice(b"           FAT12   ");
    // Boot code for a disk without a system:
    // lea msg(pc),a1 ; moveq #$21,d0 ; trap #15        (print)
    // moveq #0,d0 ; trap #15                           (wait for a key)
    // moveq #-$72,d0 ; trap #15                        (boot device)
    // move.w d0,d1 ; lsl.w #8,d1 ; move.b #$70,d1
    // moveq #$4f,d0 ; trap #15                         (eject)
    // moveq #-2,d0 ; trap #15                          (restart)
    let code: [u16; 15] = [
        0x43fa, 0x001e, 0x7021, 0x4e4f, 0x7000, 0x4e4f, 0x708e, 0x4e4f, 0x3200, 0xe149, 0x123c,
        0x0070, 0x704f, 0x4e4f, 0x70fe,
    ];
    let mut at = 0x3e;
    for w in code.into_iter().chain([0x4e4f]) {
        d[at..at + 2].copy_from_slice(&w.to_be_bytes());
        at += 2;
    }
    let msg = b"\r\nThis is a data disk. Press any key to eject it.\r\n";
    d[at..at + msg.len()].copy_from_slice(msg);
    for fat in [0x400, 0xc00] {
        d[fat..fat + 3].copy_from_slice(&[0xfe, 0xff, 0xff]);
    }
    d
}

fn dim_complete(data: &[u8], f: Format) -> bool {
    let count = data[1..=DIM_TRACKS].iter().filter(|&&b| b != 0).count();
    data.len() >= DIM_HEADER + count * f.track_size()
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Disk {
    #[serde(with = "crate::state::bytes")]
    pub image: Vec<u8>,
    pub readonly: bool,
    format: Format,
    /// Usable tracks of a DIM image. `None` for XDF.
    dim_tracks: Option<Vec<bool>>,
    dim_header: Vec<u8>,
    /// Set when software changes the contents.
    pub dirty: bool,
    delay: u8,
    track: usize,
    cur: usize,
    /// Sector offsets of a D88 image, rebuilt from `image` on restore.
    #[serde(skip)]
    d88: d88::Index,
}

impl Disk {
    fn load(data: &[u8], readonly: bool) -> Option<Self> {
        let mut d = Disk {
            image: Vec::new(),
            readonly,
            format: Format::Hd,
            dim_tracks: None,
            dim_header: Vec::new(),
            dirty: false,
            delay: INSERT_DELAY,
            track: 0,
            cur: 0,
            d88: Vec::new(),
        };
        if data.len() == RAW_2HC_SIZE {
            d.format = Format::Hc;
            d.image = data.to_vec();
            return Some(d);
        }
        if data.len() != XDF_SIZE
            && let Some((index, size)) = d88::parse(data)
        {
            d.image = data[..size].to_vec();
            d.readonly |= d88::protected(data);
            d.format = Format::D88;
            d.d88 = index;
            return Some(d);
        }
        let Some(f) = dim_format(data) else {
            d.image = vec![0xe5; XDF_SIZE];
            let n = data.len().min(XDF_SIZE);
            d.image[..n].copy_from_slice(&data[..n]);
            return Some(d);
        };
        if !dim_complete(data, f) {
            return None;
        }
        let size = f.track_size();
        let limit = match (data[0xff] != 0, f) {
            (true, _) => DIM_TRACKS,
            (_, Format::Hd) => 154,
            _ => 160,
        };
        d.format = f;
        d.image = vec![0xe5; DIM_TRACKS * size];
        let mut tracks = vec![false; DIM_TRACKS];
        let mut src = data[DIM_HEADER..].chunks_exact(size);
        for t in 0..DIM_TRACKS {
            if data[1 + t] != 0 {
                d.image[t * size..(t + 1) * size].copy_from_slice(src.next()?);
                tracks[t] = t < limit;
            }
        }
        d.dim_tracks = Some(tracks);
        d.dim_header = data[..DIM_HEADER].to_vec();
        Some(d)
    }

    /// The contents in the same file format the disk was loaded from.
    pub fn export(&self) -> Vec<u8> {
        if self.dim_tracks.is_none() {
            return self.image.clone();
        }
        let size = self.format.track_size();
        let mut out = self.dim_header.clone();
        for (t, track) in self.image.chunks_exact(size).enumerate() {
            if self.dim_header[1 + t] != 0 {
                out.extend_from_slice(track);
            }
        }
        out
    }

    fn restore(&mut self) -> bool {
        if self.format == Format::D88 {
            let Some((index, size)) = d88::parse(&self.image) else {
                return false;
            };
            self.d88 = index;
            return size == self.image.len()
                && self.dim_tracks.is_none()
                && self.track < d88::TRACKS
                && self.cur < self.d88[self.track].len().max(1);
        }
        let tracks = match &self.dim_tracks {
            Some(t) if t.len() == DIM_TRACKS && self.dim_header.len() == DIM_HEADER => DIM_TRACKS,
            None if self.format == Format::Hd => 154,
            None if self.format == Format::Hc => 160,
            _ => return false,
        };
        self.image.len() == tracks * self.format.track_size()
            && self.track < tracks
            && self.cur < self.format.layout().0
    }

    fn is_d88(&self) -> bool {
        self.format == Format::D88
    }

    fn usable(&self) -> bool {
        if self.is_d88() {
            return !self.d88[self.track].is_empty();
        }
        self.dim_tracks.as_ref().is_none_or(|t| t[self.track])
    }

    fn id(&self) -> Id {
        if self.is_d88() {
            return d88::id(&self.image, self.d88[self.track][self.cur]);
        }
        let mut id = Id {
            c: (self.track >> 1) as u8,
            h: (self.track & 1) as u8,
            r: self.cur as u8 + 1,
            n: self.format.layout().1,
        };
        if self.track != 0 || self.cur != 0 {
            match self.format {
                Format::Hs => id.r += 9,
                Format::Hde => id.h += 0x80,
                _ => {}
            }
        }
        id
    }

    fn advance(&mut self, from: usize) {
        let count = if self.is_d88() {
            self.d88[self.track].len()
        } else {
            self.format.layout().0
        };
        self.cur = (from + 1) % count;
    }

    fn seek(&mut self, trk: usize) -> bool {
        let max = if self.is_d88() {
            d88::TRACKS
        } else if self.dim_tracks.is_some() {
            DIM_TRACKS
        } else {
            154
        };
        if trk >= max {
            return false;
        }
        if self.track != trk {
            self.cur = 0;
        }
        self.track = trk;
        true
    }

    fn pos(&self, sector: usize) -> std::ops::Range<usize> {
        let size = self.format.sector_size();
        let at = self.track * self.format.track_size() + sector * size;
        at..at + size
    }

    /// Returns the zero-based sector index on the current track.
    fn sector(&self, id: Id) -> Option<usize> {
        if self.is_d88() {
            return self.d88[self.track]
                .iter()
                .position(|&at| d88::id(&self.image, at) == id);
        }
        let (mut h, mut r) = (id.h, id.r);
        match self.format {
            Format::Hs if r > 9 => r -= 9,
            Format::Hde => h &= 1,
            _ => {}
        }
        let (count, n) = self.format.layout();
        let trk = ((id.c as usize) << 1) + h as usize;
        let ok = trk == self.track && self.usable() && h <= 1 && id.n == n;
        (ok && (1..=count).contains(&(r as usize))).then(|| r as usize - 1)
    }

    /// Flags recorded for a sector of a D88 image.
    fn flags(&self, sector: usize) -> u8 {
        if self.is_d88() {
            d88::flags(&self.image, self.d88[self.track][sector])
        } else {
            0
        }
    }

    fn load_sector(&mut self, sector: usize, want: usize, buf: &mut [u8]) -> u8 {
        if self.is_d88() {
            d88::read(&self.image, self.d88[self.track][sector], buf, want);
        } else {
            let r = self.pos(sector);
            buf[..r.len()].copy_from_slice(&self.image[r]);
        }
        let flags = self.flags(sector);
        self.advance(sector);
        flags
    }
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub struct Fdd {
    pub drives: [Option<Disk>; 4],
    /// The last disk taken out of each drive, kept until the host reads it.
    #[serde(skip)]
    pub ejected: [Option<Disk>; 4],
}

impl Fdd {
    pub fn insert(&mut self, drive: usize, data: &[u8], readonly: bool, irq: &mut Irq) -> bool {
        if drive > 3 {
            return false;
        }
        let Some(disk) = Disk::load(data, readonly) else {
            return false;
        };
        self.eject(drive, irq);
        self.drives[drive] = Some(disk);
        true
    }

    pub fn eject(&mut self, drive: usize, irq: &mut Irq) {
        if drive < 4
            && let Some(disk) = self.drives[drive].take()
        {
            self.ejected[drive] = Some(disk);
            irq.fdd_int();
        }
    }

    /// Called once per frame.
    pub fn tick(&mut self, irq: &mut Irq) {
        for d in self.drives.iter_mut().flatten() {
            if d.delay > 0 {
                d.delay -= 1;
                if d.delay == 0 {
                    irq.fdd_int();
                }
            }
        }
    }

    fn get(&mut self, drv: i32) -> Option<&mut Disk> {
        self.drives.get_mut(usize::try_from(drv).ok()?)?.as_mut()
    }

    fn peek(&self, drv: i32) -> Option<&Disk> {
        self.drives.get(usize::try_from(drv).ok()?)?.as_ref()
    }

    pub fn is_ready(&self, drv: i32) -> bool {
        self.peek(drv).is_some_and(|d| d.delay == 0)
    }

    fn is_readonly(&self, drv: i32) -> bool {
        self.peek(drv).is_some_and(|d| d.readonly)
    }

    fn seek(&mut self, drv: i32, trk: usize) -> bool {
        self.get(drv).is_some_and(|d| d.seek(trk))
    }

    /// D88 writes to an unformatted track fail at once, as in px68k.
    fn blank_d88(&self, drv: i32) -> bool {
        self.peek(drv).is_some_and(|d| d.is_d88() && !d.usable())
    }

    fn current_id(&self, drv: i32) -> Id {
        self.peek(drv)
            .filter(|d| d.usable())
            .map_or(Id::default(), Disk::id)
    }

    fn read_id(&mut self, drv: i32) -> Option<(Id, u8)> {
        let d = self.get(drv).filter(|d| d.usable())?;
        let (id, flags) = (d.id(), d.flags(d.cur));
        d.advance(d.cur);
        Some((id, flags))
    }

    /// Returns the flags of the sector read.
    fn read(&mut self, drv: i32, id: Id, buf: &mut [u8]) -> Option<u8> {
        let d = self.get(drv)?;
        let s = d.sector(id)?;
        Some(d.load_sector(s, 128 << id.n.min(8), buf))
    }

    fn read_diag(&mut self, drv: i32, want: usize, buf: &mut [u8]) -> Option<(Id, u8)> {
        let d = self.get(drv).filter(|d| d.usable())?;
        let id = d.id();
        Some((id, d.load_sector(d.cur, want, buf)))
    }

    fn write(&mut self, drv: i32, id: Id, buf: &[u8], deleted: bool) -> bool {
        let Some(d) = self.get(drv) else { return false };
        let Some(s) = d.sector(id) else {
            return false;
        };
        if d.is_d88() {
            d.dirty |= d88::write(&mut d.image, d.d88[d.track][s], buf, deleted);
        } else {
            let r = d.pos(s);
            let src = &buf[..r.len()];
            if d.image[r.clone()] != *src {
                d.image[r].copy_from_slice(src);
                d.dirty = true;
            }
        }
        d.advance(s);
        true
    }

    fn write_id(&mut self, drv: i32, trk: usize, buf: &[u8], num: u8) -> bool {
        let Some(d) = self.get(drv) else { return false };
        let end = (num as usize) << 2;
        if d.is_d88() {
            if trk >= d88::TRACKS || num == 0 {
                return false;
            }
            let Some(image) = d88::format(&d.image, &d.d88, trk, &buf[..end], buf[end]) else {
                return false;
            };
            let Some((index, _)) = d88::parse(&image) else {
                return false;
            };
            d.dirty |= image != d.image;
            (d.image, d.d88, d.track, d.cur) = (image, index, trk, 0);
            return true;
        }
        if d.dim_tracks.is_some() || trk > 153 || num != 8 {
            return false;
        }
        let ok = buf[..32].chunks(4).all(|b| {
            ((b[0] as usize) << 1) + b[1] as usize == trk && (1..=8).contains(&b[2]) && b[3] == 3
        });
        if ok {
            d.track = trk;
        }
        ok
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Fdc {
    pub fdd: Fdd,
    cmd: u8,
    cyl: u8,
    drv: i32,
    pub force_ready: bool,
    ctrl: u8,
    wexec: bool,
    rdptr: usize,
    wrptr: usize,
    rdnum: u8,
    wrnum: u8,
    bufnum: usize,
    st: [u8; 3],
    rsp: [u8; 10],
    prm: [u8; 10],
    data: Vec<u8>,
    scan: Vec<u8>,
}

fn sector_len(n: u8, dtl: u8) -> usize {
    if n == 0 {
        dtl as usize
    } else {
        (128usize << n.min(8)).min(0x8000)
    }
}

impl Default for Fdc {
    fn default() -> Self {
        Self {
            fdd: Fdd::default(),
            cmd: 0,
            cyl: 0,
            drv: 0,
            force_ready: false,
            ctrl: 0,
            wexec: false,
            rdptr: 0,
            wrptr: 0,
            rdnum: 0,
            wrnum: 0,
            bufnum: 0,
            st: [0x80, 0, 0],
            rsp: [0; 10],
            prm: [0; 10],
            data: vec![0; 0x8000],
            scan: vec![0; 0x8000],
        }
    }
}

impl Fdc {
    pub(crate) fn restore(&mut self) -> bool {
        let ptrs = if self.bufnum != 0 {
            self.bufnum <= 0x8000 && self.rdptr < self.bufnum && self.wrptr < self.bufnum
        } else {
            self.rdptr + self.rdnum as usize <= 10 && self.wrptr + self.wrnum as usize <= 10
        };
        ptrs && self.cmd < 32
            && self.wrptr < 0x8000
            && self.data.len() == 0x8000
            && self.scan.len() == 0x8000
            && self.fdd.drives.iter_mut().flatten().all(Disk::restore)
    }

    pub fn reset(&mut self) {
        let fdd = std::mem::take(&mut self.fdd);
        *self = Self {
            fdd,
            ..Self::default()
        };
    }

    /// Whether an ordinary sector transfer is in progress. Diagnostic reads,
    /// which copy protection tends to use, are left out.
    pub fn plain_transfer(&self) -> bool {
        self.bufnum != 0 && matches!(self.cmd, 5 | 6)
    }

    pub fn data_ready(&self) -> bool {
        self.bufnum != 0
    }

    /// Asserts Terminal Count (DMAC ch0 DONE), ending an active multi-sector transfer.
    pub fn tc(&mut self, irq: &mut Irq) {
        if self.bufnum != 0 {
            self.end_phase(irq);
        }
    }

    fn ready(&self) -> bool {
        self.fdd.is_ready(self.drv) || self.force_ready
    }

    fn track(&self) -> usize {
        ((self.cyl as usize) << 1) + ((self.prm[1] >> 2) & 1) as usize
    }

    fn prm_id(&self) -> Id {
        Id {
            c: self.prm[2],
            h: self.prm[3],
            r: self.prm[4],
            n: self.prm[5],
        }
    }

    fn set_rsp(&mut self, id: Id) {
        self.rsp[..7]
            .copy_from_slice(&[self.st[0], self.st[1], self.st[2], id.c, id.h, id.r, id.n]);
        self.st[0] = 0x80;
    }

    fn end_phase(&mut self, irq: &mut Irq) {
        self.set_rsp(self.fdd.current_id(self.drv));
        self.bufnum = 0;
        self.rdptr = 0;
        self.wexec = false;
        irq.fdc_int();
    }

    fn no_data(&mut self) {
        self.st[0] |= 0x40;
        self.st[1] |= 0x04;
    }

    fn mark_errors(&mut self, flags: u8) {
        if flags & (d88::ID_CRC | d88::DATA_CRC) != 0 {
            self.st[1] |= 0x20;
        }
        if flags & d88::DATA_CRC != 0 {
            self.st[2] |= 0x20;
        }
        if flags & d88::NO_DATA != 0 {
            self.st[2] |= 0x01;
        }
    }

    /// Records the outcome of a read. Returns whether data follows.
    fn read_done(&mut self, flags: Option<u8>) -> bool {
        let Some(flags) = flags else {
            self.no_data();
            return false;
        };
        if (flags & d88::DELETED != 0) != (self.cmd == 12) {
            self.st[2] |= 0x40;
        }
        if flags & !d88::DELETED != 0 {
            self.st[0] |= 0x40;
            self.mark_errors(flags);
        }
        true
    }

    fn exec(&mut self, irq: &mut Irq) {
        let us = self.prm[1] & 7;
        let (drv, trk, id) = (self.drv, self.track(), self.prm_id());
        match self.cmd {
            2 | 5 | 6 | 9 | 12 | 13 | 17 | 25 | 29 => {
                self.st[0] = us;
                if matches!(self.cmd, 5 | 9 | 13) && self.fdd.is_readonly(drv) {
                    self.st[0] |= 0x40;
                    self.st[1] |= 0x02;
                } else if !self.ready() {
                    self.st[0] |= 0x48;
                } else if self.cmd == 13 {
                    self.bufnum = (self.prm[3] as usize) << 2;
                    self.wexec = true;
                } else if !self.fdd.seek(drv, trk)
                    || (matches!(self.cmd, 5 | 9) && self.fdd.blank_d88(drv))
                {
                    self.no_data();
                } else {
                    let len = sector_len(id.n, self.prm[8]);
                    match self.cmd {
                        2 => match self.fdd.read_diag(drv, len, &mut self.data) {
                            Some((got, flags)) => {
                                self.bufnum = len;
                                if got != id {
                                    self.st[1] |= 0x24;
                                }
                                if flags & d88::DELETED != 0 {
                                    self.st[2] |= 0x40;
                                }
                                self.mark_errors(flags);
                            }
                            None => self.no_data(),
                        },
                        5 | 9 => {
                            self.bufnum = len;
                            self.wexec = true;
                        }
                        6 | 12 => {
                            let flags = self.fdd.read(drv, id, &mut self.data);
                            if self.read_done(flags) {
                                self.bufnum = len;
                            }
                        }
                        _ => {
                            let flags = self.fdd.read(drv, id, &mut self.scan);
                            if self.read_done(flags) {
                                self.bufnum = len;
                                self.wexec = true;
                            }
                        }
                    }
                }
                if self.st[0] & 0x40 != 0 {
                    self.end_phase(irq);
                }
            }
            4 => {
                self.rsp[0] = us;
                if self.cyl == 0 {
                    self.rsp[0] |= 0x10;
                }
                if self.ready() {
                    self.rsp[0] |= 0x20;
                }
                if self.fdd.is_readonly(drv) {
                    self.rsp[0] |= 0x40;
                }
            }
            7 => {
                self.st[0] = us;
                self.cyl = 0;
                self.st[0] |= if !self.ready() {
                    0x48
                } else if (0..2).contains(&drv) {
                    0x20
                } else {
                    0x50
                };
                irq.fdc_int();
            }
            8 => {
                self.rsp[0] = self.st[0];
                self.rsp[1] = self.cyl;
                if self.st[0] == 0x80 {
                    self.rdnum = 1;
                }
                self.st[0] = 0x80;
                irq.fdc_clear();
            }
            10 => {
                self.st[0] = us;
                let mut got = Id::default();
                if !self.ready() {
                    self.st[0] |= 0x48;
                } else if let Some((id, flags)) = self
                    .fdd
                    .seek(drv, trk)
                    .then(|| self.fdd.read_id(drv))
                    .flatten()
                {
                    got = id;
                    if flags & d88::DELETED != 0 {
                        self.st[2] |= 0x40;
                    }
                } else {
                    self.no_data();
                }
                self.set_rsp(got);
                irq.fdc_int();
            }
            15 => {
                self.st[0] = us;
                if self.fdd.is_ready(drv) {
                    self.cyl = self.prm[2];
                    self.st[0] |= 0x20;
                } else {
                    self.st[0] |= 0x48;
                }
                irq.fdc_int();
            }
            _ => {}
        }
    }

    fn next_sector(&mut self, irq: &mut Irq) {
        if self.prm[4] == self.prm[6] {
            if self.prm[1] & 0x80 != 0 && self.prm[1] & 4 == 0 && self.prm[3] == 0 {
                self.prm[1] |= 4;
                self.prm[3] = 1;
                self.prm[4] = 1;
            } else {
                self.end_phase(irq);
                return;
            }
        } else {
            self.prm[4] = self.prm[4].wrapping_add(1);
        }
        self.exec(irq);
    }

    fn write_buffer(&mut self, irq: &mut Irq) {
        match self.cmd {
            5 | 9 => {
                if self
                    .fdd
                    .write(self.drv, self.prm_id(), &self.data, self.cmd == 9)
                {
                    self.next_sector(irq);
                } else {
                    self.no_data();
                    irq.fdc_int();
                }
            }
            13 => {
                self.data[self.wrptr] = self.prm[5];
                if !self
                    .fdd
                    .write_id(self.drv, self.track(), &self.data, self.prm[3])
                {
                    self.no_data();
                }
                self.end_phase(irq);
            }
            17 | 25 | 29 => {
                for i in 0..self.bufnum {
                    let (cpu, disk) = (self.data[i], self.scan[i]);
                    if cpu == 0xff || cpu == disk {
                        continue;
                    }
                    let fail = match self.cmd {
                        25 => disk > cpu,
                        29 => disk < cpu,
                        _ => true,
                    };
                    if fail {
                        self.st[0] |= 0x40;
                        self.st[2] = (self.st[2] & 0xf7) | 0x04;
                        self.end_phase(irq);
                    }
                    break;
                }
                self.next_sector(irq);
            }
            _ => {}
        }
    }

    pub fn read(&mut self, adr: u32, irq: &mut Irq) -> u8 {
        match adr {
            0xe94001 => {
                let mut r = 0x80;
                if self.rdnum != 0 && !self.wexec {
                    r |= 0x40;
                }
                if self.wrnum != 0 || self.rdnum != 0 {
                    r |= 0x10;
                }
                r
            }
            0xe94003 if self.bufnum != 0 => {
                let r = self.data[self.rdptr];
                self.rdptr += 1;
                if self.rdptr >= self.bufnum {
                    self.rdptr = 0;
                    self.next_sector(irq);
                }
                r
            }
            0xe94003 if self.rdnum != 0 => {
                let r = self.rsp[self.rdptr];
                self.rdptr += 1;
                self.rdnum -= 1;
                if self.rdnum == 0 {
                    irq.fdc_clear();
                }
                r
            }
            0xe94005 => {
                let any = (0..2).any(|d| self.ctrl & (1 << d) != 0 && self.fdd.is_ready(d));
                if any { 0x80 } else { 0 }
            }
            _ => 0,
        }
    }

    pub fn write(&mut self, adr: u32, data: u8, irq: &mut Irq) {
        match adr {
            0xe94003 if self.bufnum != 0 => {
                self.data[self.wrptr] = data;
                self.wrptr += 1;
                if self.wrptr >= self.bufnum {
                    self.write_buffer(irq);
                    self.wrptr = 0;
                }
            }
            0xe94003 => {
                if self.wrnum != 0 {
                    self.prm[self.wrptr] = data;
                    self.wrptr += 1;
                    self.wrnum -= 1;
                } else {
                    self.cmd = data & 0x1f;
                    self.rdptr = 0;
                    self.rdnum = 0;
                    self.wrnum = CMD_TABLE[self.cmd as usize];
                    self.prm[0] = data;
                    self.wrptr = 1;
                }
                if self.wrnum == 0 {
                    self.wrptr = 0;
                    self.rdnum = DAT_TABLE[self.cmd as usize];
                    self.st[1] = 0;
                    self.st[2] = if matches!(self.cmd, 17 | 25 | 29) {
                        8
                    } else {
                        0
                    };
                    self.exec(irq);
                }
            }
            0xe94005 => {
                for d in 0..2 {
                    let bit = 1 << d;
                    if self.ctrl & bit != 0 && data & bit == 0 && self.ctrl & 0x20 != 0 {
                        self.fdd.eject(d, irq);
                    }
                }
                self.ctrl = data;
            }
            0xe94007 => {
                let next = if data & 0x80 != 0 {
                    (data & 3) as i32
                } else {
                    -1
                };
                if next >= 0 && next != self.drv && self.fdd.is_ready(next) {
                    self.st[0] = 0xc0 | (next as u8);
                    irq.fdc_int();
                }
                self.drv = next;
            }
            _ => {}
        }
    }
}
