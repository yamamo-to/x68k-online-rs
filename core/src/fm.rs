//! YM2151 FM synthesis (fmgen/fmgen.cpp, fmgen/opm.cpp).
//! Ported to Rust from fmgen, Copyright (C) cisc 1998, 2003.
//! Changes (2026): translated from C++ to Rust, keeping only the OPM
//! (YM2151) parts; the output rate is fixed at 44100 Hz; tables are built
//! once; state can be serialized. See licenses/fmgen-readme.txt.

use std::f64::consts::PI;
use std::sync::LazyLock;

/// Chip samples (62500 Hz) per output sample (44100 Hz), in 1/128 units.
const RATIO: u32 = ((62500 << 7) + 22050) / 44100;
const EG_BOTTOM: i32 = 955;
const EG_PERIOD: i32 = (2047 * 3) << 7;
const EG_SPEED: [i32; 16] = [
    1, 2, 4, 8, 16, 32, 64, 128, 256, 512, 1024, 2047, 2047, 2047, 2047, 2047,
];
const FEEDBACK: [u32; 8] = [31, 7, 6, 5, 4, 3, 2, 1];
const KEY_CODE: [u32; 16] = [
    5197, 5506, 5833, 6180, 6180, 6547, 6937, 7349, 7349, 7786, 8249, 8740, 8740, 9259, 9810, 10394,
];
/// Routing used when the fourth operator outputs noise.
const ROUTE: [[usize; 6]; 8] = [
    [0, 1, 1, 2, 2, 3],
    [1, 0, 0, 1, 1, 2],
    [1, 1, 1, 0, 0, 2],
    [0, 1, 2, 1, 1, 2],
    [0, 1, 2, 2, 2, 1],
    [0, 1, 0, 1, 0, 1],
    [0, 1, 2, 1, 2, 1],
    [1, 0, 1, 0, 1, 0],
];

const DETUNE: [i8; 96] = [
    0, 0, 0, 0, 2, 2, 2, 2, 2, 2, 2, 2, 4, 4, 4, 4, 4, 6, 6, 6, 8, 8, 8, 10, 10, 12, 12, 14, 16,
    16, 16, 16, 2, 2, 2, 2, 4, 4, 4, 4, 4, 6, 6, 6, 8, 8, 8, 10, 10, 12, 12, 14, 16, 16, 18, 20,
    22, 24, 26, 28, 32, 32, 32, 32, 4, 4, 4, 4, 4, 6, 6, 6, 8, 8, 8, 10, 10, 12, 12, 14, 16, 16,
    18, 20, 22, 24, 26, 28, 32, 34, 38, 40, 44, 44, 44, 44,
];

