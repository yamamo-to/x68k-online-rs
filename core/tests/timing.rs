//! Timing tests. These use a synthetic ROM, so no real firmware is needed.

use x68k_core::bus::{CGROM_SIZE, IPL_SIZE};
use x68k_core::irq::Irq;
use x68k_core::mfp::{self, Mfp};
use x68k_core::rtc::{self, Rtc};
use x68k_core::sound::Opm;
use x68k_core::video::{VSYNC_HIGH, VSYNC_NORM};
use x68k_core::{CLOCK_SLICE, Machine};

const HANDLER: u32 = 0x1000;
const COUNTER: usize = 0x3000;

fn mfp_adr(reg: usize) -> u32 {
    0xe88001 + 2 * reg as u32
}

fn put16(buf: &mut [u8], at: usize, words: &[u16]) {
    for (i, w) in words.iter().enumerate() {
        buf[at + 2 * i..at + 2 * i + 2].copy_from_slice(&w.to_be_bytes());
    }
}

/// A machine whose CPU idles in STOP and whose interrupt handlers count hits.
fn machine() -> Machine {
    let mut ipl = vec![0u8; IPL_SIZE];
    put16(&mut ipl, 0x10000, &[0x0000, 0x8000, 0x00ff, 0x0010]);
    // stop #$2000 ; bra.s -6
    put16(&mut ipl, 0x10010, &[0x4e72, 0x2000, 0x60fa]);
    let mut m = Machine::new(&ipl, &vec![0; CGROM_SIZE]).unwrap();
    m.render = false;
    // addq.l #1,$3000.w ; rte
    put16(
        &mut m.bus.ram,
        HANDLER as usize,
        &[0x52b8, COUNTER as u16, 0x4e73],
    );
    for v in 2..256 {
        m.bus.ram[v * 4..v * 4 + 4].copy_from_slice(&HANDLER.to_be_bytes());
    }
    // Disable the interrupts enabled at power-on.
    m.bus.wr8(mfp_adr(mfp::IERA), 0);
    m.bus.wr8(mfp_adr(mfp::IERB), 0);
    m.bus.wr8(mfp_adr(mfp::TCDCR), 0);
    m.bus.wr8(mfp_adr(mfp::TACR + 1), 0);
    m
}

fn enable(m: &mut Machine, n: u8) {
    let bank = (n >> 3) as usize;
    let bit = 0x80 >> (n & 7);
    m.bus.wr8(mfp_adr(mfp::IERA + bank), bit);
    m.bus.wr8(mfp_adr(mfp::IMRA + bank), bit);
}

fn count(m: &Machine) -> u32 {
    u32::from_be_bytes(m.bus.ram[COUNTER..COUNTER + 4].try_into().unwrap())
}

fn crtc16(m: &mut Machine, reg: u32, v: u16) {
    m.bus.wr8(0xe80000 + reg, (v >> 8) as u8);
    m.bus.wr8(0xe80001 + reg, v as u8);
}

fn high_res(m: &mut Machine) {
    crtc16(m, 0x08, 567);
    crtc16(m, 0x0c, 40);
    crtc16(m, 0x0e, 552);
    m.bus.wr8(0xe80029, 0x16);
}

fn run(m: &mut Machine, frames: u32) {
    for _ in 0..frames {
        m.run_frame();
    }
}

#[test]
fn frame_length_matches_crtc_mode() {
    for mhz in [10, 16, 25] {
        let mut m = machine();
        m.clock_mhz = mhz;
        run(&mut m, 10);
        let expect = 10 * VSYNC_NORM as i64;
        assert!(
            (m.elapsed as i64 - expect).abs() <= CLOCK_SLICE as i64,
            "{mhz} MHz low"
        );

        high_res(&mut m);
        let start = m.elapsed;
        run(&mut m, 10);
        let expect = 10 * VSYNC_HIGH as i64;
        assert!(
            ((m.elapsed - start) as i64 - expect).abs() <= CLOCK_SLICE as i64,
            "{mhz} MHz high"
        );
    }
    let mut m = machine();
    high_res(&mut m);
    let hz = 1.0 / m.frame_seconds();
    assert!((55.4..55.5).contains(&hz), "{hz}");
}

