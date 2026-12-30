//! Save state tests.

use x68k_core::bus::{CGROM_SIZE, IPL_SIZE};
use x68k_core::fdc::XDF_SIZE;
use x68k_core::{Machine, StateError};

fn rom() -> Vec<u8> {
    let mut ipl = vec![0u8; IPL_SIZE];
    ipl[0x10000..0x10008].copy_from_slice(&[0, 0, 0x80, 0, 0, 0xff, 0, 0x10]);
    // addq.l #1,d0 ; move.l d0,$4000.w ; bra.s -8
    ipl[0x10010..0x10018].copy_from_slice(&[0x52, 0x80, 0x21, 0xc0, 0x40, 0x00, 0x60, 0xf8]);
    ipl
}

fn machine() -> Machine {
    let mut m = Machine::new(&rom(), &vec![0; CGROM_SIZE]).unwrap();
    m.set_audio(true);
    m
}

fn run(m: &mut Machine, frames: u32) -> Vec<i16> {
    let mut audio = Vec::new();
    for _ in 0..frames {
        m.run_frame();
        audio.extend(m.take_audio());
    }
    audio
}

fn busy_machine() -> Machine {
    let mut m = machine();
    m.insert_disk(0, &vec![7; XDF_SIZE], false);
    let b = &mut m.bus;
    for (r, v) in [
        (0x20, 0xc4),
        (0x28, 0x4a),
        (0x40, 2),
        (0x60, 0x20),
        (0x80, 31),
        (0x50, 1),
        (0x70, 0),
        (0x90, 31),
        (0xd0, 6),
        (0x18, 0xc0),
        (0x19, 0xc0),
        (0x38, 0x40),
        (0x08, 0x78),
    ] {
        b.wr8(0xe90001, r);
        b.wr8(0xe90003, v);
    }
    b.ram[0x10000..0x18000].fill(0x3b);
    b.wr8(0xe9a005, 8);
    b.wr8(0xe92001, 2);
    for (off, v) in [
        (0x05, 0x32),
        (0x06, 4),
        (0x0a, 0x80),
        (0x0d, 1),
        (0x15, 0xe9),
        (0x16, 0x20),
        (0x17, 3),
        (0x07, 0x80),
    ] {
        b.wr8(0xe840c0 + off, v);
    }
    b.wr8(0xe82202, 0xff);
    b.wr8(0xe82203, 0xff);
    b.wr8(0xe82500, 0x06);
    b.wr8(0xe82501, 0xe4);
    b.wr8(0xe82601, 0x20);
    b.wr8(0xe00000, 0xa5);
    run(&mut m, 5);
    // Leave a floppy read half done.
    m.bus.wr8(0xe94007, 0x80);
    for v in [0x46, 0, 0, 0, 1, 3, 2, 0x35, 0xff, 0] {
        if m.bus.fdc.data_ready() {
            break;
        }
        m.bus.wr8(0xe94003, v);
    }
    assert_eq!(m.bus.rd8(0xe94003), 7);
    m.key(0x1e, true);
    m
}

#[test]
fn restored_machine_continues_identically() {
    let mut a = busy_machine();
    let state = a.save_state();
    assert!(state.len() < 4 << 20, "{}", state.len());
    let mut b = machine();
    b.load_state(&state).unwrap();
    assert!(b.save_state() == state);
    assert_eq!(&b.framebuffer().0[..4], &[255; 4]);

    let audio = run(&mut a, 20);
    assert!(audio.iter().any(|&v| v != 0));
    assert!(run(&mut b, 20) == audio);
    assert!(a.save_state() == b.save_state());
    assert!(a.framebuffer() == b.framebuffer());

    // Loading over a running machine works too.
    a.eject_disk(0);
    a.load_state(&state).unwrap();
    assert!(run(&mut a, 20) == audio);
    assert!(a.save_state() == b.save_state());
}

#[test]
fn bad_states_are_rejected() {
    let mut m = busy_machine();
    let state = m.save_state();
    assert_eq!(m.load_state(b"hello"), Err(StateError::Format));
    assert_eq!(m.load_state(&state[..100]), Err(StateError::Corrupt));
    let mut junk = state.clone();
    junk[200..2000].fill(0xff);
    assert_eq!(m.load_state(&junk), Err(StateError::Corrupt));

    let mut other = rom();
    other[0] = 1;
    let o = Machine::new(&other, &vec![0; CGROM_SIZE]).unwrap();
    assert_eq!(m.load_state(&o.save_state()), Err(StateError::OtherRom));
    assert!(m.save_state() == state);
}

#[test]
fn font_can_be_replaced() {
    let mut m = machine();
    assert!(m.set_font(&[1; 10]).is_err());
    m.set_font(&vec![0x42; CGROM_SIZE]).unwrap();
    assert_eq!(m.bus.rd8(0xf00000), 0x42);
}

fn media(name: &str) -> Option<Vec<u8>> {
    let dir = std::env::var("X68K_MEDIA")
        .unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../media").into());
    std::fs::read(format!("{dir}/{name}")).ok()
}

#[test]
fn states_taken_during_boot_restore() {
    let (Some(ipl), Some(cg), Some(disk)) =
        (media("iplrom.dat"), media("cgrom.dat"), media("disk.xdf"))
    else {
        eprintln!("skipped: firmware not found");
        return;
    };
    let mut a = Machine::new(&ipl, &cg).unwrap();
    let mut b = Machine::new(&ipl, &cg).unwrap();
    a.render = false;
    b.render = false;
    a.insert_disk(0, &disk, false);
    for _ in 0..12 {
        run(&mut a, 37);
        b.load_state(&a.save_state()).unwrap();
        run(&mut a, 3);
        run(&mut b, 3);
        assert!(a.save_state() == b.save_state(), "frame {}", a.frames);
    }
}
