//! SASI hard disk tests with a synthetic ROM.

use x68k_core::bus::{CGROM_SIZE, IPL_SIZE};
use x68k_core::{Machine, StateError, sasi};

const DATA: u32 = 0xe96001;
const STATUS: u32 = 0xe96003;
const SIZE: usize = (1 << 20) + 256;

/// A machine whose CPU idles in STOP.
fn bare() -> Machine {
    let mut ipl = vec![0u8; IPL_SIZE];
    ipl[0x10000..0x10008].copy_from_slice(&[0, 0, 0x80, 0, 0, 0xff, 0, 0x10]);
    // stop #$2700 ; bra.s -6
    ipl[0x10010..0x10016].copy_from_slice(&[0x4e, 0x72, 0x27, 0x00, 0x60, 0xfa]);
    let mut m = Machine::new(&ipl, &vec![0; CGROM_SIZE]).unwrap();
    m.render = false;
    m
}

fn image() -> Vec<u8> {
    (0..SIZE).map(|i| (i % 251) as u8).collect()
}

fn machine() -> Machine {
    let mut m = bare();
    assert!(m.attach_hdd(image()));
    m
}

fn command(m: &mut Machine, cmd: u8, unit: u8, block: u32, n: u8) {
    m.bus.wr8(0xe96007, 1);
    assert_eq!(m.bus.rd8(STATUS), 0x02);
    m.bus.wr8(STATUS, 0);
    assert_eq!(m.bus.rd8(STATUS), 0x0b);
    let b = block.to_be_bytes();
    for v in [cmd, unit << 5 | b[1], b[2], b[3], n, 0] {
        m.bus.wr8(DATA, v);
    }
}

fn status(m: &mut Machine) -> u8 {
    assert_eq!(m.bus.rd8(STATUS), 0x0f);
    let s = m.bus.rd8(DATA);
    assert_eq!(m.bus.rd8(STATUS), 0x1f);
    assert_eq!(m.bus.rd8(DATA), 0);
    assert_eq!(m.bus.rd8(STATUS), 0);
    s
}

fn read(m: &mut Machine, block: u32) -> Vec<u8> {
    command(m, 0x08, 0, block, 1);
    assert_eq!(m.bus.rd8(STATUS), 0x07);
    let out = (0..256).map(|_| m.bus.rd8(DATA)).collect();
    assert_eq!(status(m), 0);
    out
}

fn write(m: &mut Machine, block: u32, v: u8) {
    command(m, 0x0a, 0, block, 1);
    assert_eq!(m.bus.rd8(STATUS), 0x03);
    for _ in 0..256 {
        m.bus.wr8(DATA, v);
    }
    assert_eq!(status(m), 0);
}

fn disk(m: &mut Machine) -> &mut sasi::HardDisk {
    m.bus.sasi.disks[0].as_mut().unwrap()
}

/// Starts a DMA read of 60 KB to 0x10000.
fn dma_read(m: &mut Machine) {
    command(m, 0x08, 0, 0, 240);
    m.bus.wr8(0xe84040, 0xff);
    for (off, v) in [
        (0x05, 0xb2),
        (0x06, 0x04),
        (0x0a, 240),
        (0x0b, 0),
        (0x0d, 1),
        (0x0e, 0),
        (0x0f, 0),
        (0x15, 0xe9),
        (0x16, 0x60),
        (0x17, 0x01),
        (0x07, 0x80),
    ] {
        m.bus.wr8(0xe84040 + off, v);
    }
}

#[test]
fn absent_drive_stays_silent() {
    let mut m = bare();
    assert!(!m.attach_hdd(vec![0; 1000]));
    m.bus.wr8(0xe96007, 1);
    assert_eq!(m.bus.rd8(STATUS), 0);
    assert!(m.save_state().starts_with(b"X68KRS\0\x01"));
}

#[test]
fn reads_and_writes_blocks() {
    let mut m = machine();
    assert_eq!(read(&mut m, 3), image()[768..1024]);
    assert!(!disk(&mut m).is_dirty());
    let last = (SIZE / 256 - 1) as u32;
    write(&mut m, last, 0xaa);
    assert_eq!(read(&mut m, last), [0xaa; 256]);
    assert_eq!(disk(&mut m).take_pending(), [(64, vec![0xaa; 256])]);
    assert!(!disk(&mut m).is_dirty());

    let changes = disk(&mut m).changes();
    let bytes = sasi::encode(&changes);
    assert_eq!(sasi::decode(&bytes, SIZE), Some(changes.clone()));
    assert_eq!(sasi::decode(&bytes[..100], SIZE), None);
    assert_eq!(sasi::decode(&bytes, 1 << 20), None);
}

#[test]
fn reports_errors_and_interrupts() {
    let mut m = machine();
    m.bus.wr8(0xe9c003, 0x60);
    m.bus.wr8(0xe9c001, 8);
    command(&mut m, 0x00, 1, 0, 0);
    assert!(m.bus.irq.is_pending(1));
    assert_eq!(m.bus.irq.ioc_ack(), 0x62);
    assert_eq!(status(&mut m), 2);
    command(&mut m, 0x03, 1, 0, 0);
    let sense: Vec<u8> = (0..4).map(|_| m.bus.rd8(DATA)).collect();
    assert_eq!(sense[..2], [0x7f, 0x20]);
    assert_eq!(status(&mut m), 0);

    command(&mut m, 0x08, 0, (SIZE / 256) as u32, 1);
    assert_eq!(status(&mut m), 2);

    command(&mut m, 0xc2, 0, 0, 0);
    for _ in 0..10 {
        m.bus.wr8(DATA, 0);
    }
    assert_eq!(status(&mut m), 0);
}

