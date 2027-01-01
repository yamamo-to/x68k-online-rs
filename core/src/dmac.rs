//! HD63450 DMA controller (dmac.c).

use crate::bus::Bus;
use crate::irq::{AUTOVECTOR, Irq};

#[derive(Clone, Copy, Default, Debug)]
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Channel {
    pub csr: u8,
    pub cer: u8,
    dcr: u8,
    ocr: u8,
    scr: u8,
    ccr: u8,
    pub mtc: u16,
    pub mar: u32,
    dar: u32,
    btc: u16,
    bar: u32,
    niv: u8,
    eiv: u8,
    mfc: u8,
    cpr: u8,
    dfc: u8,
    bfc: u8,
    gcr: u8,
}

#[derive(Default)]
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Dmac {
    pub ch: [Channel; 4],
    int_ch: u8,
    last_int: usize,
    pub lr_timing: u8,
    /// Disk bytes moved since the host last looked.
    #[serde(skip)]
    pub moved: u32,
}

fn set16(r: &mut u16, off: u32, d: u8) {
    let s = if off & 1 == 0 { 8 } else { 0 };
    *r = (*r & !(0xff << s)) | ((d as u16) << s);
}

fn set24(r: &mut u32, off: u32, d: u8) {
    match off & 3 {
        0 => {}
        1 => *r = (*r & 0xffff) | ((d as u32) << 16),
        2 => *r = (*r & 0x00ff00ff) | ((d as u32) << 8),
        _ => *r = (*r & 0x00ffff00) | d as u32,
    }
}

fn get(r: u32, off: u32) -> u8 {
    (r >> (8 * (3 - (off & 3)))) as u8
}

fn step(a: u32, bits: u8, n: u32) -> u32 {
    if bits & 1 != 0 {
        a.wrapping_add(n)
    } else if bits & 2 != 0 {
        a.wrapping_sub(n)
    } else {
        a
    }
}

impl Dmac {
    pub(crate) fn valid(&self) -> bool {
        self.last_int < 4
    }

    fn int(&mut self, ch: usize, irq: &mut Irq) {
        if self.ch[ch].ccr & 8 != 0 {
            self.int_ch |= 1 << ch;
            irq.raise(3);
        }
    }

    fn err(&mut self, ch: usize, code: u8, irq: &mut Irq) {
        let c = &mut self.ch[ch];
        c.cer = code;
        c.csr = (c.csr | 0x10) & 0xf7;
        c.ccr &= 0x7f;
        self.int(ch, irq);
    }

    pub fn ack(&mut self, irq: &mut Irq) -> u32 {
        let mut ret = AUTOVECTOR;
        for k in 0..4 {
            let i = (self.last_int + k) & 3;
            if self.int_ch & (1 << i) != 0 {
                let c = &self.ch[i];
                ret = if c.csr & 0x10 != 0 { c.eiv } else { c.niv } as u32;
                self.int_ch &= !(1 << i);
                self.last_int = i;
                break;
            }
        }
        if self.int_ch != 0 {
            irq.raise(3);
        }
        ret
    }

    pub fn read(&mut self, adr: u32) -> u8 {
        if adr >= 0xe84100 {
            return 0;
        }
        let off = adr & 0x3f;
        let ch = ((adr >> 6) & 3) as usize;
        let c = &mut self.ch[ch];
        match off {
            0x00 => {
                if ch == 2 {
                    c.csr = (c.csr & 0xfe) | (self.lr_timing & 1);
                }
                c.csr
            }
            0x01 => c.cer,
            0x04 => c.dcr,
            0x05 => c.ocr,
            0x06 => c.scr,
            0x07 => c.ccr,
            0x0a | 0x0b => get(c.mtc as u32, off),
            0x0c..=0x0f => get(c.mar, off),
            0x14..=0x17 => get(c.dar, off),
            0x1a | 0x1b => get(c.btc as u32, off),
            0x1c..=0x1f => get(c.bar, off),
            0x25 => c.niv,
            0x27 => c.eiv,
            0x29 => c.mfc,
            0x2d => c.cpr,
            0x31 => c.dfc,
            0x39 => c.bfc,
            0x3f => c.gcr,
            _ => 0,
        }
    }
}

impl Bus {
    fn dma_err(&mut self, ch: usize, code: u8) {
        self.dma.err(ch, code, &mut self.irq);
    }

    fn dma_int(&mut self, ch: usize) {
        self.dma.int(ch, &mut self.irq);
    }

