//! MC68901 MFP and the keyboard receive buffer (mfp.c, keyboard.c).

use crate::irq::{AUTOVECTOR, Irq};
use std::collections::VecDeque;

pub const GPIP: usize = 0;
pub const AER: usize = 1;
pub const IERA: usize = 3;
pub const IERB: usize = 4;
pub const IPRA: usize = 5;
pub const IPRB: usize = 6;
pub const ISRA: usize = 7;
pub const ISRB: usize = 8;
pub const IMRA: usize = 9;
pub const IMRB: usize = 10;
pub const VR: usize = 11;
pub const TACR: usize = 12;
pub const TCDCR: usize = 14;
pub const TADR: usize = 15;
pub const TDDR: usize = 18;
pub const RSR: usize = 21;
pub const TSR: usize = 22;
pub const UDR: usize = 23;

/// Timer period in 10 MHz clocks for each prescaler setting.
pub const PRESCALER: [i32; 8] = [1, 10, 25, 40, 125, 160, 250, 500];
const TIMER_INT: [u8; 4] = [2, 7, 10, 11];
const KEY_BUF: usize = 127;

const INIT: [u8; 24] = [
    0x7b, 0x06, 0x00, 0x18, 0x3e, 0x00, 0x00, 0x00, 0x00, 0x18, 0x3e, 0x40, 0x08, 0x01, 0x77, 0x01,
    0x0d, 0xc8, 0x14, 0x00, 0x88, 0x01, 0x81, 0x00,
];

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Mfp {
    pub regs: [u8; 24],
    reload: [u8; 4],
    tick: [i32; 4],
    last_key: u8,
    key_pending: bool,
    keys: VecDeque<u8>,
}

impl Default for Mfp {
    fn default() -> Self {
        Self {
            regs: INIT,
            reload: [0; 4],
            tick: [0; 4],
            last_key: 0,
            key_pending: false,
            keys: VecDeque::new(),
        }
    }
}

impl Mfp {
    pub(crate) fn valid(&self) -> bool {
        self.tick.iter().all(|t| (0..1000).contains(t)) && self.keys.len() <= KEY_BUF
    }

    pub fn reset(&mut self) {
        // px68k keeps the reload values and the last key across a reset.
        self.regs = INIT;
        self.tick = [0; 4];
        self.keys.clear();
        self.key_pending = false;
    }

    fn active(&self, bank: usize) -> u8 {
        self.regs[IPRA + bank] & self.regs[IMRA + bank] & !self.regs[ISRA + bank]
    }

    fn recheck(&self, irq: &mut Irq) {
        if self.active(0) | self.active(1) != 0 {
            irq.raise(6);
        } else {
            irq.clear(6);
        }
    }

    /// `n` counts from the top: 0 is GPIP7 (channel 15), 15 is GPIP0.
    pub fn int(&mut self, n: u8, irq: &mut Irq) {
        let bank = (n >> 3) as usize & 1;
        let flag = 0x80 >> (n & 7);
        if self.regs[IERA + bank] & flag != 0 {
            self.regs[IPRA + bank] |= flag;
            if self.active(bank) & flag != 0 {
                irq.raise(6);
            }
        }
    }

    pub fn ack(&mut self, irq: &mut Irq) -> u32 {
        for bank in 0..2 {
            let active = self.active(bank);
            if active == 0 {
                continue;
            }
            let bit = 7 - active.leading_zeros() as u8;
            let flag = 1 << bit;
            self.regs[IPRA + bank] &= !flag;
            if self.regs[VR] & 8 != 0 {
                self.regs[ISRA + bank] |= flag;
            }
            self.recheck(irq);
            let chan = if bank == 0 { 8 + bit } else { bit };
            return ((self.regs[VR] & 0xf0) | chan) as u32;
        }
        AUTOVECTOR
    }

    pub fn read(&mut self, adr: u32, gpip: u8) -> u8 {
        if adr > 0xe8802f {
            return 0;
        }
        if adr & 1 == 0 {
            return 0xff;
        }
        let reg = ((adr & 0x3f) >> 1) as usize;
        match reg {
            GPIP => gpip,
            UDR => {
                self.key_pending = false;
                self.last_key
            }
            RSR => {
                if self.keys.is_empty() {
                    self.regs[reg] | 0x80
                } else {
                    self.regs[reg] & 0x7f
                }
            }
            _ => self.regs[reg],
        }
    }

    pub fn write(&mut self, adr: u32, data: u8, irq: &mut Irq) {
        if adr > 0xe8802f || adr & 1 == 0 {
            return;
        }
        let reg = ((adr & 0x3f) >> 1) as usize;
        match reg {
            IERA | IERB => {
                self.regs[reg] = data;
                self.regs[reg + 2] &= data;
                self.recheck(irq);
            }
            IPRA | IPRB | ISRA | ISRB => {
                self.regs[reg] &= data;
                self.recheck(irq);
            }
            IMRA | IMRB => {
                self.regs[reg] = data;
                self.recheck(irq);
            }
            TADR..=TDDR => {
                self.reload[reg - TADR] = data;
                self.regs[reg] = data;
            }
            TSR => self.regs[reg] = data | 0x80,
            UDR => {}
            _ => self.regs[reg] = data,
        }
    }

    /// Advance the delay-mode timers by `clock` ticks of the 10 MHz base clock.
    pub fn timer(&mut self, clock: i32, irq: &mut Irq) {
        for (chan, &irq_no) in TIMER_INT.iter().enumerate() {
            let mode = match chan {
                2 => self.regs[TCDCR] >> 4,
                3 => self.regs[TCDCR],
                _ => self.regs[TACR + chan],
            };
            if (chan == 0 && mode & 8 != 0) || mode & 7 == 0 {
                continue;
            }
            let period = PRESCALER[(mode & 7) as usize];
            self.tick[chan] += clock;
            while self.tick[chan] >= period {
                self.tick[chan] -= period;
                let r = &mut self.regs[TADR + chan];
                *r = r.wrapping_sub(1);
                if *r == 0 {
                    *r = self.reload[chan];
                    self.int(irq_no, irq);
                }
            }
        }
    }

    /// Timer A in event-count mode, driven by V-DISP once per scanline.
    pub fn timer_a(&mut self, vline: i32, vstart: i32, vend: i32, total: i32, irq: &mut Irq) {
        if self.regs[TACR] & 15 != 8 {
            return;
        }
        let edge = if self.regs[AER] & 0x10 != 0 {
            vstart
        } else if vend >= total {
            total - 1
        } else {
            vend
        };
        if vline == edge {
            self.regs[TADR] = self.regs[TADR].wrapping_sub(1);
        }
        if self.regs[TADR] == 0 {
            self.regs[TADR] = self.reload[0];
            self.int(2, irq);
        }
    }

    pub fn send_key(&mut self, code: u8, down: bool) {
        if code != 0 && self.keys.len() < KEY_BUF {
            self.keys.push_back(code | if down { 0 } else { 0x80 });
        }
    }

    pub fn keyboard_int(&mut self, irq: &mut Irq) {
        if self.key_pending {
            return;
        }
        match self.keys.pop_front() {
            Some(k) => {
                self.last_key = k;
                self.key_pending = true;
                self.int(3, irq);
            }
            None => self.last_key = 0,
        }
    }
}
