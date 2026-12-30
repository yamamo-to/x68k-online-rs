//! RP5C15 real-time clock (rtc.c).

use crate::irq::Irq;
use crate::mfp::Mfp;

pub const CLOCK_HZ: i32 = 10_000_000;

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Rtc {
    regs: [[u8; 16]; 2],
    timer1: i32,
    timer16: i32,
    /// Local wall-clock time in seconds since 1970-01-01.
    pub now: i64,
    sub: i32,
}

impl Default for Rtc {
    fn default() -> Self {
        let mut regs = [[0; 16]; 2];
        regs[0][15] = 0x0c;
        Self {
            regs,
            timer1: 0,
            timer16: 0,
            now: 1_798_588_800,
            sub: 0,
        }
    }
}

pub struct Civil {
    pub year: i32,
    pub month: u8,
    pub day: u8,
    pub wday: u8,
    pub hour: u8,
    pub min: u8,
    pub sec: u8,
}

pub fn civil(t: i64) -> Civil {
    let days = t.div_euclid(86400);
    let s = t.rem_euclid(86400);
    // Howard Hinnant's days-to-civil conversion.
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u8;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u8;
    let year = (yoe + era * 400 + (month <= 2) as i64) as i32;
    Civil {
        year,
        month,
        day,
        wday: (days + 4).rem_euclid(7) as u8,
        hour: (s / 3600) as u8,
        min: (s / 60 % 60) as u8,
        sec: (s % 60) as u8,
    }
}

impl Rtc {
    pub(crate) fn valid(&self) -> bool {
        [self.timer1, self.timer16, self.sub]
            .iter()
            .all(|t| (0..CLOCK_HZ * 2).contains(t))
            && (0..1 << 40).contains(&self.now)
    }

    pub fn reset(&mut self) {
        *self = Self {
            now: self.now,
            sub: self.sub,
            timer1: self.timer1,
            timer16: self.timer16,
            ..Self::default()
        };
    }

    pub fn read(&self, adr: u32) -> u8 {
        let adr = adr & 0x1f;
        if adr & 1 == 0 {
            return 0;
        }
        let c = civil(self.now);
        let y = (c.year - 1980).max(0);
        match adr >> 1 {
            0 => c.sec % 10,
            1 => c.sec / 10,
            2 => c.min % 10,
            3 => c.min / 10,
            4 => c.hour % 10,
            5 => c.hour / 10,
            6 => c.wday,
            7 => c.day % 10,
            8 => c.day / 10,
            9 => c.month % 10,
            10 => c.month / 10,
            11 => (y % 10) as u8,
            12 => ((y / 10) & 0xf) as u8,
            r => self.regs[0][r as usize],
        }
    }

    pub fn write(&mut self, adr: u32, data: u8) {
        let r = match adr {
            0xe8a01b => 13,
            0xe8a01f => 15,
            _ => return,
        };
        self.regs[0][r] = data & 0x0c;
        self.regs[1][r] = data & 0x0c;
    }

    pub fn timer(&mut self, clock: i32, mfp: &mut Mfp, irq: &mut Irq) {
        self.timer1 += clock;
        self.timer16 += clock;
        self.sub += clock;
        if self.sub >= CLOCK_HZ {
            self.sub -= CLOCK_HZ;
            self.now += 1;
        }
        if self.timer1 >= CLOCK_HZ {
            if self.regs[0][15] & 8 == 0 {
                mfp.int(15, irq);
            }
            self.timer1 -= CLOCK_HZ;
        }
        if self.timer16 >= CLOCK_HZ / 16 {
            if self.regs[0][15] & 4 == 0 {
                mfp.int(15, irq);
            }
            self.timer16 -= CLOCK_HZ / 16;
        }
    }
}