const DECAY: [[i8; 8]; 64] = [
    [0, 0, 0, 0, 0, 0, 0, 0],
    [0, 0, 0, 0, 0, 0, 0, 0],
    [1, 1, 1, 1, 1, 1, 1, 1],
    [1, 1, 1, 1, 1, 1, 1, 1],
    [1, 1, 1, 1, 1, 1, 1, 1],
    [1, 1, 1, 1, 1, 1, 1, 1],
    [1, 1, 1, 0, 1, 1, 1, 0],
    [1, 1, 1, 0, 1, 1, 1, 0],
    [1, 0, 1, 0, 1, 0, 1, 0],
    [1, 1, 1, 0, 1, 0, 1, 0],
    [1, 1, 1, 0, 1, 1, 1, 0],
    [1, 1, 1, 1, 1, 1, 1, 0],
    [1, 0, 1, 0, 1, 0, 1, 0],
    [1, 1, 1, 0, 1, 0, 1, 0],
    [1, 1, 1, 0, 1, 1, 1, 0],
    [1, 1, 1, 1, 1, 1, 1, 0],
    [1, 0, 1, 0, 1, 0, 1, 0],
    [1, 1, 1, 0, 1, 0, 1, 0],
    [1, 1, 1, 0, 1, 1, 1, 0],
    [1, 1, 1, 1, 1, 1, 1, 0],
    [1, 0, 1, 0, 1, 0, 1, 0],
    [1, 1, 1, 0, 1, 0, 1, 0],
    [1, 1, 1, 0, 1, 1, 1, 0],
    [1, 1, 1, 1, 1, 1, 1, 0],
    [1, 0, 1, 0, 1, 0, 1, 0],
    [1, 1, 1, 0, 1, 0, 1, 0],
    [1, 1, 1, 0, 1, 1, 1, 0],
    [1, 1, 1, 1, 1, 1, 1, 0],
    [1, 0, 1, 0, 1, 0, 1, 0],
    [1, 1, 1, 0, 1, 0, 1, 0],
    [1, 1, 1, 0, 1, 1, 1, 0],
    [1, 1, 1, 1, 1, 1, 1, 0],
    [1, 0, 1, 0, 1, 0, 1, 0],
    [1, 1, 1, 0, 1, 0, 1, 0],
    [1, 1, 1, 0, 1, 1, 1, 0],
    [1, 1, 1, 1, 1, 1, 1, 0],
    [1, 0, 1, 0, 1, 0, 1, 0],
    [1, 1, 1, 0, 1, 0, 1, 0],
    [1, 1, 1, 0, 1, 1, 1, 0],
    [1, 1, 1, 1, 1, 1, 1, 0],
    [1, 0, 1, 0, 1, 0, 1, 0],
    [1, 1, 1, 0, 1, 0, 1, 0],
    [1, 1, 1, 0, 1, 1, 1, 0],
    [1, 1, 1, 1, 1, 1, 1, 0],
    [1, 0, 1, 0, 1, 0, 1, 0],
    [1, 1, 1, 0, 1, 0, 1, 0],
    [1, 1, 1, 0, 1, 1, 1, 0],
    [1, 1, 1, 1, 1, 1, 1, 0],
    [1, 1, 1, 1, 1, 1, 1, 1],
    [2, 1, 1, 1, 2, 1, 1, 1],
    [2, 1, 2, 1, 2, 1, 2, 1],
    [2, 2, 2, 1, 2, 2, 2, 1],
    [2, 2, 2, 2, 2, 2, 2, 2],
    [4, 2, 2, 2, 4, 2, 2, 2],
    [4, 2, 4, 2, 4, 2, 4, 2],
    [4, 4, 4, 2, 4, 4, 4, 2],
    [4, 4, 4, 4, 4, 4, 4, 4],
    [8, 4, 4, 4, 8, 4, 4, 4],
    [8, 4, 8, 4, 8, 4, 8, 4],
    [8, 8, 8, 4, 8, 8, 8, 4],
    [16, 16, 16, 16, 16, 16, 16, 16],
    [16, 16, 16, 16, 16, 16, 16, 16],
    [16, 16, 16, 16, 16, 16, 16, 16],
    [16, 16, 16, 16, 16, 16, 16, 16],
];