    pub fn dma_write(&mut self, adr: u32, data: u8) {
        if adr >= 0xe84100 {
            return;
        }
        let off = adr & 0x3f;
        let ch = ((adr >> 6) & 3) as usize;
        let c = &mut self.dma.ch[ch];
        match off {
            0x00 => c.csr &= !data | 0x09,
            0x01 => c.cer &= !data,
            0x04 => c.dcr = data,
            0x05 => c.ocr = data,
            0x06 => c.scr = data,
            0x07 => self.dma_control(ch, data),
            0x0a | 0x0b => set16(&mut c.mtc, off, data),
            0x0c..=0x0f => set24(&mut c.mar, off, data),
            0x14..=0x17 => set24(&mut c.dar, off, data),
            0x1a | 0x1b => set16(&mut c.btc, off, data),
            0x1c..=0x1f => set24(&mut c.bar, off, data),
            0x25 => c.niv = data,
            0x27 => c.eiv = data,
            0x29 => c.mfc = data,
            0x2d => c.cpr = data,
            0x31 => c.dfc = data,
            0x39 => c.bfc = data,
            0x3f if ch == 3 => c.gcr = data,
            _ => {}
        }
    }

    fn dma_control(&mut self, ch: usize, data: u8) {
        let c = &mut self.dma.ch[ch];
        let old = c.ccr;
        c.ccr = (data & 0xef) | (old & 0x80);
        if data & 0x10 != 0 && c.ccr & 0x80 != 0 {
            return self.dma_err(ch, 0x11);
        }
        if data & 0x20 != 0 {
            return;
        }
        if data & 0x80 != 0 {
            if old & 0x20 != 0 {
                c.csr |= 8;
                self.dma_exec(ch);
            } else {
                if c.csr & 0xf8 != 0 {
                    return self.dma_err(ch, 0x02);
                }
                c.csr |= 8;
                if c.ocr & 8 != 0 {
                    let saved = self.fault;
                    self.dma_load_chain(ch);
                    self.fault = saved;
                    let c = &mut self.dma.ch[ch];
                    c.mar &= 0xffffff;
                    if c.ocr & 4 == 0 && c.btc == 0 {
                        return self.dma_err(ch, 0x0f);
                    }
                }
                if self.dma.ch[ch].mtc == 0 {
                    return self.dma_err(ch, 0x0d);
                }
                self.dma.ch[ch].cer = 0;
                self.dma_exec(ch);
            }
        }
        let c = &mut self.dma.ch[ch];
        if data & 0x40 != 0 && c.mtc == 0 {
            if c.ccr & 0x80 == 0 || c.ccr & 0x40 != 0 {
                return self.dma_err(ch, 0x02);
            }
            if c.ocr & 8 != 0 {
                return self.dma_err(ch, 0x01);
            }
            c.mar = std::mem::take(&mut c.bar);
            c.mtc = std::mem::take(&mut c.btc);
            c.csr |= 8;
            if c.mar == 0 {
                c.csr |= 0x40;
                return self.dma_int(ch);
            }
            if c.mtc == 0 {
                return self.dma_err(ch, 0x0d);
            }
            c.ccr &= 0xbf;
            self.dma_exec(ch);
        }
    }

    fn dma_load_chain(&mut self, ch: usize) {
        let bar = self.dma.ch[ch].bar;
        let mar = self.dma_read(bar, 4);
        let mtc = self.dma_read(bar.wrapping_add(4), 2) as u16;
        let next = if self.dma.ch[ch].ocr & 4 != 0 {
            self.dma_read(bar.wrapping_add(6), 4)
        } else {
            bar.wrapping_add(6)
        };
        let c = &mut self.dma.ch[ch];
        c.mar = mar;
        c.mtc = mtc;
        c.bar = next;
    }

    fn dma_read(&mut self, adr: u32, size: u32) -> u32 {
        if size > 1 && adr & 1 != 0 {
            self.fault = 3;
            return 0;
        }
        (0..size).fold(0, |v, i| (v << 8) | self.rd8(adr.wrapping_add(i)) as u32)
    }

    fn dma_store(&mut self, adr: u32, size: u32, v: u32) {
        if size > 1 && adr & 1 != 0 {
            self.fault |= 4;
            return;
        }
        for i in 0..size {
            if self.fault & 7 == 0 {
                self.wr8(adr.wrapping_add(i), (v >> (8 * (size - 1 - i))) as u8);
            }
        }
    }

    fn dma_ready(&self, ch: usize) -> bool {
        match ch {
            0 => self.fdc.data_ready(),
            1 => self.sasi.data_ready(),
            3 => true,
            _ => false,
        }
    }

