//! Neptune-X (NE2000 / DP8390) Ethernet adapter for X68000 / NetBSD/x68k.
//!
//! Mapped at `$ECE200..$ECE23F` (`neptune0 at intio0 addr 0xece000 intr 249`,
//! `ne0 at neptune0 addr 0x300`). Even addresses carry the 8-bit DP8390
//! registers (`0x00..0x0f` -> `$ECE200..$ECE21E`); `$ECE220/$ECE221` is the
//! 8/16-bit NE2000 Remote DMA data port; `$ECE23E` is the ASIC reset port.

use std::collections::VecDeque;

const RAM_START: u16 = 0x4000;
const RAM_SIZE: usize = 0x4000; // 16 KiB NE2000 buffer RAM (pages 0x40..0x80)
const MAX_QUEUE: usize = 64;

const CR_STP: u8 = 0x01;
const CR_STA: u8 = 0x02;
const CR_TXP: u8 = 0x04;

const ISR_PRX: u8 = 0x01;
const ISR_PTX: u8 = 0x02;
const ISR_RDC: u8 = 0x40;
const ISR_RST: u8 = 0x80;

const TSR_PTX: u8 = 0x01;
const RSR_PRX: u8 = 0x01;
const RSR_PHY: u8 = 0x20;

#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct Neptune {
    pub enabled: bool,
    pub mac: [u8; 6],
    cr: u8,
    pstart: u8,
    pstop: u8,
    bnry: u8,
    curr: u8,
    tpsr: u8,
    tbcr: u16,
    isr: u8,
    imr: u8,
    rsar: u16,
    rbcr: u16,
    rcr: u8,
    tcr: u8,
    dcr: u8,
    rsr: u8,
    tsr: u8,
    par: [u8; 6],
    mar: [u8; 8],
    #[serde(skip)]
    ram: Vec<u8>,
    #[serde(skip)]
    tx_queue: VecDeque<Vec<u8>>,
    #[serde(skip)]
    rx_queue: VecDeque<Vec<u8>>,
}

impl Default for Neptune {
    fn default() -> Self {
        Self::new()
    }
}

impl Neptune {
    pub fn new() -> Self {
        let mut n = Self {
            enabled: false,
            mac: [0x02, 0x68, 0x00, 0x00, 0x00, 0x40],
            cr: CR_STP | 0x20,
            pstart: 0x46,
            pstop: 0x80,
            bnry: 0x46,
            curr: 0x47,
            tpsr: 0x40,
            tbcr: 0,
            isr: ISR_RST,
            imr: 0,
            rsar: 0,
            rbcr: 0,
            rcr: 0,
            tcr: 0,
            dcr: 0,
            rsr: 0,
            tsr: 0,
            par: [0; 6],
            mar: [0; 8],
            ram: vec![0; RAM_SIZE],
            tx_queue: VecDeque::new(),
            rx_queue: VecDeque::new(),
        };
        n.hard_reset();
        n
    }

    pub fn ensure_ram(&mut self) {
        if self.ram.len() != RAM_SIZE {
            self.ram.resize(RAM_SIZE, 0);
        }
    }

    pub fn reset(&mut self) {
        self.hard_reset();
        self.tx_queue.clear();
        self.rx_queue.clear();
    }

    fn hard_reset(&mut self) {
        self.ensure_ram();
        self.cr = CR_STP | 0x20;
        self.isr = ISR_RST;
        self.imr = 0;
        self.rsar = 0;
        self.rbcr = 0;
        self.rsr = 0;
        self.tsr = 0;
    }

    pub fn set_mac(&mut self, mac: [u8; 6]) {
        self.mac = mac;
    }

    #[inline]
    pub fn irq_pending(&self) -> bool {
        self.enabled && (self.isr & self.imr) != 0
    }

    pub fn pop_tx(&mut self) -> Option<Vec<u8>> {
        self.tx_queue.pop_front()
    }

    pub fn push_rx(&mut self, frame: Vec<u8>) {
        if !self.enabled || frame.len() < 14 || frame.len() > 1536 {
            return;
        }
        if self.rx_queue.len() >= MAX_QUEUE {
            self.rx_queue.pop_front();
        }
        self.rx_queue.push_back(frame);
        self.deliver_rx();
    }

    fn page(&self) -> u8 {
        (self.cr >> 6) & 3
    }

    fn prom_byte(&self, addr: u16) -> u8 {
        // 16-bit NE2000 PROM: each byte is doubled in 0x0000..0x001f.
        // Bytes 0..5 = MAC address, bytes 14..15 = 0x57 ('W').
        let idx = (addr >> 1) as usize;
        match idx {
            0..=5 => self.mac[idx],
            14 | 15 => 0x57,
            _ => 0x00,
        }
    }