const ATTACK: [[i8; 8]; 64] = [
    [-1, -1, -1, -1, -1, -1, -1, -1],
    [-1, -1, -1, -1, -1, -1, -1, -1],
    [4, 4, 4, 4, 4, 4, 4, 4],
    [4, 4, 4, 4, 4, 4, 4, 4],
    [4, 4, 4, 4, 4, 4, 4, 4],
    [4, 4, 4, 4, 4, 4, 4, 4],
    [4, 4, 4, -1, 4, 4, 4, -1],
    [4, 4, 4, -1, 4, 4, 4, -1],
    [4, -1, 4, -1, 4, -1, 4, -1],
    [4, 4, 4, -1, 4, -1, 4, -1],
    [4, 4, 4, -1, 4, 4, 4, -1],
    [4, 4, 4, 4, 4, 4, 4, -1],
    [4, -1, 4, -1, 4, -1, 4, -1],
    [4, 4, 4, -1, 4, -1, 4, -1],
    [4, 4, 4, -1, 4, 4, 4, -1],
    [4, 4, 4, 4, 4, 4, 4, -1],
    [4, -1, 4, -1, 4, -1, 4, -1],
    [4, 4, 4, -1, 4, -1, 4, -1],
    [4, 4, 4, -1, 4, 4, 4, -1],
    [4, 4, 4, 4, 4, 4, 4, -1],
    [4, -1, 4, -1, 4, -1, 4, -1],
    [4, 4, 4, -1, 4, -1, 4, -1],
    [4, 4, 4, -1, 4, 4, 4, -1],
    [4, 4, 4, 4, 4, 4, 4, -1],
    [4, -1, 4, -1, 4, -1, 4, -1],
    [4, 4, 4, -1, 4, -1, 4, -1],
    [4, 4, 4, -1, 4, 4, 4, -1],
    [4, 4, 4, 4, 4, 4, 4, -1],
    [4, -1, 4, -1, 4, -1, 4, -1],
    [4, 4, 4, -1, 4, -1, 4, -1],
    [4, 4, 4, -1, 4, 4, 4, -1],
    [4, 4, 4, 4, 4, 4, 4, -1],
    [4, -1, 4, -1, 4, -1, 4, -1],
    [4, 4, 4, -1, 4, -1, 4, -1],
    [4, 4, 4, -1, 4, 4, 4, -1],
    [4, 4, 4, 4, 4, 4, 4, -1],
    [4, -1, 4, -1, 4, -1, 4, -1],
    [4, 4, 4, -1, 4, -1, 4, -1],
    [4, 4, 4, -1, 4, 4, 4, -1],
    [4, 4, 4, 4, 4, 4, 4, -1],
    [4, -1, 4, -1, 4, -1, 4, -1],
    [4, 4, 4, -1, 4, -1, 4, -1],
    [4, 4, 4, -1, 4, 4, 4, -1],
    [4, 4, 4, 4, 4, 4, 4, -1],
    [4, -1, 4, -1, 4, -1, 4, -1],
    [4, 4, 4, -1, 4, -1, 4, -1],
    [4, 4, 4, -1, 4, 4, 4, -1],
    [4, 4, 4, 4, 4, 4, 4, -1],
    [4, 4, 4, 4, 4, 4, 4, 4],
    [3, 4, 4, 4, 3, 4, 4, 4],
    [3, 4, 3, 4, 3, 4, 3, 4],
    [3, 3, 3, 4, 3, 3, 3, 4],
    [3, 3, 3, 3, 3, 3, 3, 3],
    [2, 3, 3, 3, 2, 3, 3, 3],
    [2, 3, 2, 3, 2, 3, 2, 3],
    [2, 2, 2, 3, 2, 2, 2, 3],
    [2, 2, 2, 2, 2, 2, 2, 2],
    [1, 2, 2, 2, 1, 2, 2, 2],
    [1, 2, 1, 2, 1, 2, 1, 2],
    [1, 1, 1, 2, 1, 1, 1, 2],
    [0, 0, 0, 0, 0, 0, 0, 0],
    [0, 0, 0, 0, 0, 0, 0, 0],
    [0, 0, 0, 0, 0, 0, 0, 0],
    [0, 0, 0, 0, 0, 0, 0, 0],
];

struct Tables {
    sine: [u32; 1024],
    lin: [i32; 0x2000],
    pm: [[i32; 256]; 8],
    mul: [[u32; 16]; 4],
    kf: [u32; 64],
}

static TABLES: LazyLock<Box<Tables>> = LazyLock::new(|| {
    let mut t = Box::new(Tables {
        sine: [0; 1024],
        lin: [0; 0x2000],
        pm: [[0; 256]; 8],
        mul: [[0; 16]; 4],
        kf: [0; 64],
    });
    for i in 0..256 {
        let v = ((13.0 - i as f64 / 256.0).exp2().floor() as i32 + 2) & !3;
        t.lin[i * 2] = v;
        t.lin[i * 2 + 1] = -v;
    }
    for i in 512..0x2000 {
        t.lin[i] = t.lin[i - 512] / 2;
    }
    for i in 0..512 {
        let r = (i * 2 + 1) as f64 * (PI as f32) as f64 / 1024.0;
        let s = ((-256.0 * r.sin().ln() / 2f64.ln() + 0.5).floor() as u32) + 1;
        t.sine[i] = s * 2;
        t.sine[i + 512] = s * 2 + 1;
    }
    for (i, d) in [0.0, 1.0, 2.0, 4.0, 10.0, 20.0, 80.0, 140.0]
        .into_iter()
        .enumerate()
    {
        for j in 0..256 {
            let w = 0.6 * (d / 480.0) * (2.0 * j as f64 * PI / 256.0).sin() + 1.0;
            t.pm[i][j] = (65536.0 * (w - 1.0)) as i32;
        }
    }
    for (i, d) in [1.0f32, 1.414, 1.581, 1.732].into_iter().enumerate() {
        for l in 0..16 {
            let mul = if l == 0 { 1 } else { l * 2 };
            t.mul[i][l] = (mul as f64 * (d as f64 * RATIO as f64)) as u32;
        }
    }
    for i in 0..64 {
        t.kf[i] = (65536.0 * (i as f64 / 768.0).exp2()) as u32;
    }
    t
});

