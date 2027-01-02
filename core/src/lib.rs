//! X68000 emulator core, ported from px68k-libretro in 2026.
//! Derived from WinX68k (c) 2000,01 Kenjo, xkeropi by NONAKA Kimihiro and
//! PX68K by hissorii. See LICENSE and NOTICE.md.

pub mod bus;
pub mod dmac;
pub mod fdc;
mod fm;
pub mod irq;
mod loader;
pub mod mfp;
pub mod neptune;
pub mod rtc;
pub mod sasi;
pub mod scsi;
mod scsi_iocs;
pub mod scc;
pub mod sound;
mod state;
pub mod video;

pub use bus::Bus;
pub use loader::FAST_DISK_BYTES;
pub use m68k;
use m68k::{BatchExit, CpuCore, CpuType, CycleBatchControl, CycleBatchExit, CycleBoundaryEvent};
pub use state::StateError;

/// CPU clocks run between device updates.
pub const CLOCK_SLICE: i32 = 200;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    BadIpl(usize),
    BadCgrom(usize),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::BadIpl(n) => write!(f, "IPL ROM must be {} bytes (got {n})", bus::IPL_SIZE),
            Error::BadCgrom(n) => {
                write!(f, "CGROM must be {} bytes (got {n})", bus::CGROM_SIZE)
            }
        }
    }
}

pub struct Machine {
    pub cpu: CpuCore,
    pub bus: Bus,
    pub clock_mhz: i32,
    pub ram_size: u32,
    pub render: bool,
    skipping: bool,
    pub(crate) since_reset: u32,
    pub(crate) loader: loader::Loader,
    clk_used: i32,
    /// Total elapsed time in 10 MHz clocks.
    pub elapsed: u64,
    pub frames: u64,
    /// Bitmask of disk activity since the host last polled: bit 0 FDD, 1 SASI, 2 SCSI.
    disk_activity: u8,
}

impl Machine {
    pub fn new(ipl: &[u8], cgrom: &[u8]) -> Result<Self, Error> {
        if ipl.len() != bus::IPL_SIZE {
            return Err(Error::BadIpl(ipl.len()));
        }
        if cgrom.len() != bus::CGROM_SIZE {
            return Err(Error::BadCgrom(cgrom.len()));
        }
        let mut cpu = CpuCore::new();
        cpu.set_cpu_type(CpuType::M68000);
        let mut m = Self {
            cpu,
            bus: Bus::new(ipl, cgrom),
            clock_mhz: 10,
            ram_size: 4 << 20,
            render: true,
            skipping: false,
            since_reset: 0,
            loader: Default::default(),
            clk_used: 0,
            elapsed: 0,
            frames: 0,
            disk_activity: 0,
        };
        m.reset();
        Ok(m)
    }

    /// Switches between standard X68000 (MC68000, 10 MHz, 4 MB) and
    /// X68030 (MC68030, 25 MHz, 12 MB, 24-bit external bus).
    pub fn set_cpu_68030(&mut self, on: bool) {
        if on {
            self.cpu.set_cpu_type(CpuType::M68030);
            self.clock_mhz = 25;
            self.ram_size = 12 << 20;
            self.bus.addr_32bit = false;
            self.bus.ext_ram.clear();
        } else {
            self.cpu.set_cpu_type(CpuType::M68000);
            self.clock_mhz = 10;
            self.ram_size = 4 << 20;
            self.bus.addr_32bit = false;
            self.bus.ext_ram.clear();
        }
        self.bus.set_ram_size(self.ram_size);
        self.reset();
    }

    /// Returns the active Motorola 68k family number (68000, 68030, or 68040).
    pub fn cpu_kind(&self) -> u32 {
        match self.cpu.cpu_type {
            CpuType::M68040 => 68040,
            CpuType::M68030 => 68030,
            _ => 68000,
        }
    }

