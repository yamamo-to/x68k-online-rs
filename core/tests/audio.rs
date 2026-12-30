//! Audio tests. These use a synthetic ROM, so no real firmware is needed.

use x68k_core::Machine;
use x68k_core::bus::{CGROM_SIZE, IPL_SIZE};
use x68k_core::sound::{Adpcm, Mixer, Opm, SAMPLE_RATE};

/// A machine whose CPU idles in STOP.
fn machine() -> Machine {
    let mut ipl = vec![0u8; IPL_SIZE];
    ipl[0x10000..0x10008].copy_from_slice(&[0, 0, 0x80, 0, 0, 0xff, 0, 0x10]);
    // stop #$2700 ; bra.s -6
    ipl[0x10010..0x10016].copy_from_slice(&[0x4e, 0x72, 0x27, 0x00, 0x60, 0xfa]);
    let mut m = Machine::new(&ipl, &vec![0; CGROM_SIZE]).unwrap();
    m.render = false;
    m.set_audio(true);
    m
}

fn record(m: &mut Machine, frames: u32) -> Vec<i16> {
    let mut buf = Vec::new();
    for _ in 0..frames {
        m.run_frame();
        buf.extend(m.take_audio());
    }
    buf
}

fn chan(buf: &[i16], c: usize) -> Vec<f64> {
    buf.iter().skip(c).step_by(2).map(|&v| v as f64).collect()
}

fn rms(x: &[f64]) -> f64 {
    (x.iter().map(|v| v * v).sum::<f64>() / x.len() as f64).sqrt()
}

fn peak(x: &[f64]) -> f64 {
    x.iter().fold(0.0, |p, v| p.max(v.abs()))
}

/// Frequency from rising zero crossings.
fn freq(x: &[f64]) -> f64 {
    let ups: Vec<usize> = (1..x.len())
        .filter(|&i| x[i - 1] < 0.0 && x[i] >= 0.0)
        .collect();
    (ups.len() - 1) as f64 * SAMPLE_RATE as f64 / (ups[ups.len() - 1] - ups[0]) as f64
}

fn opm(m: &mut Machine, reg: u8, v: u8) {
    m.bus.wr8(0xe90001, reg);
    m.bus.wr8(0xe90003, v);
}

/// Sets up a pure sine on the fourth operator of channel `c`.
fn sine(m: &mut Machine, c: u8, pan: u8, kc: u8) {
    opm(m, 0x20 + c, pan << 6 | 7);
    opm(m, 0x28 + c, kc);
    opm(m, 0x58 + c, 1);
    opm(m, 0x78 + c, 0);
    opm(m, 0x98 + c, 31);
    opm(m, 0xf8 + c, 0x0f);
}

#[test]
fn sample_count_follows_emulated_time() {
    for mhz in [10, 16] {
        let mut m = machine();
        m.clock_mhz = mhz;
        let buf = record(&mut m, 60);
        let expect = m.elapsed as f64 * SAMPLE_RATE as f64 / 1e7;
        assert!(
            ((buf.len() / 2) as f64 - expect).abs() < 4.0,
            "{} vs {expect}",
            buf.len() / 2
        );
        assert!(buf.iter().all(|&v| v == 0));
    }
    let mut m = machine();
    m.set_audio(false);
    assert!(record(&mut m, 5).is_empty());
    // Unread audio is dropped.
    m.set_audio(true);
    for _ in 0..120 {
        m.run_frame();
    }
    assert!(m.take_audio().len() <= SAMPLE_RATE as usize + 100);
}

#[test]
fn fm_pitch_and_panning() {
    let mut m = machine();
    // Key code 0x4a is A4 on the 3.58 MHz chip, so 4/3.58 times higher here.
    sine(&mut m, 0, 1, 0x4a);
    opm(&mut m, 0x08, 0x40);
    let buf = record(&mut m, 30);
    let (l, r) = (chan(&buf, 0), chan(&buf, 1));
    let expect = 440.0 * 4.0 / 3.579545;
    assert!((freq(&l) - expect).abs() < 2.0, "{}", freq(&l));
    assert!(rms(&l) > 1000.0);
    assert_eq!(peak(&r), 0.0);

    opm(&mut m, 0x20, 2 << 6 | 7);
    opm(&mut m, 0x28, 0x5a);
    let buf = record(&mut m, 30);
    assert_eq!(peak(&chan(&buf, 0)), 0.0);
    assert!((freq(&chan(&buf, 1)) - 2.0 * expect).abs() < 4.0);

    // Total level steps are 0.75 dB.
    let loud = rms(&chan(&buf, 1));
    opm(&mut m, 0x78, 8);
    let quiet = rms(&chan(&record(&mut m, 10), 1));
    assert!((quiet / loud - 0.5).abs() < 0.03, "{quiet} / {loud}");

    opm(&mut m, 0x08, 0);
    record(&mut m, 5);
    assert!(rms(&chan(&record(&mut m, 5), 1)) < 2.0);
}