fn lin(t: &Tables, a: u32) -> i32 {
    t.lin.get(a as usize).copied().unwrap_or(0)
}

#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum Phase {
    Attack,
    Decay,
    Sustain,
    Release,
    Off,
}

/// Per-sample LFO input for one channel.
#[derive(Clone, Copy)]
struct Lfo {
    pm: i32,
    am: u32,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Op {
    out: i32,
    out2: i32,
    dp: u32,
    bn: u32,
    dt: u32,
    dt2: usize,
    mul: usize,
    pg: u32,
    pg_diff: u32,
    level: i32,
    next: i32,
    count: i32,
    count_diff: i32,
    rate: usize,
    curve: usize,
    eg_out: u32,
    tl_out: i32,
    ksr: u32,
    am: Option<u32>,
    tl: u32,
    tl_latch: u32,
    ar: u32,
    dr: u32,
    sr: u32,
    sl: u32,
    rr: u32,
    ks: u32,
    phase: Phase,
    key: bool,
    am_on: bool,
    dirty: bool,
}

impl Op {
    fn new() -> Self {
        let mut o = Op {
            out: 0,
            out2: 0,
            dp: 0,
            bn: 0,
            dt: 0,
            dt2: 0,
            mul: 0,
            pg: 0,
            pg_diff: 0,
            level: EG_BOTTOM,
            next: EG_BOTTOM,
            count: 0,
            count_diff: 0,
            rate: 0,
            curve: 0,
            eg_out: 0,
            tl_out: 0,
            ksr: 0,
            am: None,
            tl: 127,
            tl_latch: 127,
            ar: 0,
            dr: 0,
            sr: 0,
            sl: 0,
            rr: 2,
            ks: 0,
            phase: Phase::Off,
            key: false,
            am_on: false,
            dirty: true,
        };
        o.shift(Phase::Off);
        o
    }

    fn scaled(&self, r: u32) -> u32 {
        if r == 0 { 0 } else { (r + self.ksr).min(63) }
    }

    fn set_rate(&mut self, r: u32) {
        self.rate = r as usize;
        self.count_diff = EG_SPEED[self.rate / 4] * RATIO as i32;
    }

    fn update(&mut self) {
        self.eg_out = ((self.tl_out + self.level).min(0x3ff) << 3) as u32;
    }

    fn prepare(&mut self, t: &Tables, ms: u32) {
        if !self.dirty {
            return;
        }
        self.dirty = false;
        let dt = match self.dt {
            1..=3 => DETUNE[((self.dt - 1) * 32 + self.bn) as usize] as i32,
            5..=7 => -(DETUNE[((self.dt - 5) * 32 + self.bn) as usize] as i32),
            _ => 0,
        };
        self.pg_diff = self
            .dp
            .wrapping_add(dt as u32)
            .wrapping_mul(t.mul[self.dt2][self.mul]);
        self.ksr = self.bn >> (3 - self.ks);
        self.tl_out = self.tl as i32 * 8;
        match self.phase {
            Phase::Attack => self.set_rate(self.scaled(self.ar)),
            Phase::Decay => {
                self.set_rate(self.scaled(self.dr));
                self.next = self.sl as i32 * 8;
            }
            Phase::Sustain => self.set_rate(self.scaled(self.sr)),
            Phase::Release => self.set_rate((self.rr + self.ksr).min(63)),
            Phase::Off => {}
        }
        self.am = match (self.am_on, (ms >> 4) & 3) {
            (true, a @ 1..=3) => Some(3 - a),
            _ => None,
        };
        self.update();
    }