#[test]
fn mfp_timers_fire_at_prescaled_period() {
    let cases: [(usize, u8, usize, u8); 4] = [
        (mfp::TACR, 0, 0, 2),
        (mfp::TACR + 1, 0, 1, 7),
        (mfp::TCDCR, 4, 2, 10),
        (mfp::TCDCR, 0, 3, 11),
    ];
    for (ctrl, shift, chan, n) in cases {
        for mode in 1..8u8 {
            let (mut f, mut irq) = (Mfp::default(), Irq::default());
            for r in [mfp::TACR, mfp::TACR + 1, mfp::TCDCR] {
                f.write(mfp_adr(r), 0, &mut irq);
            }
            f.write(mfp_adr(mfp::IERA), 0xff, &mut irq);
            f.write(mfp_adr(mfp::IERB), 0xff, &mut irq);
            f.write(mfp_adr(mfp::IMRA), 0xff, &mut irq);
            f.write(mfp_adr(mfp::IMRB), 0xff, &mut irq);
            f.write(mfp_adr(mfp::TADR + chan), 100, &mut irq);
            f.write(mfp_adr(ctrl), mode << shift, &mut irq);
            let period = mfp::PRESCALER[mode as usize] * 100;
            for _ in 0..3 {
                f.timer(period - 1, &mut irq);
                assert_eq!(irq.level(), 0);
                f.timer(1, &mut irq);
                assert_eq!(irq.level(), 6);
                irq.clear(6);
                assert_eq!(f.ack(&mut irq), 0x40 + 15 - n as u32);
            }
        }
    }
}

#[test]
fn mfp_zero_reload_counts_256() {
    let (mut f, mut irq) = (Mfp::default(), Irq::default());
    f.write(mfp_adr(mfp::TACR + 1), 0, &mut irq);
    f.write(mfp_adr(mfp::TCDCR), 0x70, &mut irq);
    f.write(mfp_adr(mfp::TADR + 2), 0, &mut irq);
    f.timer(500 * 256 - 1, &mut irq);
    assert!(!irq.is_pending(6));
    f.timer(1, &mut irq);
    assert!(irq.is_pending(6));
}

#[test]
fn timer_c_delivers_100_interrupts_per_second() {
    for mhz in [10, 16] {
        let mut m = machine();
        m.clock_mhz = mhz;
        high_res(&mut m);
        enable(&mut m, 10);
        // 4 MHz / 200 / 200 = 100 Hz, the Human68k system tick.
        m.bus.wr8(mfp_adr(mfp::TADR + 2), 200);
        m.bus.wr8(mfp_adr(mfp::TCDCR), 0x70);
        run(&mut m, 200);
        let expect = (m.elapsed / 100_000) as i64;
        assert!(
            (count(&m) as i64 - expect).abs() <= 1,
            "{} vs {expect}",
            count(&m)
        );
    }
}

#[test]
fn vdisp_interrupt_once_per_frame() {
    for aer in [0x00, 0x10] {
        let mut m = machine();
        high_res(&mut m);
        m.bus.wr8(mfp_adr(mfp::AER), aer);
        enable(&mut m, 9);
        run(&mut m, 20);
        assert_eq!(count(&m), 20);
    }
}

#[test]
fn timer_a_counts_vdisp_events() {
    let mut m = machine();
    high_res(&mut m);
    enable(&mut m, 2);
    m.bus.wr8(mfp_adr(mfp::TACR), 8);
    m.bus.wr8(mfp_adr(mfp::TADR), 5);
    run(&mut m, 50);
    assert_eq!(count(&m), 10);
}

#[test]
fn raster_interrupt_fires_on_selected_line() {
    let mut m = machine();
    high_res(&mut m);
    crtc16(&mut m, 0x12, 300);
    enable(&mut m, 1);
    // move.b $e88001,$3004.w ; addq.l #1,$3000.w ; rte
    put16(
        &mut m.bus.ram,
        HANDLER as usize,
        &[
            0x11f9,
            0x00e8,
            0x8001,
            0x3004,
            0x52b8,
            COUNTER as u16,
            0x4e73,
        ],
    );
    run(&mut m, 5);
    assert_eq!(count(&m), 5);
    assert_eq!(
        m.bus.ram[0x3004] & 0x50,
        0x10,
        "on the raster line inside V-DISP"
    );
}

#[test]
fn gpip_reflects_beam_position() {
    let mut m = machine();
    high_res(&mut m);
    let v = &mut m.bus.video;
    v.vline = 39;
    assert_eq!(v.gpip(0) & 0x10, 0);
    v.vline = 40;
    assert_eq!(v.gpip(0) & 0x10, 0x10);
    v.vline = 552;
    assert_eq!(v.gpip(0) & 0x10, 0);
}

#[test]
fn rtc_periodic_interrupts() {
    for (ctrl, per_sec) in [(0x0c, 0), (0x04, 1), (0x08, 16)] {
        let (mut r, mut f, mut irq) = (Rtc::default(), Mfp::default(), Irq::default());
        f.write(mfp_adr(mfp::IERB), 1, &mut irq);
        r.write(0xe8a01f, ctrl);
        let mut n = 0;
        for _ in 0..50_000 {
            r.timer(200, &mut f, &mut irq);
            if f.regs[mfp::IPRB] & 1 != 0 {
                n += 1;
                f.write(mfp_adr(mfp::IPRB), 0, &mut irq);
            }
        }
        assert_eq!(n, per_sec);
    }
}