#[test]
fn fm_envelopes_advance_while_muted() {
    let mut m = machine();
    sine(&mut m, 0, 3, 0x4a);
    opm(&mut m, 0xf8, 0x08);
    opm(&mut m, 0x08, 0x40);
    assert!(rms(&chan(&record(&mut m, 5), 0)) > 1000.0);
    m.set_audio(false);
    opm(&mut m, 0x08, 0);
    record(&mut m, 180);
    m.set_audio(true);
    assert!(rms(&chan(&record(&mut m, 5), 0)) < 2.0);
}

#[test]
fn fm_csm_keys_on_with_timer_a() {
    let mut m = machine();
    sine(&mut m, 0, 3, 0x4a);
    opm(&mut m, 0x14, 0x81);
    assert!(rms(&chan(&record(&mut m, 10), 0)) > 500.0);
}

#[test]
fn reset_silences_output() {
    let mut m = machine();
    sine(&mut m, 0, 3, 0x4a);
    opm(&mut m, 0x08, 0x40);
    record(&mut m, 3);
    m.reset();
    let buf = record(&mut m, 3);
    assert!(!buf.is_empty() && buf.iter().all(|&v| v == 0));
}

/// Drives the mixer directly.
struct Rig {
    opm: Opm,
    adpcm: Adpcm,
    mixer: Mixer,
}

impl Rig {
    fn new() -> Self {
        Self {
            opm: Opm::default(),
            adpcm: Adpcm::default(),
            mixer: Mixer::default(),
        }
    }

    fn w(&mut self, reg: u8, v: u8) {
        self.opm.reg = reg;
        self.opm.write(v);
    }

    fn mix(&mut self, n: usize) -> Vec<i16> {
        self.mixer.generate(n, &mut self.opm, &mut self.adpcm);
        std::mem::take(&mut self.mixer.buf)
    }

    fn voice(&mut self, c: u8, algo: u8, fb: u8, pan: u8, kc: u8) {
        self.w(0x20 + c, pan << 6 | fb << 3 | algo);
        self.w(0x28 + c, kc);
        self.w(0x30 + c, 0x40);
        for i in 0..4 {
            let r = c + i * 8;
            self.w(0x40 + r, i << 4 | (i + 1));
            self.w(0x60 + r, if i < 3 { 0x10 } else { 4 });
            self.w(0x80 + r, 0x5c);
            self.w(0xa0 + r, 0x0c);
            self.w(0xc0 + r, i << 6 | 8);
            self.w(0xe0 + r, 0x38);
        }
    }
}

#[test]
fn fm_matches_fmgen_levels() {
    let mut r = Rig::new();
    let mut buf = Vec::new();
    for a in 0..8 {
        r.voice(a, a, a, 1 + a % 3, 0x3a + a * 2);
        r.w(8, 0x78 | a);
        buf.extend(r.mix(2205));
        r.w(8, a);
        buf.extend(r.mix(2205));
    }
    for (reg, v) in [(0x18, 0xd0), (0x19, 0x20), (0x19, 0xe0), (0x1b, 2)] {
        r.w(reg, v);
    }
    r.voice(0, 4, 3, 3, 0x4a);
    r.w(0x38, 0x52);
    for i in 0..4 {
        r.w(0xa0 + i * 8, 0x84);
    }
    r.w(8, 0x78);
    buf.extend(r.mix(4410));
    for (reg, v) in [(0x1b, 0), (0x1b, 1), (8, 0)] {
        r.w(reg, v);
        buf.extend(r.mix(2205));
    }
    r.w(0x0f, 0x98);
    r.voice(7, 7, 0, 3, 0x40);
    for v in [0x47, 7] {
        r.w(8, v);
        buf.extend(r.mix(2205));
    }
    // Left and right RMS of each 50 ms window, measured from the original fmgen.
    let expect = [
        1399, 0, 637, 0, 125, 1403, 23, 644, 1421, 1424, 659, 659, 1382, 124, 567, 23, 78, 1462,
        10, 609, 1546, 1547, 639, 639, 1547, 86, 643, 11, 87, 1652, 11, 662, 800, 808, 1323, 1323,
        1117, 1117, 567, 567, 784, 784, 780, 780, 691, 691,
    ];
    assert_eq!(buf.len(), expect.len() * 2205);
    for (i, win) in buf.chunks(4410).enumerate() {
        for c in 0..2 {
            let (got, want) = (rms(&chan(win, c)), expect[i * 2 + c] as f64);
            assert!(
                (got - want).abs() <= 2.0 + want * 0.01,
                "window {i} ch {c}: {got} vs {want}"
            );
        }
    }
}