    fn shift(&mut self, mut to: Phase) {
        if to == Phase::Attack {
            self.tl = self.tl_latch;
            if self.ar + self.ksr < 62 {
                self.set_rate(self.scaled(self.ar));
                self.phase = Phase::Attack;
                return;
            }
            to = Phase::Decay;
        }
        match to {
            Phase::Decay if self.sl != 0 => {
                self.level = 0;
                self.next = self.sl as i32 * 8;
                self.set_rate(self.scaled(self.dr));
                self.phase = Phase::Decay;
            }
            Phase::Decay | Phase::Sustain => {
                self.level = self.sl as i32 * 8;
                self.next = 0x400;
                self.set_rate(self.scaled(self.sr));
                self.phase = Phase::Sustain;
            }
            Phase::Release if self.phase == Phase::Attack || self.level < EG_BOTTOM => {
                self.next = 0x400;
                self.set_rate((self.rr + self.ksr).min(63));
                self.phase = Phase::Release;
            }
            _ => {
                self.level = EG_BOTTOM;
                self.next = EG_BOTTOM;
                self.update();
                self.set_rate(0);
                self.phase = Phase::Off;
            }
        }
    }

    fn key_on(&mut self) {
        if !self.key {
            self.key = true;
            if matches!(self.phase, Phase::Off | Phase::Release) {
                self.shift(Phase::Attack);
                self.update();
                self.out = 0;
                self.out2 = 0;
                self.pg = 0;
            }
        }
    }

    fn key_off(&mut self) {
        if self.key {
            self.key = false;
            self.shift(Phase::Release);
        }
    }

    fn eg_step(&mut self) {
        self.count -= self.count_diff;
        if self.count > 0 {
            return;
        }
        self.count = EG_PERIOD;
        let i = self.curve & 7;
        self.curve = self.curve.wrapping_add(1);
        if self.phase == Phase::Attack {
            let c = ATTACK[self.rate][i];
            if c >= 0 {
                self.level -= 1 + (self.level >> c);
                if self.level <= 0 {
                    self.shift(Phase::Decay);
                }
            }
        } else {
            self.level += DECAY[self.rate][i] as i32;
            if self.level >= self.next {
                self.shift(match self.phase {
                    Phase::Decay => Phase::Sustain,
                    Phase::Sustain => Phase::Release,
                    _ => Phase::Off,
                });
            }
        }
        self.update();
    }

    fn wave(&mut self, t: &Tables, offset: i32, lfo: Option<Lfo>) -> i32 {
        let p = ((self.pg >> 19) as i32 + offset) as usize & 1023;
        let mut a = self.eg_out + t.sine[p];
        match lfo {
            Some(l) => {
                let d = ((self.pg_diff >> 11) as i32).wrapping_mul(l.pm) >> 5;
                self.pg = self.pg.wrapping_add(self.pg_diff).wrapping_add(d as u32);
                if let Some(s) = self.am {
                    a += ((l.am * 4) >> s) * 8;
                }
            }
            None => self.pg = self.pg.wrapping_add(self.pg_diff),
        }
        lin(t, a)
    }

    fn calc(&mut self, t: &Tables, input: i32, lfo: Option<Lfo>) -> i32 {
        self.eg_step();
        if lfo.is_none() {
            self.out2 = self.out;
        }
        self.out = self.wave(t, input >> 1, lfo);
        self.out
    }

    fn calc_fb(&mut self, t: &Tables, fb: u32, lfo: Option<Lfo>) -> i32 {
        self.eg_step();
        let input = self.out + self.out2;
        self.out2 = self.out;
        let offset = if fb < 31 {
            ((input << 17) >> fb) >> 19
        } else {
            0
        };
        self.out = self.wave(t, offset, lfo);
        if lfo.is_some() { self.out } else { self.out2 }
    }

