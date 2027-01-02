//! YM2151 timers (fmgen/fmtimer.cpp), OKI MSM6258 ADPCM (adpcm.c) and the
//! mixer (dswin.c).
//! The timers derive from fmgen, Copyright (C) cisc 1998, 2000; changes
//! (2026): translated to Rust and reduced to the OPM timers.

use crate::fm::Synth;
use std::collections::VecDeque;
use std::sync::LazyLock;

pub const SAMPLE_RATE: u32 = 44100;

const TIMER_STEP: i32 = (1_000_000i64 * 65536 / 62500) as i32;

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Opm {
    pub reg: u8,
    #[serde(with = "crate::state::array")]
    pub regs: [u8; 256],
    status: u8,
    ctrl: u8,
    ta: i32,
    ta_count: i32,
    tb: i32,
    tb_count: i32,
    rem: i32,
    synth: Box<Synth>,
}

impl Default for Opm {
    fn default() -> Self {
        Self {
            reg: 0,
            regs: [0; 256],
            status: 0,
            ctrl: 0,
            ta: 1024 * TIMER_STEP,
            ta_count: 0,
            tb: 256 * TIMER_STEP,
            tb_count: 0,
            rem: 0,
            synth: Box::default(),
        }
    }
}

impl Opm {
    pub(crate) fn valid(&self) -> bool {
        self.ta > 0
            && self.tb > 0
            && (0..10).contains(&self.rem)
            && self.ta_count < 1 << 30
            && self.tb_count < 1 << 30
            && self.synth.valid()
    }

    pub fn status(&self) -> u8 {
        self.status & 3
    }

    pub fn write(&mut self, data: u8) {
        self.regs[self.reg as usize] = data;
        self.synth.write(self.reg, data);
        match self.reg {
            0x10 | 0x11 => {
                let v = ((self.regs[0x10] as i32) << 2) + (self.regs[0x11] & 3) as i32;
                self.ta = (1024 - v) * TIMER_STEP;
            }
            0x12 => self.tb = (256 - data as i32) * TIMER_STEP,
            0x14 => {
                let changed = self.ctrl ^ data;
                self.ctrl = data;
                self.status &= !((data >> 4) & 3);
                if changed & 1 != 0 {
                    self.ta_count = if data & 1 != 0 { self.ta } else { 0 };
                }
                if changed & 2 != 0 {
                    self.tb_count = if data & 2 != 0 { self.tb } else { 0 };
                }
            }
            _ => {}
        }
    }

    fn set_status(&mut self, bit: u8) -> bool {
        if self.status & bit != 0 {
            return false;
        }
        self.status |= bit;
        true
    }

    /// Whether any channel is likely to be heard.
    pub fn audible(&self) -> bool {
        self.synth.audible()
    }

    /// Advances envelopes for `n` samples that will not be heard.
    pub fn skip(&mut self, n: usize) {
        self.synth.skip(n);
    }

    /// Returns the number of interrupt requests raised.
    pub fn timer(&mut self, clock: i32) -> u32 {
        self.rem += clock;
        let us = self.rem / 10;
        self.rem %= 10;
        let mut ints = 0;
        if self.ta_count != 0 {
            self.ta_count -= us << 16;
            if self.ta_count <= 0 {
                self.synth.timer_a();
                while self.ta_count <= 0 {
                    self.ta_count += self.ta;
                }
                if self.ctrl & 4 != 0 && self.set_status(1) {
                    ints += 1;
                }
            }
        }
        if self.tb_count != 0 {
            self.tb_count -= us << 12;
            if self.tb_count <= 0 {
                while self.tb_count <= 0 {
                    self.tb_count += self.tb;
                }
                if self.ctrl & 8 != 0 && self.set_status(2) {
                    ints += 1;
                }
            }
        }
        ints
    }
}

/// ADPCM sample rate times 12.
const ADPCM_CLOCKS: [u32; 8] = [93750, 125000, 187500, 125000, 46875, 62500, 93750, 62500];
const STEP_SHIFT: [i32; 8] = [-1, -1, -1, -1, 2, 4, 6, 8];
/// px68k's default ADPCM volume of 15 out of 16, scaled for the filter.
const ADPCM_GAIN: i32 = 13 * 40;