    pub fn dma_exec(&mut self, ch: usize) {
        if self.dma.ch[ch].csr & 8 == 0 {
            return;
        }
        let saved = self.fault;
        self.dma_run(ch);
        self.fault = saved;
    }

    /// Moves up to `n` more bytes of a floppy transfer.
    pub fn dma_hurry(&mut self, n: u32) {
        let c = &self.dma.ch[0];
        if c.csr & 8 == 0 || c.ocr & 3 != 2 {
            return;
        }
        for _ in 0..n {
            if self.dma.ch[0].csr & 8 == 0 || !self.fdc.plain_transfer() {
                return;
            }
            self.dma_exec(0);
        }
    }

    /// Moves up to `n` bytes of a hard disk transfer.
    pub fn dma_hdd(&mut self, n: u32) {
        for _ in 0..n {
            let c = &self.dma.ch[1];
            if c.csr & 8 == 0 || c.ocr & 3 != 2 || !self.sasi.data_ready() {
                return;
            }
            self.dma_exec(1);
        }
    }

    fn dma_run(&mut self, ch: usize) {
        let from_dev = self.dma.ch[ch].ocr & 0x80 != 0;
        // A self-referencing link chain would otherwise never return.
        let mut budget = 1 << 22;
        loop {
            let c = self.dma.ch[ch];
            if c.csr & 0x88 != 8
                || c.ccr & 0x20 != 0
                || c.mtc == 0
                || (c.ocr & 3 == 2 && !self.dma_ready(ch))
                || budget == 0
            {
                return;
            }
            budget -= 1;
            if ch == 0 {
                self.dma.moved = self.dma.moved.saturating_add(1);
            }
            self.fault = 0;
            let (count, size, dstep) = match ((c.ocr >> 4) & 3) + ((c.dcr >> 1) & 4) {
                0 | 3 => (1, 1, 2),
                1 => (2, 1, 2),
                2 => (4, 1, 2),
                4 => (1, 1, 1),
                5 => (1, 2, 2),
                6 => (1, 4, 4),
                _ => (0, 1, 0),
            };
            for _ in 0..count {
                let (m, d) = (self.dma.ch[ch].mar, self.dma.ch[ch].dar);
                let (src, dst) = if from_dev { (d, m) } else { (m, d) };
                let v = self.dma_read(src, size);
                self.dma_store(dst, size, v);
                let cur = &mut self.dma.ch[ch];
                cur.mar = step(cur.mar, (c.scr >> 2) & 3, size);
                cur.dar = step(cur.dar, c.scr & 3, dstep);
            }
            if self.fault != 0 {
                let code = match (self.fault, from_dev) {
                    (1, true) | (2, false) => 0x0a,
                    (1, false) | (2, true) => 0x09,
                    (3, true) | (4, false) => 0x06,
                    (3, false) | (4, true) => 0x05,
                    _ => return,
                };
                return self.dma_err(ch, code);
            }
            self.dma.ch[ch].mtc = self.dma.ch[ch].mtc.wrapping_sub(1);
            if self.dma.ch[ch].mtc == 0 {
                let c = self.dma.ch[ch];
                if c.ocr & 8 != 0 {
                    let more = if c.ocr & 4 != 0 {
                        c.bar != 0
                    } else {
                        self.dma.ch[ch].btc = c.btc.wrapping_sub(1);
                        self.dma.ch[ch].btc != 0
                    };
                    if more {
                        self.dma_load_chain(ch);
                        if self.fault != 0 {
                            let code = if self.fault == 1 { 0x0b } else { 0x07 };
                            return self.dma_err(ch, code);
                        }
                        if self.dma.ch[ch].mtc == 0 {
                            return self.dma_err(ch, 0x0d);
                        }
                    }
                } else if c.ccr & 0x40 != 0 {
                    self.dma.ch[ch].csr |= 0x40;
                    self.dma_int(ch);
                    let c = &mut self.dma.ch[ch];
                    if c.bar != 0 {
                        c.mar = std::mem::take(&mut c.bar);
                        c.mtc = std::mem::take(&mut c.btc);
                        c.csr |= 8;
                        if c.mtc == 0 {
                            return self.dma_err(ch, 0x0d);
                        }
                        c.ccr &= 0xbf;
                    }
                }
                let c = &mut self.dma.ch[ch];
                if c.mtc == 0 {
                    c.csr = (c.csr | 0x80) & 0xf7;
                    self.dma_int(ch);
                    if ch == 0 {
                        self.fdc.tc(&mut self.irq);
                    }
                }
            }
            if self.dma.ch[ch].ocr & 3 != 1 {
                return;
            }
        }
    }
}