    fn calc_noise(&mut self, noise: u32) {
        self.eg_step();
        let lv = (0x3ff - (self.tl_out + self.level)).max(0) << 1;
        self.out = if noise & 1 != 0 { lv } else { -lv };
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Channel {
    op: [Op; 4],
    fb: u32,
    algo: usize,
    ms: u32,
    kc: u8,
    kf: u8,
    pan: usize,
}

impl Channel {
    fn new() -> Self {
        let mut c = Channel {
            op: std::array::from_fn(|_| Op::new()),
            fb: 31,
            algo: 0,
            ms: 0,
            kc: 0,
            kf: 0,
            pan: 0,
        };
        c.set_pitch();
        c
    }

    fn set_pitch(&mut self) {
        let kc = KEY_CODE[(self.kc & 15) as usize];
        let dp = (((kc + 2) & !3).wrapping_mul(TABLES.kf[self.kf as usize]) & 0xfff8_0000)
            >> (19 - ((self.kc >> 4) & 7));
        for o in &mut self.op {
            o.dp = dp;
            o.bn = ((self.kc >> 2) & 31) as u32;
            o.dirty = true;
        }
    }

    fn keys(&mut self, k: u8) {
        for (i, o) in self.op.iter_mut().enumerate() {
            if k >> i & 1 != 0 {
                o.key_on()
            } else {
                o.key_off()
            }
        }
    }

    fn audible(&self) -> bool {
        const CARRIERS: [u8; 8] = [8, 8, 8, 8, 0b1010, 0b1110, 0b1110, 0b1111];
        self.pan != 0
            && self.op.iter().enumerate().any(|(i, o)| {
                // 512 steps is about 48 dB down.
                let level = if o.phase == Phase::Attack { 0 } else { o.level };
                CARRIERS[self.algo] >> i & 1 != 0
                    && o.phase != Phase::Off
                    && (o.phase != Phase::Attack || o.ar > 0)
                    && o.tl as i32 * 8 + level < 512
            })
    }

    /// Returns (active, uses LFO).
    fn prepare(&mut self, t: &Tables) -> (bool, bool) {
        for o in &mut self.op {
            o.prepare(t, self.ms);
        }
        let mask = if self.op.iter().any(|o| o.am_on) {
            0x37
        } else {
            7
        };
        (
            self.op.iter().any(|o| o.phase != Phase::Off),
            self.ms & mask != 0,
        )
    }

    fn calc(&mut self, t: &Tables, lfo: Option<Lfo>) -> i32 {
        let [a, b, c, d] = &mut self.op;
        let r = match self.algo {
            0 => {
                c.calc(t, b.out, lfo);
                b.calc(t, a.out, lfo);
                d.calc(t, c.out, lfo)
            }
            1 => {
                c.calc(t, a.out + b.out, lfo);
                b.calc(t, 0, lfo);
                d.calc(t, c.out, lfo)
            }
            2 => {
                c.calc(t, b.out, lfo);
                b.calc(t, 0, lfo);
                d.calc(t, a.out + c.out, lfo)
            }
            3 => {
                c.calc(t, 0, lfo);
                b.calc(t, a.out, lfo);
                d.calc(t, b.out + c.out, lfo)
            }
            4 => {
                c.calc(t, 0, lfo);
                b.calc(t, a.out, lfo) + d.calc(t, c.out, lfo)
            }
            5 => c.calc(t, a.out, lfo) + b.calc(t, a.out, lfo) + d.calc(t, a.out, lfo),
            6 => c.calc(t, 0, lfo) + b.calc(t, a.out, lfo) + d.calc(t, 0, lfo),
            _ => {
                let r = c.calc(t, 0, lfo) + b.calc(t, 0, lfo) + d.calc(t, 0, lfo);
                return r + a.calc_fb(t, self.fb, lfo);
            }
        };
        a.calc_fb(t, self.fb, lfo);
        r
    }

    fn calc_noise(&mut self, t: &Tables, noise: u32, lfo: Option<Lfo>) -> i32 {
        let [a, b, c, d] = &mut self.op;
        let route = ROUTE[self.algo];
        let mut buf = [a.out, 0, 0, 0];
        a.calc_fb(t, self.fb, lfo);
        buf[route[1]] += b.calc(t, buf[route[0]], lfo);
        buf[route[3]] += c.calc(t, buf[route[2]], lfo);
        let o = d.out;
        d.calc_noise(noise);
        buf[route[5]] + o
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Synth {
    ch: [Channel; 8],
    volume: i32,
    csm: bool,
    hold_lfo: bool,
    pmd: u32,
    amd: u32,
    lfo_count: u32,
    lfo_prev: u32,
    lfo_diff: u32,
    lfo_step: u32,
    lfo_wave: u8,
    pml: usize,
    aml: u32,
    rand: u32,
    noise: u32,
    noise_count: i32,
    noise_ctl: u8,
}

impl Default for Synth {
    fn default() -> Self {
        let mut s = Synth {
            ch: std::array::from_fn(|_| Channel::new()),
            // px68k's default OPM volume of 12 out of 16.
            volume: (16384.0 * 10f64.powf(-16.0 / 40.0)) as i32,
            csm: false,
            hold_lfo: false,
            pmd: 0,
            amd: 0,
            lfo_count: 0,
            lfo_prev: !0,
            lfo_diff: 0,
            lfo_step: 0,
            lfo_wave: 0,
            pml: 0,
            aml: 0,
            rand: 1,
            noise: 12345,
            noise_count: 0,
            noise_ctl: 0,
        };
        s.write(0x18, 0);
        s
    }
}

impl Synth {
    pub fn valid(&self) -> bool {
        self.pml < 256
            && self.aml < 256
            && self.pmd < 128
            && self.amd < 128
            && self.lfo_wave < 4
            && (0..=1 << 20).contains(&self.volume)
            && self.ch.iter().all(|c| {
                c.algo < 8
                    && c.pan < 4
                    && c.kf < 64
                    && c.op.iter().all(|o| {
                        o.bn < 32
                            && o.dt < 8
                            && o.dt2 < 4
                            && o.mul < 16
                            && o.rate < 64
                            && o.ks < 4
                            && o.ksr < 32
                            && [o.ar, o.dr, o.sr, o.rr].iter().all(|&r| r < 64)
                            && o.sl < 128
                            && o.tl < 128
                            && o.tl_latch < 128
                            && o.am.is_none_or(|a| a < 3)
                            && (-4096..4096).contains(&o.level)
                            && (0..4096).contains(&o.tl_out)
                            && o.eg_out < 0x2000
                            && (0..=EG_PERIOD).contains(&o.count)
                            && (o.phase == Phase::Off || (1..1 << 24).contains(&o.count_diff))
                    })
            })
    }

    pub fn write(&mut self, reg: u8, v: u8) {
        let c = &mut self.ch[(v & 7) as usize];
        match reg {
            0x01 => {
                self.hold_lfo = v & 2 != 0;
                if self.hold_lfo {
                    self.lfo_count = 0;
                    self.lfo_prev = !0;
                }
            }
            0x08 if !self.csm => c.keys(v >> 3),
            0x08 => {
                for (i, o) in c.op.iter_mut().enumerate() {
                    if v >> (i + 3) & 1 == 0 {
                        o.key_off();
                    }
                }
            }
            0x0f => {
                self.noise_ctl = v;
                self.noise_count = 0;
            }
            0x14 => self.csm = v & 0x80 != 0,
            0x18 => {
                self.lfo_diff = (RATIO * ((16 + (v & 15) as u32) << 5)) / (1 << (15 - (v >> 4)))
            }
            0x19 if v & 0x80 != 0 => self.pmd = (v & 0x7f) as u32,
            0x19 => self.amd = v as u32,
            0x1b => self.lfo_wave = v & 3,
            0x20.. => {
                let csm = self.csm;
                let c = &mut self.ch[(reg & 7) as usize];
                let d = v as u32;
                match reg >> 3 {
                    4 => {
                        c.fb = FEEDBACK[((v >> 3) & 7) as usize];
                        c.algo = (v & 7) as usize;
                        c.op[0].out = 0;
                        c.op[0].out2 = 0;
                        c.pan = (v >> 6) as usize;
                    }
                    5 => {
                        c.kc = v;
                        c.set_pitch();
                    }
                    6 => {
                        c.kf = v >> 2;
                        c.set_pitch();
                    }
                    7 => {
                        c.ms = d << 4 | d >> 4;
                        c.op.iter_mut().for_each(|o| o.dirty = true);
                    }
                    _ => {
                        let o = &mut c.op[[0, 2, 1, 3][((reg >> 3) & 3) as usize]];
                        let r = (d & 31) * 2;
                        match reg >> 5 {
                            2 => (o.dt, o.mul) = ((d >> 4) & 7, (d & 15) as usize),
                            3 => {
                                o.tl_latch = d & 0x7f;
                                if csm {
                                    return;
                                }
                                o.tl = o.tl_latch;
                            }
                            4 => (o.ks, o.ar) = (d >> 6, r),
                            5 => (o.dr, o.am_on) = (r, d & 0x80 != 0),
                            6 => (o.sr, o.dt2) = (r, (d >> 6) as usize),
                            _ => {
                                o.sl = if d >> 4 == 15 { 124 } else { (d >> 4) * 4 };
                                o.rr = (d & 15) * 4 + 2;
                            }
                        }
                        o.dirty = true;
                    }
                }
            }
            _ => {}
        }
    }

    /// Timer A overflow keys on every channel in CSM mode.
    pub fn timer_a(&mut self) {
        if self.csm {
            for c in &mut self.ch {
                c.keys(0);
                c.keys(15);
            }
        }
    }

    fn lfo(&mut self) {
        if self.lfo_wave != 3 {
            let c = ((self.lfo_count >> 15) & 0x1fe) as i32;
            let (a, p) = match self.lfo_wave {
                0 => (0xff - c / 2, ((c + 0x100) & 0x1ff) / 2 - 0x80),
                1 if c < 0x100 => (0xff, 0x7f),
                1 => (0, -0x80),
                _ => {
                    let p = (c + 0x80) & 0x1ff;
                    let p = if p < 0x100 { p - 0x80 } else { 0x17f - p };
                    (if c < 0x100 { 0xff - c } else { c - 0x100 }, p)
                }
            };
            self.pml =
                (((-p - 1) as u32).wrapping_mul(self.pmd) / 128).wrapping_add(0x80) as usize & 255;
            self.aml = (a as u32 * self.amd / 128) & 255;
        } else if (self.lfo_count ^ self.lfo_prev) >> 17 != 0 {
            self.rand = self.rand.wrapping_mul(1_103_515_245).wrapping_add(12345);
            let c = (self.rand >> 16) & 255;
            self.pml = ((c as i32 - 0x80) as u32)
                .wrapping_mul(self.pmd)
                .wrapping_div(128)
                .wrapping_add(0x80) as usize
                & 255;
            self.aml = (c * self.amd / 128) & 255;
        }
        self.lfo_prev = self.lfo_count;
        self.lfo_step = self.lfo_step.wrapping_add(1);
        if self.lfo_step & 7 == 0 {
            self.lfo_count = self.lfo_count.wrapping_add(self.lfo_diff);
        }
    }

    fn noise(&mut self) -> u32 {
        self.noise_count += 2 * RATIO as i32;
        if self.noise_count >= 32 << 7 {
            let f = (self.noise_ctl & 31) as i32;
            self.noise_count -= (32 - f).max(2) << 7;
            if f == 31 {
                self.noise_count -= 7;
            }
            self.noise = (self.noise >> 1) ^ if self.noise & 1 != 0 { 0x8408 } else { 0 };
        }
        self.noise
    }

    pub fn audible(&self) -> bool {
        self.ch.iter().any(Channel::audible)
    }

    /// Advances envelopes without producing sound, so notes keep their
    /// timing while output is off.
    pub fn skip(&mut self, n: usize) {
        let t: &Tables = &TABLES;
        for c in &mut self.ch {
            if !c.prepare(t).0 {
                continue;
            }
            for o in &mut c.op {
                let mut left = n as i32;
                while left > 0 && o.phase != Phase::Off {
                    // Jump over the samples before the next envelope step.
                    let idle = ((o.count - 1).max(0) / o.count_diff).min(left);
                    o.count -= idle * o.count_diff;
                    left -= idle;
                    if left > 0 {
                        o.eg_step();
                        left -= 1;
                    }
                }
            }
        }
    }

    /// Adds `buf.len() / 2` stereo samples to `buf`.
    pub fn mix(&mut self, buf: &mut [i16]) {
        let t: &Tables = &TABLES;
        let mut active = [false; 8];
        let mut lfo = false;
        for (a, c) in active.iter_mut().zip(&mut self.ch) {
            let (on, l) = c.prepare(t);
            *a = on;
            lfo |= l;
        }
        if !active.contains(&true) {
            return;
        }
        lfo &= !self.hold_lfo;
        for out in buf.as_chunks_mut::<2>().0 {
            self.lfo();
            let mut sum = [0i32; 4];
            for (i, &on) in active.iter().enumerate() {
                if !on {
                    continue;
                }
                let l = lfo.then(|| Lfo {
                    pm: t.pm[(self.ch[i].ms & 7) as usize][self.pml],
                    am: self.aml,
                });
                let s = if i == 7 && self.noise_ctl & 0x80 != 0 {
                    let n = self.noise();
                    self.ch[i].calc_noise(t, n, l)
                } else {
                    self.ch[i].calc(t, l)
                };
                sum[self.ch[i].pan] += s;
            }
            for (o, s) in out.iter_mut().zip([sum[1] + sum[3], sum[2] + sum[3]]) {
                let v = (s.clamp(-0x10000, 0xffff) * self.volume) >> 14;
                *o = (*o as i32 + v).clamp(-32768, 32767) as i16;
            }
        }
    }
}