static STEPS: LazyLock<[i32; 49]> =
    LazyLock::new(|| std::array::from_fn(|i| (16.0 * 1.1f64.powf(i as f64)).floor() as i32));

/// Cubic interpolation between `y[1]` and `y[2]`, with `x` in 0..256.
fn interpolate(y: &[i32; 4], x: i32) -> i32 {
    let a = ((-y[0] + 3 * y[1] - 3 * y[2] + y[3]) * x + 128) / 256 + 3 * (y[0] - 2 * y[1] + y[2]);
    let b = (a * x + 128) / 256 - 2 * y[0] - 3 * y[1] + 6 * y[2] - y[3];
    (b * x + 768) / 1536 + y[1]
}

#[derive(Default, Clone, Copy, serde::Serialize, serde::Deserialize)]
struct Filter {
    x: [i32; 2],
    y: [i32; 2],
    prev: i32,
    /// High-passed output with 16 fractional bits.
    ac: i64,
}

impl Filter {
    /// Starts from a steady level without a thump.
    fn settle(&mut self, v: i32) {
        let x = v * ADPCM_GAIN;
        *self = Self {
            x: [x; 2],
            y: [x / 40; 2],
            prev: x / 40,
            ac: 0,
        };
    }

    fn run(&mut self, v: i32) -> i16 {
        let x = v * ADPCM_GAIN;
        let y = (x + self.x[0] * 2 + self.x[1] + self.y[0] * 157 - self.y[1] * 61) >> 8;
        self.x = [x, self.x[0]];
        self.y = [y, self.y[0]];
        // Remove the DC offset that some ADPCM streams build up (about 14 Hz).
        let ac = self.ac + (((y - self.prev) as i64) << 16);
        self.prev = y;
        self.ac = ac - ac / 512;
        (self.ac >> 16).clamp(-32768, 32767) as i16
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Adpcm {
    playing: bool,
    pan: u8,
    clock: u8,
    counter: u32,
    step: i32,
    level: i32,
    hist: Option<[i32; 4]>,
    phase: u32,
    queue: VecDeque<[i16; 2]>,
    last: [i16; 2],
    filter: [Filter; 2],
    settle: bool,
}

impl Default for Adpcm {
    fn default() -> Self {
        let mut a = Self {
            playing: false,
            pan: 0,
            clock: 0,
            counter: 0,
            step: 0,
            level: 0,
            hist: None,
            phase: 0,
            queue: VecDeque::new(),
            last: [0; 2],
            filter: Default::default(),
            settle: false,
        };
        a.set_pan(0x0b);
        a
    }
}

impl Adpcm {
    pub(crate) fn valid(&self) -> bool {
        (self.clock as usize) < ADPCM_CLOCKS.len()
            && self.counter < 10_000_000
            && (0..49).contains(&self.step)
            && (-2048..2048).contains(&self.level)
            && self
                .hist
                .iter()
                .flatten()
                .all(|v| (-2048..2048).contains(v))
            && self.phase < SAMPLE_RATE * 12
            && self.queue.len() <= 96000
            && self
                .queue
                .iter()
                .chain([&self.last])
                .flatten()
                .all(|v| (-2048..2048).contains(v))
            && self.filter.iter().all(|f| {
                f.x.iter().all(|v| v.abs_diff(0) <= 1 << 22)
                    && f.y
                        .iter()
                        .chain([&f.prev])
                        .all(|v| v.abs_diff(0) <= 1 << 20)
                    && f.ac.abs_diff(0) <= 1 << 40
            })
    }

    pub fn set_pan(&mut self, n: u8) {
        if (self.pan & 0x0c) != (n & 0x0c) {
            self.clock = (self.clock & 4) | ((n >> 2) & 3);
            self.phase = 0;
        }
        self.pan = n;
    }

    pub fn set_clock(&mut self, n: u8) {
        if self.clock & 4 != n {
            self.clock = n | ((self.pan >> 2) & 3);
            self.phase = 0;
        }
    }

    pub fn read(&self, adr: u32) -> u8 {
        match adr {
            0xe92001 if self.playing => 0xc0,
            0xe92001 => 0x40,
            _ => 0,
        }
    }

    pub fn write(&mut self, adr: u32, data: u8) {
        match adr {
            0xe92001 if data & 1 != 0 => self.playing = false,
            0xe92001 if data & 2 != 0 => {
                if !self.playing {
                    self.step = 0;
                    self.level = 0;
                    self.playing = true;
                }
                self.hist = None;
            }
            0xe92003 if self.playing => {
                self.decode(data & 15);
                self.decode(data >> 4);
            }
            _ => {}
        }
    }

    fn decode(&mut self, n: u8) {
        let s = STEPS[self.step as usize] * 8;
        let mut d = s / 8;
        for (bit, div) in [(4, 1), (2, 2), (1, 4)] {
            if n & bit != 0 {
                d += s / div;
            }
        }
        let d = if n & 8 != 0 { -(d / 8) } else { d / 8 };
        self.level = (self.level + d).clamp(-2048, 2047);
        self.step = (self.step + STEP_SHIFT[(n & 7) as usize]).clamp(0, 48);
        let h = match self.hist {
            Some(h) => [h[1], h[2], h[3], self.level],
            None => [self.level; 4],
        };
        self.hist = Some(h);
        let rate = SAMPLE_RATE * 12;
        while self.phase < rate {
            let v = interpolate(&h, (self.phase as u64 * 256 / rate as u64) as i32)
                .clamp(-2048, 2047) as i16;
            if self.queue.len() < 96000 {
                self.queue.push_back([
                    if self.pan & 1 == 0 { v } else { 0 },
                    if self.pan & 2 == 0 { v } else { 0 },
                ]);
            }
            self.phase += ADPCM_CLOCKS[self.clock as usize];
        }
        self.phase -= rate;
    }

    /// Number of DMA bytes consumed during `clock` ticks.
    pub fn advance(&mut self, clock: i32) -> u32 {
        self.counter += (ADPCM_CLOCKS[self.clock as usize] / 24) * clock.max(0) as u32;
        let n = self.counter / 10_000_000;
        self.counter %= 10_000_000;
        n
    }

    pub fn playing(&self) -> bool {
        self.playing && self.pan & 3 != 3
    }

    /// Whether the output is about to run out of decoded samples.
    pub fn starved(&self, n: usize) -> bool {
        self.playing && self.queue.len() < n
    }

    /// Whether enough samples are buffered to skip a paced DMA fetch.
    pub fn buffered(&self) -> bool {
        self.queue.len() > 64
    }

    pub fn flush(&mut self) {
        self.queue.clear();
        self.last = [0; 2];
        self.filter = Default::default();
        self.settle = self.playing;
    }

    fn fill(&mut self, buf: &mut [i16]) {
        for out in buf.as_chunks_mut::<2>().0 {
            if let Some(s) = self.queue.pop_front() {
                self.last = s;
                if std::mem::take(&mut self.settle) {
                    for (f, &v) in self.filter.iter_mut().zip(&s) {
                        f.settle(v as i32);
                    }
                }
            }
            for ((o, f), &v) in out.iter_mut().zip(&mut self.filter).zip(&self.last) {
                *o = f.run(v as i32);
            }
        }
    }
}

/// Collects interleaved stereo samples at `SAMPLE_RATE`.
#[derive(Default, serde::Serialize, serde::Deserialize)]
pub struct Mixer {
    #[serde(skip)]
    pub enabled: bool,
    #[serde(skip)]
    pub buf: Vec<i16>,
    acc: u32,
}

impl Mixer {
    pub(crate) fn valid(&self) -> bool {
        self.acc < 10_000_000
    }

    /// Number of samples due after `clock` ticks.
    pub fn due(&mut self, clock: i32) -> usize {
        self.acc += SAMPLE_RATE * clock.max(0) as u32;
        let n = self.acc / 10_000_000;
        self.acc %= 10_000_000;
        n as usize
    }

    pub fn generate(&mut self, n: usize, opm: &mut Opm, adpcm: &mut Adpcm) {
        // Drop old audio when nobody is listening.
        if self.buf.len() > SAMPLE_RATE as usize {
            self.buf.clear();
        }
        let at = self.buf.len();
        self.buf.resize(at + n * 2, 0);
        let out = &mut self.buf[at..];
        adpcm.fill(out);
        opm.synth.mix(out);
    }
}