#[test]
fn rtc_calendar() {
    let c = rtc::civil(1_798_588_800 + 20 * 3600 + 12 * 60 + 34);
    assert_eq!((c.year, c.month, c.day, c.wday), (2026, 12, 30, 3));
    assert_eq!((c.hour, c.min, c.sec), (20, 12, 34));
    let c = rtc::civil(951_782_400);
    assert_eq!((c.year, c.month, c.day), (2000, 2, 29));
}

fn opm_write(o: &mut Opm, reg: u8, v: u8) {
    o.reg = reg;
    o.write(v);
}

#[test]
fn opm_timer_periods() {
    // Timer A: (1024 - NA) * 16 us. Timer B: (256 - NB) * 256 us.
    for (setup, ctrl, expect) in [
        ([(0x10, 0u8), (0x11, 0u8)], 0x05, 1024 * 160),
        ([(0x10, 0xc0), (0x11, 0)], 0x05, 256 * 160),
        ([(0x12, 0), (0x12, 0)], 0x0a, 256 * 2560),
        ([(0x12, 0xd0), (0x12, 0xd0)], 0x0a, 48 * 2560),
    ] {
        let mut o = Opm::default();
        for (r, v) in setup {
            opm_write(&mut o, r, v);
        }
        opm_write(&mut o, 0x14, ctrl);
        let mut t = 0i32;
        while o.timer(10) == 0 {
            t += 10;
            assert!(t < 2_000_000);
        }
        t += 10;
        assert!((t - expect).abs() <= 20, "{t} vs {expect}");
        assert_ne!(o.status(), 0);
        opm_write(&mut o, 0x14, 0x30);
        assert_eq!(o.status(), 0);
    }
}

#[test]
fn opm_interrupt_reaches_cpu() {
    let mut m = machine();
    enable(&mut m, 12);
    for (r, v) in [(0x12, 0), (0x14, 0x0a)] {
        m.bus.wr8(0xe90001, r);
        m.bus.wr8(0xe90003, v);
    }
    run(&mut m, 4); // 65 ms
    assert_eq!(count(&m), 0);
    run(&mut m, 1);
    assert_eq!(count(&m), 1);
}

#[test]
fn keyboard_delivers_three_codes_per_frame() {
    let mut m = machine();
    high_res(&mut m);
    enable(&mut m, 3);
    // move.b $e8802f,d0 ; addq.l #1,$3000.w ; rte
    put16(
        &mut m.bus.ram,
        HANDLER as usize,
        &[0x1039, 0x00e8, 0x802f, 0x52b8, COUNTER as u16, 0x4e73],
    );
    for _ in 0..20 {
        m.key(0x1e, true);
    }
    run(&mut m, 1);
    assert_eq!(count(&m), 3);
    run(&mut m, 3);
    assert_eq!(count(&m), 12);
    assert_eq!(m.cpu.d(0) & 0xff, 0x1e);
}

#[test]
fn keyboard_rsr_buffer_full_stays_set_with_queued_keys() {
    let mut m = machine();
    // Queue multiple keys as happens during fast typing.
    m.key(0x18, true); // 'i'
    m.key(0x21, true); // 'f'
    assert_eq!(m.bus.mfp.read(0xe8802b, 0) & 0x80, 0, "BF clear before UDR load");

    m.bus.mfp.keyboard_int(&mut m.bus.irq);
    assert_ne!(
        m.bus.mfp.read(0xe8802b, 0) & 0x80,
        0,
        "BF must be set while key is in UDR even when more keys remain queued"
    );
    assert_eq!(m.bus.mfp.read(0xe8802f, 0), 0x18);
    assert_eq!(m.bus.mfp.read(0xe8802b, 0) & 0x80, 0, "BF cleared after UDR read");

    m.bus.mfp.keyboard_int(&mut m.bus.irq);
    assert_ne!(m.bus.mfp.read(0xe8802b, 0) & 0x80, 0);
    assert_eq!(m.bus.mfp.read(0xe8802f, 0), 0x21);
}

#[test]
fn disk_becomes_ready_after_three_frames() {
    let mut m = machine();
    m.bus.wr8(0xe9c001, 0x02);
    m.bus.wr8(0xe9c003, 0x60);
    m.insert_disk(0, &[0; 1024], false);
    run(&mut m, 2);
    assert!(!m.bus.fdc.fdd.is_ready(0));
    run(&mut m, 1);
    assert!(m.bus.fdc.fdd.is_ready(0));
    run(&mut m, 1);
    assert_eq!(count(&m), 1);
}