    /// Switches between standard X68000 (MC68000, 10 MHz, 4 MB) and
    /// MC68040 + MMU/FPU mode (25 MHz, 12 MB, 32-bit physical address space).
    pub fn set_cpu_68040(&mut self, on: bool) {
        if on {
            self.cpu.set_cpu_type(CpuType::M68040);
            self.clock_mhz = 25;
            self.ram_size = 12 << 20;
            self.bus.addr_32bit = true;
            self.bus.ext_ram = vec![0; 16 << 20];
            self.bus.neptune.enabled = true;
        } else {
            self.cpu.set_cpu_type(CpuType::M68000);
            self.clock_mhz = 10;
            self.ram_size = 4 << 20;
            self.bus.addr_32bit = false;
            self.bus.ext_ram.clear();
            self.bus.neptune.enabled = false;
        }
        self.bus.set_ram_size(self.ram_size);
        self.reset();
    }

    pub fn net_set_enabled(&mut self, on: bool) {
        self.bus.neptune.enabled = on;
        self.bus.sync_irq2();
    }

    pub fn net_set_mac(&mut self, mac: [u8; 6]) {
        self.bus.neptune.set_mac(mac);
    }

    pub fn net_pop_tx(&mut self) -> Option<Vec<u8>> {
        self.bus.neptune.pop_tx()
    }

    pub fn net_push_rx(&mut self, frame: Vec<u8>) {
        self.bus.neptune.push_rx(frame);
        self.bus.sync_irq2();
    }

    /// Loads a NetBSD/x68k m68k ELF kernel directly into RAM at 0x0 and starts it
    /// in MC68040 + MMU/FPU mode (12 MB RAM) using NetBSD's `exec_image.S` ABI.
    pub fn boot_netbsd_elf(&mut self, elf: &[u8], bootdev: u32, boothowto: u32) -> bool {
        if elf.len() < 52 || &elf[0..4] != b"\x7fELF" || elf[4] != 1 || elf[5] != 2 {
            return false;
        }
        let u16be = |o: usize| u16::from_be_bytes([elf[o], elf[o + 1]]);
        let u32be = |o: usize| u32::from_be_bytes([elf[o], elf[o + 1], elf[o + 2], elf[o + 3]]);
        let entry = u32be(24);
        let phoff = u32be(28) as usize;
        let phentsize = u16be(42) as usize;
        let phnum = u16be(44) as usize;
        if phoff + phnum * phentsize > elf.len() {
            return false;
        }

        self.set_cpu_68040(true);
        self.bus.ram[..self.ram_size as usize].fill(0);

        let mut end_addr: u32 = 0;
        for i in 0..phnum {
            let o = phoff + i * phentsize;
            if u32be(o) != 1 {
                continue; // PT_LOAD only
            }
            let off = u32be(o + 4) as usize;
            let paddr = u32be(o + 12) as usize;
            let filesz = u32be(o + 16) as usize;
            let memsz = u32be(o + 20) as usize;
            if off + filesz > elf.len() || paddr + memsz > self.ram_size as usize {
                return false;
            }
            self.bus.ram[paddr..paddr + filesz].copy_from_slice(&elf[off..off + filesz]);
            end_addr = end_addr.max((paddr + memsz) as u32);
        }
        if end_addr == 0 {
            return false;
        }

        // Initialize text display and palette (normally set up by the IPL ROM).
        self.bus.wr8(0xe82601, 0x20);
        self.bus.wr8(0xe82200, 0x00);
        self.bus.wr8(0xe82201, 0x00);
        for i in 1..16u32 {
            self.bus.wr8(0xe82200 + i * 2, 0xff);
            self.bus.wr8(0xe82201 + i * 2, 0xfe);
        }

        // Stack layout matching NetBSD/x68k exec_image.S trampoline -> jsr (entry):
        //   (sp+0):  return address (0)
        //   (sp+4):  firstpa (0)
        //   (sp+8):  physsize (ram_size)
        //   (sp+12): esym (end_addr)
        let sp = self.ram_size - 0x1000;
        let write_u32 = |ram: &mut [u8], addr: u32, val: u32| {
            ram[addr as usize..addr as usize + 4].copy_from_slice(&val.to_be_bytes());
        };
        write_u32(&mut self.bus.ram, sp, 0);
        write_u32(&mut self.bus.ram, sp + 4, 0);
        write_u32(&mut self.bus.ram, sp + 8, self.ram_size);
        write_u32(&mut self.bus.ram, sp + 12, end_addr);

        self.cpu.dar = [0; 16];
        self.cpu.dar[6] = bootdev;
        self.cpu.dar[7] = boothowto;
        self.cpu.dar[15] = sp;
        self.cpu.sp = [sp; 8];
        self.cpu.vbr = 0;
        self.cpu.set_sr(0x2700);
        self.cpu.pc = entry;
        self.cpu.set_irq(0);
        self.clk_used = 0;
        self.since_reset = 0;
        self.frames = 0;
        self.loader.boot(false);
        true
    }