#[test]
fn fast_loading_speeds_up_transfers() {
    let moved = |fast| {
        let mut m = machine();
        m.set_fast_load(fast);
        assert_eq!(m.hurrying(), fast);
        dma_read(&mut m);
        m.run_frame();
        let n = 240 * 256 - m.bus.dma.ch[1].mtc as usize;
        for _ in 0..30 {
            m.run_frame();
        }
        assert_eq!(m.bus.dma.ch[1].mtc, 0);
        assert_eq!(m.bus.ram[0x10000..0x1f000], image()[..0xf000]);
        n
    };
    let (normal, fast) = (moved(false), moved(true));
    assert!((3000..10000).contains(&normal), "{normal}");
    assert!(fast > normal * 5, "{fast}");
}

#[test]
fn states_keep_only_changes() {
    let mut m = machine();
    let plain = bare().save_state().len();
    write(&mut m, 10, 1);
    dma_read(&mut m);
    m.run_frame();
    let state = m.save_state();
    assert!(state.len() < plain + 0x20000);

    finish_dma(&mut m);
    write(&mut m, 10, 2);
    write(&mut m, 2000, 3);
    disk(&mut m).take_pending();
    m.load_state(&state).unwrap();
    assert_eq!(disk(&mut m).take_pending().len(), 2);
    finish_dma(&mut m);
    assert_eq!(m.bus.ram[0x10a00..0x10b00], [1; 256]);
    assert_eq!(read(&mut m, 10), [1; 256]);
    assert_eq!(read(&mut m, 2000), image()[2000 * 256..2001 * 256]);

    assert_eq!(bare().load_state(&state), Err(StateError::OtherDisk));
    let mut other = bare();
    other.attach_hdd(vec![0; SIZE]);
    assert_eq!(other.load_state(&state), Err(StateError::OtherDisk));
    assert_eq!(
        m.load_state(&bare().save_state()),
        Err(StateError::OtherDisk)
    );
    assert!(m.load_state(&state[..state.len() - 0x20000]).is_err());
}

fn select(m: &mut Machine, id: u8) {
    m.bus.wr8(0xe96007, 1 << id);
    assert_eq!(m.bus.rd8(STATUS), 0x02);
    m.bus.wr8(STATUS, 0);
    assert_eq!(m.bus.rd8(STATUS), 0x0b);
}

fn command_on(m: &mut Machine, id: u8, cmd: u8, unit: u8, block: u32, n: u8) {
    select(m, id);
    let b = block.to_be_bytes();
    for v in [cmd, unit << 5 | b[1], b[2], b[3], n, 0] {
        m.bus.wr8(DATA, v);
    }
}

fn read_on(m: &mut Machine, id: u8, unit: u8, block: u32) -> Vec<u8> {
    command_on(m, id, 0x08, unit, block, 1);
    assert_eq!(m.bus.rd8(STATUS), 0x07);
    let out = (0..256).map(|_| m.bus.rd8(DATA)).collect();
    assert_eq!(status(m), 0);
    out
}

#[test]
fn reads_each_attached_drive() {
    let mut m = bare();
    let mut a = image();
    let mut b = image();
    let mut c = image();
    a[0] = 0x11;
    b[0] = 0x22;
    c[0] = 0x33;
    assert!(m.attach_hdd(a));
    assert!(m.attach_hdd(b));
    assert!(m.attach_hdd_slot(2, c));
    assert_eq!(read_on(&mut m, 0, 0, 0)[0], 0x11);
    assert_eq!(read_on(&mut m, 0, 1, 0)[0], 0x22);
    assert_eq!(read_on(&mut m, 1, 0, 0)[0], 0x33);

    // An empty controller does not answer selection.
    m.bus.wr8(0xe96007, 1 << 2);
    assert_eq!(m.bus.rd8(STATUS), 0);

    command_on(&mut m, 1, 0x00, 1, 0, 0);
    assert_eq!(status(&mut m), 2);

    command_on(&mut m, 0, 0x0a, 1, 0, 1);
    for _ in 0..256 {
        m.bus.wr8(DATA, 0x44);
    }
    assert_eq!(status(&mut m), 0);
    let state = m.save_state();
    assert!(state.starts_with(b"X68KRS\0\x03"));
    command_on(&mut m, 0, 0x0a, 1, 0, 1);
    for _ in 0..256 {
        m.bus.wr8(DATA, 0);
    }
    assert_eq!(status(&mut m), 0);
    m.load_state(&state).unwrap();
    assert_eq!(read_on(&mut m, 0, 1, 0)[0], 0x44);

    let mut other = bare();
    other.attach_hdd(image());
    assert_eq!(other.load_state(&state), Err(StateError::OtherDisk));
}

fn finish_dma(m: &mut Machine) {
    for _ in 0..30 {
        m.run_frame();
    }
    assert_eq!(status(m), 0);
}