    fn dma_read_byte(&mut self) -> u8 {
        self.ensure_ram();
        let addr = self.rsar;
        let v = if addr < 0x20 {
            self.prom_byte(addr)
        } else if addr >= RAM_START && ((addr - RAM_START) as usize) < RAM_SIZE {
            self.ram[(addr - RAM_START) as usize]
        } else {
            0xff
        };
        self.rsar = self.rsar.wrapping_add(1);
        if self.rbcr > 0 {
            self.rbcr -= 1;
            if self.rbcr == 0 {
                self.isr |= ISR_RDC;
            }
        }
        v
    }

    fn dma_write_byte(&mut self, v: u8) {
        self.ensure_ram();
        let addr = self.rsar;
        if addr >= RAM_START && ((addr - RAM_START) as usize) < RAM_SIZE {
            self.ram[(addr - RAM_START) as usize] = v;
        }
        self.rsar = self.rsar.wrapping_add(1);
        if self.rbcr > 0 {
            self.rbcr -= 1;
            if self.rbcr == 0 {
                self.isr |= ISR_RDC;
            }
        }
    }

    pub fn read(&mut self, adr: u32) -> u8 {
        let off = (adr - 0xece200) as u16;
        // ASIC data port (8-bit at 0x20, 16-bit word at 0x20..0x21)
        if off == 0x20 || off == 0x21 {
            return self.dma_read_byte();
        }
        // ASIC reset port (0x1f * 2 = 0x3e)
        if off == 0x3e || off == 0x3f {
            self.hard_reset();
            return 0xff;
        }
        // Even addresses 0x00..0x1e map to DP8390 regs 0x00..0x0f
        if off >= 0x20 || (off & 1) != 0 {
            return 0xff;
        }
        let reg = (off >> 1) as u8;
        if reg == 0x00 {
            return self.cr;
        }
        match (self.page(), reg) {
            (0, 0x01) => (self.rsar & 0xff) as u8, // CLDA0
            (0, 0x02) => (self.rsar >> 8) as u8,   // CLDA1
            (0, 0x03) => self.bnry,
            (0, 0x04) => self.tsr,
            (0, 0x05) => 0, // NCR
            (0, 0x06) => 0, // FIFO
            (0, 0x07) => self.isr,
            (0, 0x08) => (self.rsar & 0xff) as u8, // CRDA0
            (0, 0x09) => (self.rsar >> 8) as u8,   // CRDA1
            (0, 0x0c) => self.rsr,
            (0, 0x0d..=0x0f) => 0, // tally counters

            (1, 0x01..=0x06) => self.par[(reg - 1) as usize],
            (1, 0x07) => self.curr,
            (1, 0x08..=0x0f) => self.mar[(reg - 8) as usize],

            (2, 0x01) => self.pstart,
            (2, 0x02) => self.pstop,
            (2, 0x04) => self.tpsr,
            (2, 0x0c) => self.rcr,
            (2, 0x0d) => self.tcr,
            (2, 0x0e) => self.dcr,
            (2, 0x0f) => self.imr,
            _ => 0,
        }
    }

    pub fn write(&mut self, adr: u32, v: u8) {
        let off = (adr - 0xece200) as u16;
        if off == 0x20 || off == 0x21 {
            self.dma_write_byte(v);
            return;
        }
        if off == 0x3e || off == 0x3f {
            self.hard_reset();
            return;
        }
        if off >= 0x20 || (off & 1) != 0 {
            return;
        }
        let reg = (off >> 1) as u8;
        if reg == 0x00 {
            self.cr = v;
            if v & CR_STP != 0 {
                self.isr |= ISR_RST;
            } else if v & CR_STA != 0 {
                self.isr &= !ISR_RST;
            }
            if v & CR_TXP != 0 && (v & CR_STA != 0) && (v & CR_STP == 0) {
                self.transmit();
            }
            if (v & CR_STA != 0) && (v & CR_STP == 0) {
                self.deliver_rx();
            }
            return;
        }
        match (self.page(), reg) {
            (0, 0x01) => self.pstart = v,
            (0, 0x02) => self.pstop = v,
            (0, 0x03) => {
                self.bnry = v;
                self.deliver_rx();
            }
            (0, 0x04) => self.tpsr = v,
            (0, 0x05) => self.tbcr = (self.tbcr & 0xff00) | v as u16,
            (0, 0x06) => self.tbcr = (self.tbcr & 0x00ff) | ((v as u16) << 8),
            (0, 0x07) => self.isr &= !(v & 0x7f), // write 1 to clear bits 0..6
            (0, 0x08) => self.rsar = (self.rsar & 0xff00) | v as u16,
            (0, 0x09) => self.rsar = (self.rsar & 0x00ff) | ((v as u16) << 8),
            (0, 0x0a) => self.rbcr = (self.rbcr & 0xff00) | v as u16,
            (0, 0x0b) => self.rbcr = (self.rbcr & 0x00ff) | ((v as u16) << 8),
            (0, 0x0c) => self.rcr = v,
            (0, 0x0d) => self.tcr = v,
            (0, 0x0e) => self.dcr = v,
            (0, 0x0f) => self.imr = v & 0x7f,

            (1, 0x01..=0x06) => self.par[(reg - 1) as usize] = v,
            (1, 0x07) => self.curr = v,
            (1, 0x08..=0x0f) => self.mar[(reg - 8) as usize] = v,
            _ => {}
        }
    }