    pub fn reset(&mut self) {
        self.bus.reset();
        self.bus.reset_overlay = true;
        self.cpu.reset(&mut self.bus);
        self.bus.reset_overlay = false;
        self.cpu.set_irq(0);
        self.clk_used = 0;
        self.since_reset = 0;
        self.disk_activity = 0;
        self.loader.boot(self.has_disk());
    }

    /// Returns and clears the disk activity bitmask (bit 0: FDD, 1: SASI, 2: SCSI).
    pub fn take_disk_activity(&mut self) -> u8 {
        std::mem::take(&mut self.disk_activity)
    }

    fn has_disk(&self) -> bool {
        self.bus.fdc.fdd.drives.iter().any(Option::is_some)
            || self.bus.sasi.any()
            || self.bus.scsi.any()
    }

    /// Attaches an HDF image to the next free SASI slot. Attach it before the
    /// first frame. Returns false if the image is unusable or every slot is taken.
    pub fn attach_hdd(&mut self, image: Vec<u8>) -> bool {
        let Some(slot) = self.bus.sasi.disks.iter().position(Option::is_none) else {
            return false;
        };
        self.attach_hdd_slot(slot, image)
    }

    /// Attaches an HDF image to SASI slot `slot` (ID `slot / 2`, unit `slot % 2`).
    pub fn attach_hdd_slot(&mut self, slot: usize, image: Vec<u8>) -> bool {
        if slot >= sasi::SLOTS {
            return false;
        }
        let Some(disk) = sasi::HardDisk::new(image) else {
            return false;
        };
        self.bus.sasi.disks[slot] = Some(disk);
        if self.since_reset == 0 {
            self.loader.boot(true);
        }
        true
    }

    /// Attaches an HDS image to the next free SCSI ID.
    pub fn attach_scsi(&mut self, image: Vec<u8>) -> bool {
        let Some(id) = self.bus.scsi.disks.iter().position(Option::is_none) else {
            return false;
        };
        self.attach_scsi_id(id, image)
    }

    /// Attaches an HDS image to SCSI ID `id` (0-6).
    pub fn attach_scsi_id(&mut self, id: usize, image: Vec<u8>) -> bool {
        if id >= scsi::IDS {
            return false;
        }
        let Some(disk) = scsi::Disk::new(image) else {
            return false;
        };
        self.bus.scsi.disks[id] = Some(disk);
        if self.since_reset == 0 {
            self.loader.boot(true);
        }
        true
    }

    /// Turns fast loading on or off. While on, disk data moves faster than
    /// on the hardware and `hurrying` tells when to run ahead. The setting
    /// is off by default and is not part of save states.
    pub fn set_fast_load(&mut self, on: bool) {
        self.loader.set(on);
    }

    /// Whether the machine is loading from disk in silence, so that the
    /// host may run frames faster than real time.
    pub fn hurrying(&self) -> bool {
        self.loader.hurrying()
    }

    /// Inserts an XDF, DIM or D88 image. Returns false if the image is unusable.
    pub fn insert_disk(&mut self, drive: usize, data: &[u8], readonly: bool) -> bool {
        let ok = self
            .bus
            .fdc
            .fdd
            .insert(drive, data, readonly, &mut self.bus.irq);
        if ok && self.since_reset == 0 {
            self.loader.boot(true);
        }
        ok
    }

    /// Replaces the font ROM. Characters drawn from now on use it.
    pub fn set_font(&mut self, cgrom: &[u8]) -> Result<(), Error> {
        if cgrom.len() != bus::CGROM_SIZE {
            return Err(Error::BadCgrom(cgrom.len()));
        }
        self.bus.font.copy_from_slice(cgrom);
        Ok(())
    }