/// Alternating runs of rising and falling nibbles: one period per 8 bytes.
fn triangle(i: usize) -> u8 {
    if i % 8 < 4 { 0x33 } else { 0xbb }
}

fn adpcm_dma(m: &mut Machine, pan: u8) {
    for i in 0..0x8000 {
        m.bus.ram[0x10000 + i] = triangle(i);
    }
    m.bus.wr8(0xe9a005, pan);
    m.bus.wr8(0xe92001, 2);
    for (off, v) in [
        (0x05, 0x32),
        (0x06, 0x04),
        (0x0a, 0x80),
        (0x0d, 1),
        (0x15, 0xe9),
        (0x16, 0x20),
        (0x17, 3),
        (0x07, 0x80),
    ] {
        m.bus.wr8(0xe840c0 + off, v);
    }
}

#[test]
fn adpcm_dma_rate_and_pitch() {
    // (port C clock bits, OPM register 0x1b, sample rate)
    for (bits, ct, hz) in [
        (0, 0, 7812.5),
        (4, 0, 10416.7),
        (8, 0, 15625.0),
        (0, 0x80, 3906.25),
        (4, 0x80, 5208.3),
    ] {
        for on in [false, true] {
            let mut m = machine();
            m.set_audio(on);
            opm(&mut m, 0x1b, ct);
            adpcm_dma(&mut m, bits);
            let buf = record(&mut m, 40);
            let secs = m.elapsed as f64 / 1e7;
            let moved = (0x8000 - m.bus.dma.ch[3].mtc as i32) as f64;
            let expect = secs * hz / 2.0;
            assert!(
                (moved - expect).abs() < 20.0,
                "{hz} Hz audio={on}: {moved} vs {expect}"
            );
            if on {
                let f = freq(&chan(&buf, 0)[4410..]);
                assert!((f - hz / 16.0).abs() < 3.0, "{hz} Hz: tone {f}");
            }
        }
    }
}

#[test]
fn adpcm_panning() {
    for (pan, left, right) in [
        (8, true, true),
        (9, false, true),
        (10, true, false),
        (11, false, false),
    ] {
        let mut m = machine();
        adpcm_dma(&mut m, pan);
        let buf = record(&mut m, 10);
        for (c, on) in [left, right].into_iter().enumerate() {
            let v = rms(&chan(&buf, c));
            assert_eq!(v > 300.0, on, "pan {pan} ch {c}: {v}");
        }
    }
}

#[test]
fn adpcm_ignores_data_until_started() {
    let mut r = Rig::new();
    r.adpcm.set_pan(8);
    assert_eq!(r.adpcm.read(0xe92001), 0x40);
    r.adpcm.write(0xe92003, 0x77);
    assert!(r.mix(100).iter().all(|&v| v == 0));
    r.adpcm.write(0xe92001, 2);
    assert_eq!(r.adpcm.read(0xe92001), 0xc0);
    for _ in 0..20 {
        r.adpcm.write(0xe92003, 0x77);
    }
    let up = chan(&r.mix(100), 0);
    // Full scale is 2047 * 13.
    assert!(
        (24000.0..27000.0).contains(&peak(&up)) && up[50] > 0.0,
        "{}",
        peak(&up)
    );
    r.adpcm.write(0xe92001, 1);
    assert_eq!(r.adpcm.read(0xe92001), 0x40);
    // A held level decays to silence.
    r.mix(20000);
    assert!(peak(&chan(&r.mix(100), 0)) <= 2.0);
}

#[test]
fn adpcm_resumes_without_a_thump() {
    let mut r = Rig::new();
    r.adpcm.set_pan(8);
    r.adpcm.write(0xe92001, 2);
    for _ in 0..20 {
        r.adpcm.write(0xe92003, 0x77);
    }
    for _ in 0..60 {
        r.adpcm.write(0xe92003, 0x80);
    }
    r.adpcm.flush();
    r.mix(10);
    for _ in 0..100 {
        r.adpcm.write(0xe92003, 0x80);
    }
    let v = peak(&chan(&r.mix(500), 0));
    assert!(v < 1000.0, "{v}");
}