    fn transmit(&mut self) {
        self.ensure_ram();
        self.cr &= !CR_TXP;
        let len = (self.tbcr as usize).min(1536);
        let start = (self.tpsr as u16) << 8;
        if len >= 14 && start >= RAM_START {
            let off = (start - RAM_START) as usize;
            if off + len <= RAM_SIZE {
                let mut frame = self.ram[off..off + len].to_vec();
                if frame.len() < 60 {
                    frame.resize(60, 0);
                }
                if self.tx_queue.len() >= MAX_QUEUE {
                    self.tx_queue.pop_front();
                }
                self.tx_queue.push_back(frame);
            }
        }
        self.tsr = TSR_PTX;
        self.isr |= ISR_PTX;
    }

    fn accepts(&self, frame: &[u8]) -> bool {
        if self.rcr & 0x20 != 0 {
            return false; // monitor mode
        }
        if self.rcr & 0x10 != 0 {
            return true; // promiscuous
        }
        let dst = &frame[0..6];
        if dst == self.par {
            return true;
        }
        if dst == [0xff; 6] {
            return self.rcr & 0x04 != 0; // broadcast
        }
        if dst[0] & 1 != 0 {
            return self.rcr & 0x08 != 0; // multicast
        }
        false
    }

    pub fn deliver_rx(&mut self) {
        self.ensure_ram();
        if (self.cr & CR_STA == 0) || (self.cr & CR_STP != 0) {
            return;
        }
        if self.pstart < 0x40 || self.pstop > 0x80 || self.pstop <= self.pstart + 1 {
            return;
        }
        while let Some(frame) = self.rx_queue.front() {
            if !self.accepts(frame) {
                self.rx_queue.pop_front();
                continue;
            }
            let payload_len = frame.len().max(60);
            // DP8390 ring header (4) + frame + 4-byte FCS (NetBSD subtracts 4 header + 4 CRC).
            let total = 4 + payload_len + 4;
            let pages_needed = total.div_ceil(256) as u8;
            let ring_pages = self.pstop - self.pstart;
            let used = if self.curr >= self.bnry {
                self.curr - self.bnry
            } else {
                ring_pages - (self.bnry - self.curr)
            };
            // Keep at least 1 boundary page free so curr != bnry.
            if used + pages_needed >= ring_pages {
                break;
            }
            let frame = self.rx_queue.pop_front().unwrap();
            let is_mcast = frame[0] & 1 != 0;
            let rsr = RSR_PRX | if is_mcast { RSR_PHY } else { 0 };
            let mut next = self.curr + pages_needed;
            if next >= self.pstop {
                next = self.pstart + (next - self.pstop);
            }
            let hdr = [rsr, next, (total & 0xff) as u8, ((total >> 8) & 0xff) as u8];

            let mut page = self.curr;
            let mut pos = 0usize;
            let mut write_byte = |b: u8, ram: &mut [u8], pstart: u8, pstop: u8| {
                let off = ((page as u16) << 8) as usize - RAM_START as usize + pos;
                if off < RAM_SIZE {
                    ram[off] = b;
                }
                pos += 1;
                if pos == 256 {
                    pos = 0;
                    page += 1;
                    if page >= pstop {
                        page = pstart;
                    }
                }
            };
            for &b in &hdr {
                write_byte(b, &mut self.ram, self.pstart, self.pstop);
            }
            for &b in &frame {
                write_byte(b, &mut self.ram, self.pstart, self.pstop);
            }
            for _ in frame.len()..payload_len + 4 {
                write_byte(0, &mut self.ram, self.pstart, self.pstop);
            }

            self.curr = next;
            self.rsr = rsr;
            self.isr |= ISR_PRX;
        }
    }
}