    pub fn eject_disk(&mut self, drive: usize) {
        self.bus.fdc.fdd.eject(drive, &mut self.bus.irq);
    }

    /// Set the pressed joystick bits: up 1, down 2, left 4, right 8,
    /// triggers 0x20 and 0x40.
    pub fn joystick(&mut self, port: usize, bits: u8) {
        if port < 2 {
            if bits & !self.bus.joy[port] != 0 {
                self.loader.input();
            }
            self.bus.joy[port] = bits;
        }
    }

    /// Moves the mouse by a relative amount. Large moves are spread over
    /// several packets.
    pub fn mouse_move(&mut self, dx: i32, dy: i32) {
        if dx != 0 || dy != 0 {
            self.loader.input();
        }
        self.bus.scc.mouse_move(dx, dy);
    }

    /// Set the pressed mouse buttons: left 1, right 2.
    pub fn mouse_buttons(&mut self, bits: u8) {
        if bits != 0 {
            self.loader.input();
        }
        self.bus.scc.mouse_buttons(bits);
    }

    /// Queue an X68000 scan code.
    pub fn key(&mut self, code: u8, down: bool) {
        if down {
            self.loader.input();
        }
        self.bus.mfp.send_key(code & 0x7f, down);
    }

    pub fn set_time(&mut self, local_unix_seconds: i64) {
        self.bus.rtc.now = local_unix_seconds;
    }

    /// Duration of one frame in seconds.
    pub fn frame_seconds(&self) -> f64 {
        self.bus.video.frame_clocks() as f64 / rtc::CLOCK_HZ as f64
    }

    pub fn framebuffer(&self) -> (&[u8], usize, usize) {
        let v = &self.bus.video;
        (&v.fb, v.fb_width, v.fb_height)
    }

    /// Turns audio generation on or off. It is off by default.
    pub fn set_audio(&mut self, on: bool) {
        self.bus.mixer.enabled = on;
        self.bus.mixer.buf.clear();
        self.bus.adpcm.flush();
    }

    /// Interleaved stereo samples at `sound::SAMPLE_RATE` since the last call.
    pub fn take_audio(&mut self) -> Vec<i16> {
        std::mem::take(&mut self.bus.mixer.buf)
    }

    fn run_cpu(&mut self, budget: i32) -> i32 {
        // 68040 (NetBSD) uses the instruction-budgeted FastMem batch path for
        // decoded memory-op caching, FPU fast path, and portable trace execution.
        if self.bus.addr_32bit {
            return self.run_cpu_batch(budget);
        }
        let mut used = 0;
        while used < budget {
            self.cpu.set_irq(self.bus.irq.level());
            let r = self.cpu.run_for_cycles_with_boundary_hook(
                &mut self.bus,
                budget - used,
                |cpu, bus, event| {
                    if matches!(event, CycleBoundaryEvent::Instruction { .. }) {
                        bus.scsi_step(cpu);
                    }
                    cpu.set_irq(bus.irq.level());
                    CycleBatchControl::Continue
                },
            );
            used += r.cycles;
            let (cpu, bus) = (&mut self.cpu, &mut self.bus);
            used += match r.exit {
                CycleBatchExit::BudgetExhausted | CycleBatchExit::BoundaryRequested => {
                    if r.cycles == 0 && r.instructions == 0 {
                        return budget;
                    }
                    0
                }
                CycleBatchExit::Stopped => return used.max(budget),
                CycleBatchExit::AlineTrap { .. } => cpu.take_aline_exception(bus),
                CycleBatchExit::FlineTrap { .. } => cpu.take_fline_exception(bus),
                CycleBatchExit::TrapInstruction { trap_num } => {
                    cpu.take_trap_exception(bus, trap_num)
                }
                CycleBatchExit::Breakpoint { .. } => cpu.take_bkpt_exception(bus),
                CycleBatchExit::IllegalInstruction { .. } => cpu.take_illegal_exception(bus),
            };
        }
        used
    }