#[test]
fn fdc_dma_transfers_one_byte_per_slice() {
    let mut m = machine();
    let disk: Vec<u8> = (0..8192).map(|i| (i % 251) as u8).collect();
    m.insert_disk(0, &disk, false);
    run(&mut m, 3);
    m.bus.wr8(0xe94007, 0x80);
    for b in [0x46, 0, 0, 0, 1, 3, 8, 0x35, 0xff] {
        m.bus.wr8(0xe94003, b);
    }
    for (off, v) in [
        (0x05, 0xb2),
        (0x06, 0x04),
        (0x0a, 0x04),
        (0x0e, 0x40),
        (0x15, 0xe9),
        (0x16, 0x40),
        (0x17, 0x03),
        (0x07, 0x80),
    ] {
        m.bus.wr8(0xe84000 + off, v);
    }
    assert_eq!(m.bus.dma.ch[0].mtc, 1023);
    m.run_frame();
    let moved = 1024 - m.bus.dma.ch[0].mtc as i32;
    assert_eq!(moved, 1 + (VSYNC_NORM + CLOCK_SLICE - 1) / CLOCK_SLICE);
    m.run_frame();
    assert_eq!(m.bus.dma.ch[0].csr & 0x80, 0x80);
    assert_eq!(&m.bus.ram[0x4000..0x4400], &disk[..1024]);
}

#[test]
fn cpu_executes_at_68000_speed() {
    let mut m = machine();
    // addq.l #1,d0 (8) ; bra.s -4 (10)
    put16(&mut m.bus.ipl, 0x30010, &[0x5280, 0x60fc]);
    m.reset();
    run(&mut m, 10);
    let expect = m.elapsed as f64 / 18.0;
    let got = m.cpu.d(0) as f64;
    assert!((got - expect).abs() / expect < 0.01, "{got} vs {expect}");
}

#[test]
fn bus_error_and_trap_reach_handlers() {
    let mut m = machine();
    // trap #15 ; move.b $ea2000,d0 ; stop #$2000
    // The trap handler counts one hit and the bus error handler counts another.
    put16(
        &mut m.bus.ipl,
        0x30010,
        &[0x4e4f, 0x1039, 0x00ea, 0x2000, 0x4e72, 0x2000],
    );
    // Bus error handler: addq.l #1,$3000.w ; stop #$2700
    put16(
        &mut m.bus.ram,
        0x1100,
        &[0x52b8, COUNTER as u16, 0x4e72, 0x2700],
    );
    m.bus.ram[8..12].copy_from_slice(&0x1100u32.to_be_bytes());
    m.reset();
    m.run_frame();
    assert_eq!(count(&m), 2);
}

#[test]
fn unpopulated_ram_raises_bus_error() {
    use x68k_core::m68k::AddressBus;
    let mut m = machine();
    m.run_frame();
    assert!(m.bus.try_read_long(0x3ffffc).is_ok());
    assert!(m.bus.try_read_long(0x400000).is_err());
    assert!(m.bus.try_write_byte(0xbfffff, 0).is_err());
}

#[test]
fn joystick_ports_read_active_low() {
    let mut m = machine();
    assert_eq!(m.bus.rd8(0xe9a001), 0xff);
    m.joystick(0, 0x21);
    m.joystick(1, 0x48);
    assert_eq!(m.bus.rd8(0xe9a001), 0xde);
    assert_eq!(m.bus.rd8(0xe9a003), 0xb7);
    // Port C bit 4 deselects the first joystick.
    m.bus.wr8(0xe9a007, 0x09);
    assert_eq!(m.bus.rd8(0xe9a001), 0xff);
    assert_eq!(m.bus.rd8(0xe9a003), 0xb7);
    m.reset();
    assert_eq!(m.bus.rd8(0xe9a001), 0xde);
}

#[test]
fn mouse_packets_carry_motion_and_clicks() {
    let mut m = machine();
    let reg = |m: &mut Machine, r: u8, v: u8| {
        m.bus.wr8(0xe98001, r);
        m.bus.wr8(0xe98001, v);
    };
    reg(&mut m, 3, 1);
    let poll = |m: &mut Machine| {
        reg(m, 5, 0);
        reg(m, 5, 2);
        let [b, x, y] = [0; 3].map(|_| m.bus.rd8(0xe98003));
        (b, x as i8, y as i8)
    };
    assert_eq!(poll(&mut m), (0, 0, 0));

    m.mouse_move(200, -10);
    m.mouse_buttons(1);
    m.mouse_buttons(0);
    // Large moves are split, and a click shorter than a poll still arrives.
    assert_eq!(poll(&mut m), (1, 127, -10));
    assert_eq!(poll(&mut m), (0, 73, 0));
    assert_eq!(poll(&mut m), (0, 0, 0));

    m.mouse_buttons(2);
    assert_eq!(poll(&mut m), (2, 0, 0));
    let state = m.save_state();
    m.mouse_buttons(0);
    m.load_state(&state).unwrap();
    assert_eq!(poll(&mut m), (0, 0, 0));
}
