//! Memory map and small I/O devices (mem_wrap.c, sysport.c, sram.c, pia.c, scsi.c).

use crate::dmac::Dmac;
use crate::fdc::Fdc;
use crate::irq::{AUTOVECTOR, Irq};
use crate::mfp::Mfp;
use crate::rtc::Rtc;
use crate::scc::Scc;
use crate::sound::{Adpcm, Mixer, Opm};
use crate::video::Video;
use m68k::{AddressBus, CpuCore};
use m68k::core::memory::{BusFault, BusFaultKind};

pub const RAM_SIZE: usize = 0xc00000;
pub const IPL_SIZE: usize = 0x20000;
pub const CGROM_SIZE: usize = 0xc0000;

// Minimal internal SCSI ROM at $FC0000 for SCSI-equipped IPL ROMs (e.g. X68030).
// Delegates boot, driver install, and IOCS $F5 (_SCSIDRV) to `Scsi::note_write`.
const SCSI_INT: [u8; 0x6a] = [
    0x00, 0xfc, 0x00, 0x14, // +0x00: boot entry ($FC0014)
    0x00, 0xfc, 0x00, 0x1e, // +0x04: init entry ($FC001E)
    0x00, 0x00, 0x00, 0x00, // +0x08
    0x48, 0x75, 0x6d, 0x61, 0x6e, 0x36, 0x38, 0x6b, // +0x0c: "Human68k"
    0x13, 0xfc, 0x00, 0x01, 0x00, 0xe9, 0xf8, 0x02, 0x4e, 0x75, // +0x14: move.b #1,$e9f802; rts
    // +0x1e: init: save regs, install IOCS $F5 ($FC0062), set SRAM, request driver install, restore regs, rts
    0x48, 0xe7, 0xff, 0xfe, // +0x1e: movem.l d0-d7/a0-a6,-(sp)
    0x23, 0xfc, 0x00, 0xfc, 0x00, 0x62, 0x00, 0x00, 0x07, 0xd4, // +0x22: move.l #$fc0062,$7d4
    0x13, 0xfc, 0x00, 0x31, 0x00, 0xe8, 0xe0, 0x0d, // +0x2c: unlock SRAM
    0x13, 0xfc, 0x00, 0x56, 0x00, 0xed, 0x00, 0x6f, // +0x34: sram[$6f] = 'V'
    0x13, 0xfc, 0x00, 0x0f, 0x00, 0xed, 0x00, 0x70, // +0x3c: sram[$70] = $0f
    0x42, 0x39, 0x00, 0xed, 0x00, 0x71, // +0x44: clr.b sram[$71]
    0x42, 0x39, 0x00, 0xe8, 0xe0, 0x0d, // +0x4a: lock SRAM
    0x13, 0xfc, 0x00, 0x02, 0x00, 0xe9, 0xf8, 0x02, // +0x50: move.b #2,$e9f802 (install driver)
    0x4c, 0xdf, 0x7f, 0xff, // +0x58: movem.l (sp)+,d0-d7/a0-a6
    0x4e, 0x75, // +0x5c: rts
    0x00, 0x00, 0x00, 0x00, // +0x5e: pad
    0x13, 0xc1, 0x00, 0xe9, 0xf8, 0x00, 0x4e, 0x75, // +0x62: move.b d1,$e9f800; rts (IOCS $F5)
];

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct SysPort {
    contrast: u8,
    monitor: u8,
    keyctrl: u8,
    sram_writable: bool,
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Midi {
    high: u8,
    vector: u8,
    int_vect: u8,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Bus {
    #[serde(skip)]
    pub ram: Vec<u8>,
    /// Installed RAM. Accesses above this raise a bus error, as on hardware.
    ram_end: u32,
    #[serde(skip)]
    pub ipl: Vec<u8>,
    #[serde(skip)]
    pub font: Vec<u8>,
    pub sram: Vec<u8>,
    #[serde(skip)]
    scsi_rom: Vec<u8>,
    /// Saved apart from the bus, like the SASI drives.
    #[serde(skip)]
    pub scsi: crate::scsi::Scsi,
    pub irq: Irq,
    pub mfp: Mfp,
    pub rtc: Rtc,
    pub video: Video,
    pub dma: Dmac,
    pub fdc: Fdc,
    /// Saved apart from the bus, so that states without a hard disk keep
    /// their old layout.
    #[serde(skip)]
    pub sasi: crate::sasi::Sasi,
    pub scc: Scc,
    pub opm: Opm,
    pub adpcm: Adpcm,
    pub mixer: Mixer,
    sys: SysPort,
    midi: Midi,
    pia_c: u8,
    /// Pressed joystick bits per port (active high).
    #[serde(skip)]
    pub joy: [u8; 2],
    joy_strobe: [u8; 2],
    mercury: (u8, u8),
    /// 1 = read bus error, 2 = write bus error, 3/4 = DMA address error.
    pub fault: u8,
    pub icount: i32,
    pub reset_overlay: bool,
    /// When true (68040 mode), addresses >= 16 MB access `ext_ram` or raise a bus error.
    #[serde(skip)]
    pub addr_32bit: bool,
    /// Optional TS-6BE16 / XM6i extended RAM mapped at 0x0100_0000 in 68040 mode.
    #[serde(skip)]
    pub ext_ram: Vec<u8>,
    /// Neptune-X (NE2000 / DP8390) Ethernet adapter at `$ECE200..$ECE23F`.
    #[serde(skip)]
    pub neptune: crate::neptune::Neptune,
}

impl Bus {
    pub fn new(ipl: &[u8], font: &[u8]) -> Self {
        let mut rom = vec![0; 0x40000];
        rom[0x20000..].copy_from_slice(ipl);
        let scsi_model = (0x30600..0x30c00)
            .step_by(2)
            .any(|i| rom[i..i + 4] == [0, 0xfc, 0, 0]);
        if scsi_model {
            rom[0x2000..0x20000].fill(0xff);
            rom[..SCSI_INT.len()].copy_from_slice(&SCSI_INT);
        } else {
            rom[..0x20000].copy_from_slice(ipl);
        }
        let mut scsi_rom = vec![0; 0x2000];
        scsi_rom[..crate::scsi::ROM.len()].copy_from_slice(&crate::scsi::ROM);
        Self {
            ram: vec![0; RAM_SIZE],
            ram_end: RAM_SIZE as u32,
            ipl: rom,
            font: font.to_vec(),
            sram: vec![0xff; 0x4000],
            scsi_rom,
            scsi: Default::default(),
            irq: Irq::default(),
            mfp: Mfp::default(),
            rtc: Rtc::default(),
            video: Video::default(),
            dma: Dmac::default(),
            fdc: Fdc::default(),
            sasi: Default::default(),
            scc: Scc::default(),
            opm: Opm::default(),
            adpcm: Adpcm::default(),
            mixer: Mixer::default(),
            sys: SysPort::default(),
            midi: Midi::default(),
            pia_c: 0x0b,
            joy: [0; 2],
            joy_strobe: [0; 2],
            mercury: (0, 0),
            fault: 0,
            icount: 0,
            reset_overlay: false,
            addr_32bit: false,
            ext_ram: Vec::new(),
            neptune: crate::neptune::Neptune::new(),
        }
    }

    /// Moves the ROMs and host settings into a restored bus.
    pub(crate) fn adopt(&mut self, mut new: Bus, ram: &[u8]) -> bool {
        let ok = (0x100000..=RAM_SIZE as u32).contains(&new.ram_end)
            && ram.len() <= RAM_SIZE
            && new.sram.len() == self.sram.len()
            && new.icount.abs_diff(0) < 1 << 28
            && new.mfp.valid()
            && new.rtc.valid()
            && new.dma.valid()
            && new.fdc.restore()
            && new.scc.valid()
            && new.opm.valid()
            && new.adpcm.valid()
            && new.mixer.valid()
            && new.video.restore();
        if !ok {
            return false;
        }
        new.ram = std::mem::take(&mut self.ram);
        new.ram[..ram.len()].copy_from_slice(ram);
        new.ram[ram.len()..].fill(0);
        new.ipl = std::mem::take(&mut self.ipl);
        new.font = std::mem::take(&mut self.font);
        new.scsi_rom = std::mem::take(&mut self.scsi_rom);
        new.scsi = std::mem::take(&mut self.scsi);
        new.scsi.reset();
        new.neptune = std::mem::take(&mut self.neptune);
        new.neptune.reset();
        new.joy = self.joy;
        new.sasi = std::mem::take(&mut self.sasi);
        new.sasi.reset();
        new.scc.take_mouse(&mut self.scc);
        new.mixer.enabled = self.mixer.enabled;
        *self = new;
        true
    }

    pub fn reset(&mut self) {
        self.opm = Opm::default();
        self.adpcm = Adpcm::default();
        self.video.reset();
        self.dma = Dmac::default();
        self.mfp.reset();
        self.fdc.reset();
        self.sasi.reset();
        self.scsi.reset();
        self.irq = Irq::default();
        self.scc.reset();
        self.pia_c = 0x0b;
        self.joy_strobe = [0; 2];
        self.rtc.reset();
        self.midi = Midi::default();
        self.neptune.reset();
        self.icount = 0;
        self.fault = 0;
    }

    fn scsi_irq(&mut self) {
        self.sync_irq2();
    }

    pub(crate) fn sync_irq2(&mut self) {
        if self.scsi.irq_pending() || self.neptune.irq_pending() {
            self.irq.raise(2);
        } else {
            self.irq.clear(2);
        }
    }

    /// Runs a pending SCSI IOCS call or SCSI boot after the board ROM returns.
    pub(crate) fn scsi_step(&mut self, cpu: &mut CpuCore) {
        if let Some(call) = self.scsi.take_iocs() {
            let d0 = self.scsi_iocs(cpu, call);
            cpu.dar[0] = d0;
        }
        if self.scsi.take_action() == Some(1) {
            self.scsi_boot(cpu);
        }
        // The installer restores its registers and returns before Human68k reads d2.
        let pc = cpu.pc & 0xffffff;
        if self.scsi.install && !(0xea0000..0xea2000).contains(&pc) && !(0xfc0000..0xfc2000).contains(&pc) {
            self.scsi.install = false;
            self.scsi_install(cpu);
        }
    }

    /// Copies the on-disk driver for the next SCSI ID into the address in a1.
    /// Human68k then initializes that driver. d2 becomes the next ID, or -1.
    fn scsi_install(&mut self, cpu: &mut CpuCore) {
        let dest = cpu.dar[9];
        let mut id = (cpu.dar[2] & 0xff) as usize;
        while id < crate::scsi::IDS {
            if let Some(driver) = self.scsi.disks[id].as_ref().and_then(crate::scsi::driver_image) {
                if self.ram_write(dest, &driver) {
                    let base = dest;
                    for off in [6usize, 10] {
                        let at = (base as usize) + off;
                        if at + 4 <= self.ram.len() {
                            let ptr = u32::from_be_bytes(self.ram[at..at + 4].try_into().unwrap());
                            self.ram[at..at + 4].copy_from_slice(&ptr.wrapping_add(base).to_be_bytes());
                        }
                    }
                    cpu.dar[2] = (id + 1) as u32;
                    return;
                }
            }
            id += 1;
        }
        cpu.dar[2] = u32::MAX;
    }

    fn scsi_boot(&mut self, cpu: &mut CpuCore) {
        for id in 0..crate::scsi::IDS {
            let Some(disk) = self.scsi.disks[id].as_ref() else {
                continue;
            };
            if disk.data.len() < 2048 || &disk.data[..8] != b"X68SCSI1" {
                continue;
            }
            let mut boot = [0u8; 1024];
            boot.copy_from_slice(&disk.data[1024..2048]);
            if boot[0] != 0x60 {
                continue;
            }
            self.ram[0x2000..0x2400].copy_from_slice(&boot);
            cpu.dar[2] = 1;
            cpu.dar[4] = id as u32;
            cpu.dar[9] = 0x2000;
            cpu.pc = 0x2000;
            cpu.invalidate_prefetch();
            return;
        }
    }

    fn ram_read(&self, addr: u32, len: usize) -> Option<Vec<u8>> {
        let addr = (addr & 0xffffff) as usize;
        self.ram.get(addr..addr + len).map(|s| s.to_vec())
    }

    fn ram_write(&mut self, addr: u32, bytes: &[u8]) -> bool {
        let addr = (addr & 0xffffff) as usize;
        let Some(dst) = self.ram.get_mut(addr..addr + bytes.len()) else {
            return false;
        };
        dst.copy_from_slice(bytes);
        true
    }

    fn scsi_iocs(&mut self, cpu: &CpuCore, call: u8) -> u32 {
        let d = |n: usize| cpu.dar[n];
        let id = (d(4) & 0xff) as usize;
        match call {
            0x00 => 0,
            0x01 | 0x02 => {
                if self.scsi.disks.get(id).is_some_and(Option::is_some) {
                    0
                } else {
                    u32::MAX
                }
            }
            0x03..=0x09 | 0x0b | 0x0c | 0x28 | 0x2a | 0x2b | 0x2f | 0x31 | 0x32 => 0,
            // CZ-6BS1 reports SCSI IOCS level 1.
            0x0a => 1,
            0x20 => {
                if self.scsi.disks.get(id).is_none_or(Option::is_none) {
                    return u32::MAX;
                }
                let n = (d(3) & 0xff) as usize;
                let mut inq = vec![0u8; 36];
                inq[1] = 0x00;
                inq[2] = 0x02;
                inq[3] = 0x02;
                inq[4] = 31;
                inq[8..16].copy_from_slice(b"X68K    ");
                inq[16..32].copy_from_slice(b"SCSI DISK IMAGE ");
                let n = n.min(inq.len());
                if self.ram_write(cpu.dar[9], &inq[..n]) {
                    0
                } else {
                    u32::MAX
                }
            }
            0x21 | 0x26 | 0x2e => self.scsi_xfer(cpu, false),
            0x22 | 0x27 => self.scsi_xfer(cpu, true),
            0x23 => {
                let Some(disk) = self.scsi.disks.get_mut(id).and_then(Option::as_mut) else {
                    return u32::MAX;
                };
                disk.format();
                0
            }
            0x24 | 0x2d => {
                if self.scsi.disks.get(id).is_some_and(Option::is_some) {
                    0
                } else {
                    u32::MAX
                }
            }
            0x25 => {
                let Some(disk) = self.scsi.disks.get(id).and_then(Option::as_ref) else {
                    return u32::MAX;
                };
                let blocks = (disk.data.len() / disk.block) as u32;
                let mut cap = [0u8; 8];
                cap[..4].copy_from_slice(&blocks.saturating_sub(1).to_be_bytes());
                cap[4..].copy_from_slice(&(disk.block as u32).to_be_bytes());
                if self.ram_write(cpu.dar[9], &cap) {
                    0
                } else {
                    u32::MAX
                }
            }
            0x29 => {
                let Some(disk) = self.scsi.disks.get(id).and_then(Option::as_ref) else {
                    return u32::MAX;
                };
                let n = (d(3) & 0xff) as usize;
                let blocks = (disk.data.len() / disk.block) as u32;
                let mut mode = [0u8; 12];
                mode[0] = 11;
                mode[3] = 8;
                mode[5..8].copy_from_slice(&blocks.to_be_bytes()[1..]);
                mode[9..12].copy_from_slice(&(disk.block as u32).to_be_bytes()[1..]);
                let n = n.min(mode.len());
                if self.ram_write(cpu.dar[9], &mode[..n]) {
                    0
                } else {
                    u32::MAX
                }
            }
            0x2c => {
                if self.scsi.disks.get(id).is_none_or(Option::is_none) {
                    return u32::MAX;
                }
                let n = ((d(3) & 0xff) as usize).min(4);
                if self.ram_write(cpu.dar[9], &vec![0u8; n]) {
                    0
                } else {
                    u32::MAX
                }
            }
            _ => u32::MAX,
        }
    }

    fn scsi_xfer(&mut self, cpu: &CpuCore, write: bool) -> u32 {
        let id = (cpu.dar[4] & 0xff) as usize;
        let size = match cpu.dar[5] {
            0 => 256,
            1 => 512,
            2 => 1024,
            _ => return u32::MAX,
        };
        let lba = cpu.dar[2];
        let n = cpu.dar[3];
        if n == 0 {
            return 0;
        }
        let bytes = n as usize * size;
        if write {
            let Some(buf) = self.ram_read(cpu.dar[9], bytes) else {
                return u32::MAX;
            };
            let Some(disk) = self.scsi.disks.get_mut(id).and_then(Option::as_mut) else {
                return u32::MAX;
            };
            if !disk.write(lba, &buf, size) {
                return u32::MAX;
            }
        } else {
            let Some(disk) = self.scsi.disks.get(id).and_then(Option::as_ref) else {
                return u32::MAX;
            };
            let Some(buf) = disk.read(lba, n, size) else {
                return u32::MAX;
            };
            if !self.ram_write(cpu.dar[9], &buf) {
                return u32::MAX;
            }
        }
        self.scsi.moved = self.scsi.moved.saturating_add(bytes as u32);
        self.scsi.transferred = self.scsi.transferred.saturating_add(bytes as u32);
        0
    }

    fn bus_err(&mut self, kind: u8) -> u8 {
        self.fault = kind;
        0
    }

    #[inline]
    pub fn rd8(&mut self, adr: u32) -> u8 {
        if self.addr_32bit && adr >= 0x0100_0000 {
            let off = (adr - 0x0100_0000) as usize;
            if off < self.ext_ram.len() {
                return self.ext_ram[off];
            }
            return self.bus_err(1);
        }
        let a = adr & 0xffffff;
        if a < self.ram_end {
            if self.reset_overlay && a < 8 {
                return self.ipl[0x30000 + a as usize];
            }
            return self.ram[a as usize];
        }
        if a < 0xc00000 {
            return self.bus_err(1);
        }
        if a >= 0xfc0000 {
            return self.ipl[(a & 0x3ffff) as usize];
        }
        self.rd_io(a)
    }

    fn rd_io(&mut self, a: u32) -> u8 {
        if a < 0xe00000 {
            return self.video.gvram_read(a);
        }
        if a < 0xe80000 {
            return self.video.tvram_read(a);
        }
        if a >= 0xf00000 {
            return self.font[(a & 0xfffff) as usize];
        }
        match (a >> 13) & 0xff {
            0x40 => self.video.crtc_read(a),
            0x41 => self.video.vctrl_read(a),
            0x42 => self.dma.read(a),
            0x43 | 0x46 | 0x4f => 0,
            0x4b => self.sasi.read(a, &mut self.irq),
            0x44 => {
                let g = if a == 0xe88001 {
                    self.video.gpip(self.icount)
                } else {
                    0
                };
                self.mfp.read(a, g)
            }
            0x45 => self.rtc.read(a),
            0x47 => match a & 0xf {
                1 => 0xf0 | self.sys.contrast,
                3 => 0xf0 | self.sys.monitor,
                7 => 0xf0 | self.sys.keyctrl,
                _ => 0xff,
            },
            0x48 => {
                if a & 3 == 3 {
                    self.opm.status()
                } else {
                    0
                }
            }
            0x49 => self.adpcm.read(a),
            0x4a => self.fdc.read(a, &mut self.irq),
            0x4c => self.scc.read(a),
            0x4d => match a {
                0xe9a005 => self.pia_c,
                0xe9a001 | 0xe9a003 => {
                    let port = ((a >> 1) & 1) as usize;
                    if self.joy_strobe[port] == 0xff {
                        0xff
                    } else {
                        !self.joy[port]
                    }
                }
                _ => 0xff,
            },
            0x4e => self.irq.ioc_read(a),
            0x50 => {
                let off = a & 0x1fff;
                if off < 0x20 {
                    if a & 1 != 0 {
                        let v = self.scsi.spc_read(a);
                        self.scsi_irq();
                        v
                    } else {
                        0xff
                    }
                } else {
                    self.scsi_rom[off as usize]
                }
            }
            0x57 => {
                if !(0xeafa01..0xeafa10).contains(&a) {
                    return self.bus_err(1);
                }
                match a & 15 {
                    1 => {
                        let r = self.midi.vector | self.midi.int_vect;
                        self.midi.int_vect = 0x10;
                        r
                    }
                    9 if self.midi.high == 5 => 0xc0,
                    _ => 0,
                }
            }
            0x58..=0x5f => self.video.bg_read(a),
            0x66 => match a {
                0xecc0a1 | 0xecc021 => (self.mercury.0 & 0xf0) | 0x0f,
                0xecc090 | 0xecc010 => {
                    let r = self.dma.lr_timing << 3;
                    self.dma.lr_timing ^= 1;
                    r
                }
                0xecc0b1 => self.mercury.1,
                0xecc100.. => self.bus_err(1),
                _ => 0,
            },
            0x67 if self.neptune.enabled && (0xece200..0xece240).contains(&a) => {
                let v = self.neptune.read(a);
                self.sync_irq2();
                v
            }
            0x68..=0x6f => self
                .sram
                .get((a & 0xffff) as usize)
                .copied()
                .unwrap_or(0xff),
            _ => self.bus_err(1),
        }
    }

    #[inline]
    pub fn wr8(&mut self, adr: u32, v: u8) {
        if self.addr_32bit && adr >= 0x0100_0000 {
            let off = (adr - 0x0100_0000) as usize;
            if off < self.ext_ram.len() {
                self.ext_ram[off] = v;
            } else {
                self.bus_err(2);
            }
            return;
        }
        let a = adr & 0xffffff;
        if a < self.ram_end {
            self.ram[a as usize] = v;
        } else if a < 0xc00000 {
            self.bus_err(2);
        } else {
            self.wr_io(a, v);
        }
    }

    fn wr_io(&mut self, a: u32, v: u8) {
        if a < 0xe00000 {
            return self.video.gvram_write(a, v);
        }
        if a < 0xe80000 {
            return self.video.tvram_write(a, v);
        }
        match (a >> 13) & 0xff {
            0x40 => self.video.crtc_write(a, v),
            0x41 => self.video.vctrl_write(a, v),
            0x42 => self.dma_write(a, v),
            0x43 | 0x46 => {}
            0x4f => self.scsi.note_write(a, v),
            0x50 => {
                if a & 0x1fff < 0x20 && a & 1 != 0 {
                    self.scsi.spc_write(a, v);
                    self.scsi_irq();
                } else {
                    self.scsi.note_write(a, v);
                }
            }
            0x4b => self.sasi.write(a, v, &mut self.irq),
            0x44 => self.mfp.write(a, v, &mut self.irq),
            0x45 => self.rtc.write(a, v),
            0x47 => match a & 0xf {
                1 => {
                    let c = v & 0xf;
                    if c != self.sys.contrast {
                        self.sys.contrast = c;
                        self.video.set_contrast(c);
                    }
                }
                3 => self.sys.monitor = v & 0x0b,
                7 => self.sys.keyctrl = v & 0x0e,
                0xd => self.sys.sram_writable = v == 0x31,
                _ => {}
            },
            0x48 => match a & 3 {
                1 => self.opm.reg = v,
                3 => {
                    if self.opm.reg == 0x1b {
                        self.adpcm.set_clock((v >> 5) & 4);
                        self.fdc.force_ready = v & 0x40 != 0;
                    }
                    self.opm.write(v);
                }
                _ => {}
            },
            0x49 => self.adpcm.write(a, v),
            0x4a => self.fdc.write(a, v, &mut self.irq),
            0x4c => self.scc.write(a, v),
            0x4d => {
                let old = self.pia_c;
                if a == 0xe9a005 {
                    self.pia_c = v;
                } else if a == 0xe9a007 && v & 0x80 == 0 {
                    let m = 1 << ((v >> 1) & 7);
                    if v & 1 != 0 {
                        self.pia_c |= m;
                    } else {
                        self.pia_c &= !m;
                    }
                }
                for port in 0..2 {
                    let bit = 0x10 << port;
                    if (old ^ self.pia_c) & bit != 0 {
                        self.joy_strobe[port] = if self.pia_c & bit != 0 { 0xff } else { 0 };
                    }
                    if a == 0xe9a001 + 2 * port as u32 {
                        self.joy_strobe[port] = v;
                    }
                }
                if (old ^ self.pia_c) & 0xf != 0 {
                    self.adpcm.set_pan(self.pia_c & 0xf);
                }
            }
            0x4e => self.irq.ioc_write(a, v),
            0x57 => {
                if !(0xeafa01..0xeafa10).contains(&a) {
                    self.bus_err(1);
                    return;
                }
                match a & 15 {
                    3 => {
                        self.midi.high = v & 0xf;
                        if v & 0x80 != 0 {
                            self.midi = Midi::default();
                        }
                    }
                    9 if self.midi.high == 0 => self.midi.vector = v & 0xe0,
                    _ => {}
                }
            }
            0x58..=0x5f => self.video.bg_write(a, v),
            0x66 => match a {
                0xecc0a1 | 0xecc021 => self.mercury.0 = v,
                0xecc0b1 => self.mercury.1 = v,
                _ => {}
            },
            0x67 if self.neptune.enabled && (0xece200..0xece240).contains(&a) => {
                self.neptune.write(a, v);
                self.sync_irq2();
            }
            0x68..=0x6f => {
                if self.sys.sram_writable && a < 0xed4000 {
                    self.sram[(a & 0xffff) as usize] = v;
                }
            }
            _ => {
                self.bus_err(2);
            }
        }
    }

    #[inline]
    fn rd(&mut self, adr: u32, n: u32) -> u32 {
        if self.addr_32bit && adr >= 0x0100_0000 {
            let off = (adr - 0x0100_0000) as usize;
            if off + n as usize <= self.ext_ram.len() {
                return (0..n as usize).fold(0, |v, i| (v << 8) | self.ext_ram[off + i] as u32);
            }
            self.bus_err(1);
            return 0;
        }
        let a = adr & 0xffffff;
        if (8..self.ram_end - 4).contains(&a) {
            let s = &self.ram[a as usize..a as usize + 4];
            return u32::from_be_bytes([s[0], s[1], s[2], s[3]]) >> (32 - 8 * n);
        }
        (0..n).fold(0, |v, i| (v << 8) | self.rd8(a + i) as u32)
    }

    #[inline]
    fn wr(&mut self, adr: u32, n: u32, v: u32) {
        if self.addr_32bit && adr >= 0x0100_0000 {
            let off = (adr - 0x0100_0000) as usize;
            if off + n as usize <= self.ext_ram.len() {
                for i in 0..n {
                    self.ext_ram[off + i as usize] = (v >> (8 * (n - 1 - i))) as u8;
                }
            } else {
                self.bus_err(2);
            }
            return;
        }
        let a = adr & 0xffffff;
        if a < self.ram_end - 4 {
            for i in 0..n {
                self.ram[(a + i) as usize] = (v >> (8 * (n - 1 - i))) as u8;
            }
            return;
        }
        self.wr8(a, (v >> (8 * (n - 1))) as u8);
        for i in 1..n {
            if self.fault & 7 == 0 {
                self.wr8(a + i, (v >> (8 * (n - 1 - i))) as u8);
            }
        }
    }

    #[inline]
    fn check(&mut self, bit: u8, address: u32) -> Result<(), BusFault> {
        if self.fault & bit != 0 {
            self.fault = 0;
            return Err(BusFault {
                kind: BusFaultKind::BusError,
                address,
            });
        }
        Ok(())
    }

    #[inline]
    fn try_rd(&mut self, a: u32, n: u32) -> Result<u32, BusFault> {
        self.fault = 0;
        let v = self.rd(a, n);
        self.check(1, a)?;
        Ok(v)
    }

    #[inline]
    fn try_wr(&mut self, a: u32, n: u32, v: u32) -> Result<(), BusFault> {
        self.fault = 0;
        self.wr(a, n, v);
        self.check(2, a)
    }

    pub fn set_ram_size(&mut self, size: u32) {
        self.ram_end = size.clamp(0x100000, RAM_SIZE as u32);
        if self.sram[8..12] != size.to_be_bytes() {
            self.sys.sram_writable = true;
            self.sram[8..12].copy_from_slice(&size.to_be_bytes());
        }
    }
}

impl AddressBus for Bus {
    fn read_byte(&mut self, a: u32) -> u8 {
        self.rd8(a)
    }
    fn read_word(&mut self, a: u32) -> u16 {
        self.rd(a, 2) as u16
    }
    fn read_long(&mut self, a: u32) -> u32 {
        self.rd(a, 4)
    }
    fn write_byte(&mut self, a: u32, v: u8) {
        self.wr(a, 1, v as u32)
    }
    fn write_word(&mut self, a: u32, v: u16) {
        self.wr(a, 2, v as u32)
    }
    fn write_long(&mut self, a: u32, v: u32) {
        self.wr(a, 4, v)
    }
    fn try_read_byte(&mut self, a: u32) -> Result<u8, BusFault> {
        self.try_rd(a, 1).map(|v| v as u8)
    }
    fn try_read_word(&mut self, a: u32) -> Result<u16, BusFault> {
        self.try_rd(a, 2).map(|v| v as u16)
    }
    fn try_read_long(&mut self, a: u32) -> Result<u32, BusFault> {
        // px68k drops bus errors on long reads, but the IPL relies on one
        // when it probes for a ROM boot device with no disk inserted.
        self.try_rd(a, 4)
    }
    fn try_write_byte(&mut self, a: u32, v: u8) -> Result<(), BusFault> {
        self.try_wr(a, 1, v as u32)
    }
    fn try_write_word(&mut self, a: u32, v: u16) -> Result<(), BusFault> {
        self.try_wr(a, 2, v as u32)
    }
    fn try_write_long(&mut self, a: u32, v: u32) -> Result<(), BusFault> {
        self.try_wr(a, 4, v)
    }

    fn interrupt_acknowledge(&mut self, level: u8) -> u32 {
        self.irq.clear(level);
        match level {
            1 => self.irq.ioc_ack(),
            2 => {
                if self.scsi.irq_pending() {
                    0xf6
                } else if self.neptune.irq_pending() {
                    0xf9
                } else {
                    AUTOVECTOR
                }
            }
            3 => self.dma.ack(&mut self.irq),
            5 => self.scc.ack(),
            6 => self.mfp.ack(&mut self.irq),
            _ => AUTOVECTOR,
        }
    }
}