    fn run_cpu_batch(&mut self, budget: i32) -> i32 {
        const CYCLES_PER_INSN: i32 = 4;
        let mut used = 0;
        while used < budget {
            let lvl = self.bus.irq.level();
            self.bus.batch_irq = lvl;
            self.cpu.set_irq(lvl);
            if lvl != 0 {
                let r = self.cpu.run_for_cycles_with_boundary_hook(
                    &mut self.bus,
                    budget - used,
                    |cpu, bus, _event| {
                        let new_lvl = bus.irq.level();
                        cpu.set_irq(new_lvl);
                        if new_lvl == 0 {
                            CycleBatchControl::Return
                        } else {
                            CycleBatchControl::Continue
                        }
                    },
                );
                used += r.cycles;
                let (cpu, bus) = (&mut self.cpu, &mut self.bus);
                used += match r.exit {
                    CycleBatchExit::BudgetExhausted | CycleBatchExit::BoundaryRequested => {
                        if r.cycles == 0 && r.instructions == 0 {
                            return budget;
                        }
                        0
                    }
                    CycleBatchExit::Stopped => return used.max(budget),
                    CycleBatchExit::AlineTrap { .. } => cpu.take_aline_exception(bus),
                    CycleBatchExit::FlineTrap { .. } => cpu.take_fline_exception(bus),
                    CycleBatchExit::TrapInstruction { trap_num } => {
                        cpu.take_trap_exception(bus, trap_num)
                    }
                    CycleBatchExit::Breakpoint { .. } => cpu.take_bkpt_exception(bus),
                    CycleBatchExit::IllegalInstruction { .. } => cpu.take_illegal_exception(bus),
                };
                continue;
            }
            let max_insns = ((budget - used + CYCLES_PER_INSN - 1) / CYCLES_PER_INSN).max(1) as u32;
            let r = self.cpu.run_batch(&mut self.bus, max_insns, &[]);
            used += r.instructions as i32 * CYCLES_PER_INSN;
            let (cpu, bus) = (&mut self.cpu, &mut self.bus);
            used += match r.exit {
                BatchExit::BoundaryRequested => 0,
                BatchExit::BudgetExhausted | BatchExit::WatchedPc { .. } => {
                    if r.instructions == 0 {
                        return budget;
                    }
                    0
                }
                BatchExit::Stopped => return used.max(budget),
                BatchExit::AlineTrap { .. } => cpu.take_aline_exception(bus),
                BatchExit::FlineTrap { .. } => cpu.take_fline_exception(bus),
                BatchExit::TrapInstruction { trap_num } => cpu.take_trap_exception(bus, trap_num),
                BatchExit::Breakpoint { .. } => cpu.take_bkpt_exception(bus),
                BatchExit::IllegalInstruction { .. } => cpu.take_illegal_exception(bus),
            };
        }
        used
    }

    fn begin_line(&mut self) {
        let b = &mut self.bus;
        let v = &b.video;
        let (line, aer) = (v.vline, b.mfp.regs[mfp::AER]);
        b.mfp.int(0, &mut b.irq);
        if aer & 0x40 == 0 && line == v.int_line {
            b.mfp.int(1, &mut b.irq);
        }
        let edge = if aer & 0x10 != 0 {
            v.vstart
        } else if v.vend >= v.vtotal {
            v.vend - v.vtotal
        } else {
            v.vtotal - 1
        };
        if line == edge {
            b.mfp.int(9, &mut b.irq);
        }
    }

    fn end_line(&mut self, clk: i32) {
        let b = &mut self.bus;
        let v = &mut b.video;
        b.mfp
            .timer_a(v.vline, v.vstart, v.vend, v.vtotal, &mut b.irq);
        if b.mfp.regs[mfp::AER] & 0x40 != 0 && v.vline == v.int_line {
            b.mfp.int(1, &mut b.irq);
        }
        if self.render {
            v.draw_scanline();
        }
        let n = b.mixer.due(clk);
        // Frames run ahead are silent, so there is no need to synthesize them.
        let synth = b.mixer.enabled && !self.skipping;
        for _ in 0..b.adpcm.advance(clk) {
            if !synth || !b.adpcm.buffered() {
                b.dma_exec(3);
            }
        }
        if b.opm.timer(clk) > 0 {
            b.mfp.int(12, &mut b.irq);
        }
        if n > 0 && !synth {
            b.opm.skip(n);
        } else if n > 0 {
            // Keep output and DMA in step; the pacer skips a fetch later.
            for _ in 0..4 {
                if !b.adpcm.starved(n) {
                    break;
                }
                b.dma_exec(3);
            }
            b.mixer.generate(n, &mut b.opm, &mut b.adpcm);
        }
    }

