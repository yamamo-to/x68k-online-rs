//! High-level SCSI IOCS / boot / driver-install hooks on `Bus`.

use crate::bus::Bus;
use m68k::CpuCore;

impl Bus {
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
            if let Some(driver) = self.scsi.disks[id].as_ref().and_then(crate::scsi::driver_image)
                && self.ram_write(dest, &driver)
            {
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
                let mut inq = [0u8; 36];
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
                let zeros = [0u8; 4];
                if self.ram_write(cpu.dar[9], &zeros[..n]) {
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
}
