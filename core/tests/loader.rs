//! Fast loading tests with a synthetic ROM.

use x68k_core::Machine;
use x68k_core::bus::{CGROM_SIZE, IPL_SIZE};

/// A machine whose CPU idles in STOP.
fn machine(fast: bool) -> Machine {
    let mut ipl = vec![0u8; IPL_SIZE];
    ipl[0x10000..0x10008].copy_from_slice(&[0, 0, 0x80, 0, 0, 0xff, 0, 0x10]);
    // stop #$2700 ; bra.s -6
    ipl[0x10010..0x10016].copy_from_slice(&[0x4e, 0x72, 0x27, 0x00, 0x60, 0xfa]);
    let mut m = Machine::new(&ipl, &vec![0; CGROM_SIZE]).unwrap();
    m.render = false;
    m.set_fast_load(fast);
    m
}

fn disk() -> Vec<u8> {
    (0..16384).map(|i| (i % 251) as u8).collect()
}

fn run(m: &mut Machine, n: u32) {
    for _ in 0..n {
        m.run_frame();
    }
}

/// Starts reading `sectors` sectors of 1024 bytes to 0x4000.
fn read(m: &mut Machine, cmd: u8, sectors: u8) {
    m.bus.wr8(0xe84000, 0xff);
    m.bus.wr8(0xe94007, 0x80);
    for b in [cmd, 0, 0, 0, 1, 3, 8, 0x35, 0xff] {
        m.bus.wr8(0xe94003, b);
    }
    for (off, v) in [
        (0x05, 0xb2),
        (0x06, 0x04),
        (0x0a, sectors * 4),
        (0x0b, 0),
        (0x0d, 0),
        (0x0e, 0x40),
        (0x0f, 0),
        (0x15, 0xe9),
        (0x16, 0x40),
        (0x17, 0x03),
        (0x07, 0x80),
    ] {
        m.bus.wr8(0xe84000 + off, v);
    }
}

fn opm(m: &mut Machine, reg: u8, v: u8) {
    m.bus.wr8(0xe90001, reg);
    m.bus.wr8(0xe90003, v);
}

fn note(m: &mut Machine, on: bool) {
    for (r, v) in [
        (0x20, 0xc7),
        (0x28, 0x4a),
        (0x58, 1),
        (0x78, 0),
        (0x98, 31),
        (0xf8, 0x0f),
    ] {
        opm(m, r, v);
    }
    opm(m, 0x08, if on { 0x78 } else { 0 });
}

/// A machine that has finished booting.
fn settled() -> Machine {
    let mut m = machine(true);
    m.insert_disk(0, &disk(), false);
    run(&mut m, 300);
    assert!(!m.hurrying());
    m
}

#[test]
fn off_by_default() {
    let mut m = machine(false);
    m.insert_disk(0, &disk(), false);
    run(&mut m, 5);
    read(&mut m, 0x46, 8);
    run(&mut m, 1);
    assert!(m.bus.dma.ch[0].mtc > 7000);
    assert!(!m.hurrying());
}

#[test]
fn moves_a_whole_track_in_one_frame() {
    let mut m = settled();
    read(&mut m, 0x46, 8);
    run(&mut m, 1);
    assert_eq!(m.bus.dma.ch[0].csr & 0x80, 0x80);
    assert_eq!(&m.bus.ram[0x4000..0x6000], &disk()[..8192]);
}

#[test]
fn diagnostic_reads_keep_their_pace() {
    let mut m = settled();
    read(&mut m, 0x42, 4);
    run(&mut m, 1);
    assert!(m.bus.dma.ch[0].mtc > 3000);
}

#[test]
fn hurries_through_boot_and_long_loads() {
    let mut m = machine(true);
    assert!(!m.hurrying(), "nothing to boot from");
    m.insert_disk(0, &disk(), false);
    assert!(m.hurrying());
    run(&mut m, 200);
    assert!(!m.hurrying());

    read(&mut m, 0x46, 1);
    run(&mut m, 1);
    assert!(!m.hurrying(), "a single sector");
    run(&mut m, 100);

    read(&mut m, 0x46, 8);
    run(&mut m, 1);
    assert!(m.hurrying());
    run(&mut m, 100);
    assert!(!m.hurrying());

    m.reset();
    assert!(m.hurrying());
    m.set_fast_load(false);
    assert!(!m.hurrying());
}

#[test]
fn sound_and_input_keep_the_normal_pace() {
    let mut m = settled();
    note(&mut m, true);
    read(&mut m, 0x46, 8);
    run(&mut m, 1);
    assert!(!m.hurrying());
    note(&mut m, false);
    run(&mut m, 100);

    m.key(0x1d, true);
    read(&mut m, 0x46, 8);
    run(&mut m, 1);
    assert!(!m.hurrying());
    run(&mut m, 100);

    m.joystick(0, 0x20);
    read(&mut m, 0x46, 8);
    run(&mut m, 1);
    assert!(!m.hurrying());
}

#[test]
fn setting_survives_loading_a_state() {
    let mut m = settled();
    let state = m.save_state();
    let mut other = machine(false);
    other.load_state(&state).unwrap();
    read(&mut other, 0x46, 8);
    run(&mut other, 1);
    assert!(other.bus.dma.ch[0].mtc > 7000);

    m.load_state(&state).unwrap();
    read(&mut m, 0x46, 8);
    run(&mut m, 1);
    assert_eq!(m.bus.dma.ch[0].mtc, 0);
}