    /// Runs a frame that will be neither shown nor heard.
    pub fn skip_frame(&mut self) {
        let render = std::mem::replace(&mut self.render, false);
        self.skipping = true;
        self.run_frame();
        self.skipping = false;
        self.render = render;
        if self.bus.mixer.enabled && !self.loader.hurrying() {
            self.bus.adpcm.flush();
        }
    }

    pub fn run_frame(&mut self) {
        self.bus.set_ram_size(self.ram_size);
        self.bus.sync_sasi_sram();
        self.bus.video.begin_frame();
        self.bus.video.vline = 0;
        let div = self.clock_mhz.max(1);
        let total = self.bus.video.frame_clocks() * div / 10;
        let mut count = -self.bus.icount;
        self.bus.icount += total;
        let mut next = total / self.bus.video.vtotal;
        let (mut key_cnt, mut mouse_cnt) = (0, 0);
        let mut clk_line = 0;
        self.begin_line();

        while self.bus.video.vline < self.bus.video.vtotal {
            let n = self.bus.icount.min(CLOCK_SLICE);
            let m = if n > 0 { self.run_cpu(n) } else { CLOCK_SLICE };
            self.clk_used += m * 10;
            let used = self.clk_used / div;
            self.clk_used -= used * div;
            clk_line += used;
            self.elapsed += used as u64;
            count += m;

            let b = &mut self.bus;
            b.icount -= m;
            b.mfp.timer(used, &mut b.irq);
            b.rtc.timer(used, &mut b.mfp, &mut b.irq);
            for ch in 0..3 {
                b.dma_exec(ch);
            }
            if self.loader.on {
                b.dma_hurry(FAST_DISK_BYTES - 1);
            }
            if b.dma.ch[1].csr & 8 != 0 {
                let n = if self.loader.on {
                    sasi::FAST_BYTES
                } else {
                    sasi::BYTES
                };
                b.dma_hdd(n - 1);
            }

            if count >= next {
                self.end_line(clk_line);
                let b = &mut self.bus;
                let lines = b.video.vtotal;
                key_cnt += 1;
                if key_cnt > lines / 4 {
                    key_cnt = 0;
                    b.mfp.keyboard_int(&mut b.irq);
                }
                mouse_cnt += 1;
                if mouse_cnt > lines / 8 {
                    mouse_cnt = 0;
                    b.scc.int_check(&mut b.irq);
                }
                b.video.vline += 1;
                next = ((total as i64 * (b.video.vline as i64 + 1)) / lines as i64) as i32;
                clk_line = 0;
                if b.video.vline < lines {
                    self.begin_line();
                }
            }
        }
        self.bus.video.end_frame();
        self.bus.fdc.fdd.tick(&mut self.bus.irq);
        self.frames += 1;
        self.since_reset = self.since_reset.saturating_add(1);
        let b = &mut self.bus;
        let fdd = std::mem::take(&mut b.dma.moved);
        let sasi = std::mem::take(&mut b.sasi.moved);
        let scsi = std::mem::take(&mut b.scsi.moved);
        if fdd > 0 {
            self.disk_activity |= 1;
        }
        if sasi > 0 {
            self.disk_activity |= 2;
        }
        if scsi > 0 {
            self.disk_activity |= 4;
        }
        let bytes = fdd.saturating_add(sasi).saturating_add(scsi);
        if self.loader.on {
            let audible = b.opm.audible() || (b.adpcm.playing() && b.dma.ch[3].csr & 8 != 0);
            let console = b.video.width == 768 && b.video.vc[2][1] & 0x5f == 0;
            self.loader.frame(bytes, audible, console);
        }
    }
}
