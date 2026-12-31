//! SCSI board header, IOCS and boot.

use x68k_core::bus::{CGROM_SIZE, IPL_SIZE};
use x68k_core::StateError;
use x68k_core::Machine;

const SIZE: usize = 2 << 20;

fn image(mark: u8) -> Vec<u8> {
    let mut data = vec![0u8; SIZE];
    data[..8].copy_from_slice(b"X68SCSI1");
    data[1024] = 0x60;
    data[1025] = 0x1e;
    data[2048] = mark;
    data
}

/// A Human68k SCSI disk with one partition and the test driver.
fn human_disk() -> Vec<u8> {
    let mut data = vec![0u8; SIZE];
    data[..8].copy_from_slice(b"X68SCSI1");
    data[1024] = 0x60;
    data[1025] = 0x1e;
    data[0x800..0x804].copy_from_slice(b"X68K");
    let sectors = (SIZE / 1024) as u32;
    data[0x804..0x808].copy_from_slice(&sectors.to_be_bytes());
    data[0x808..0x80c].copy_from_slice(&sectors.to_be_bytes());
    data[0x810..0x818].copy_from_slice(b"Human68k");
    data[0x818..0x81c].copy_from_slice(&32u32.to_be_bytes());
    let part = sectors - 32;
    data[0x81c..0x820].copy_from_slice(&part.to_be_bytes());
    let driver = include_bytes!("scsi_driver.bin");
    data[0x0c00..0x0c00 + driver.len()].copy_from_slice(driver);
    let boot = 32 * 1024;
    data[boot] = 0x60;
    data[boot + 1] = 0x1e;
    // Big-endian BPB at the usual boot-sector offset.
    let bpb = boot + 0x0b;
    data[bpb..bpb + 2].copy_from_slice(&1024u16.to_be_bytes());
    data[bpb + 2] = 1;
    data[bpb + 3] = 2;
    data[bpb + 4..bpb + 6].copy_from_slice(&1u16.to_be_bytes());
    data[bpb + 6..bpb + 8].copy_from_slice(&192u16.to_be_bytes());
    data[bpb + 8..bpb + 10].copy_from_slice(&(part as u16).to_be_bytes());
    data[bpb + 10] = 0xf7;
    data[bpb + 11] = 6;
    // FAT12: reserved sector, then two 6-sector FATs, then the root directory.
    // Cluster 2 holds TEST.TXT.
    for fat in [1usize, 7] {
        let at = boot + fat * 1024;
        data[at..at + 6].copy_from_slice(&[0xf7, 0xff, 0xff, 0xff, 0x0f, 0x00]);
    }
    let root = boot + 13 * 1024;
    data[root..root + 11].copy_from_slice(b"TEST    TXT");
    data[root + 11] = 0x20;
    data[root + 26..root + 28].copy_from_slice(&2u16.to_le_bytes());
    let body = b"scsi ok\r\n";
    data[root + 28..root + 32].copy_from_slice(&(body.len() as u32).to_le_bytes());
    let cluster = boot + 19 * 1024;
    data[cluster..cluster + body.len()].copy_from_slice(body);
    data
}

fn machine() -> Machine {
    let mut ipl = vec![0u8; IPL_SIZE];
    // Reset SSP and PC. The program installs its own trap #15 handler.
    ipl[0x10000..0x10008].copy_from_slice(&[0, 0, 0x80, 0, 0, 0xff, 0x00, 0x10]);
    let mut m = Machine::new(&ipl, &vec![0; CGROM_SIZE]).unwrap();
    m.render = false;
    m
}

fn run_until(m: &mut Machine, addr: usize, value: u8) {
    for _ in 0..40 {
        m.run_frame();
        if m.bus.ram[addr] == value {
            return;
        }
    }
}

/// Minimal IOCS: `$80` stores a vector, `$f5` jumps to `$7d4`.
fn install_iocs(m: &mut Machine) {
    let handler: &[u8] = &[
        0x0c, 0x00, 0x00, 0x80, // cmpi.b #$80,d0
        0x66, 0x16, // bne.s not_int
        0x30, 0x01, // move.w d1,d0
        0x02, 0x40, 0x01, 0xff, // andi.w #$1ff,d0
        0xe5, 0x48, // lsl.w #2,d0
        0x20, 0x40, // movea.l d0,a0
        0x20, 0x10, // move.l (a0),d0
        0x20, 0x89, // move.l a1,(a0)
        0x4e, 0x73, // rte
        0x0c, 0x00, 0x00, 0xf5, // not_int: cmpi.b #$f5,d0
        0x66, 0x08, // bne.s fail
        0x20, 0x79, 0x00, 0x00, 0x07, 0xd4, // movea.l $7d4,a0
        0x4e, 0x90, // jsr (a0)
        0x4e, 0x73, // rte
        0x70, 0xff, // fail: moveq #-1,d0
        0x4e, 0x73, // rte
    ];
    m.bus.ram[0x7000..0x7000 + handler.len()].copy_from_slice(handler);
    m.bus.ram[0xbc..0xc0].copy_from_slice(&0x7000u32.to_be_bytes());
}

#[test]
fn spc_reports_an_idle_controller() {
    let mut m = machine();
    m.reset();
    assert_eq!(m.bus.rd8(0xea0000), 0xff);
    assert_eq!(m.bus.rd8(0xea000d) & 0xf8, 0);
    assert_eq!(m.bus.rd8(0xea000d) & 1, 1);
}

#[test]
fn board_header_matches_the_external_scsi_rom() {
    let mut m = machine();
    let sig: Vec<u8> = (0..6).map(|i| m.bus.rd8(0xea0044 + i)).collect();
    assert_eq!(sig, b"SCSIEX");
    let init = u32::from_be_bytes([
        m.bus.rd8(0xea0040),
        m.bus.rd8(0xea0041),
        m.bus.rd8(0xea0042),
        m.bus.rd8(0xea0043),
    ]);
    let boot = u32::from_be_bytes([
        m.bus.rd8(0xea0020),
        m.bus.rd8(0xea0021),
        m.bus.rd8(0xea0022),
        m.bus.rd8(0xea0023),
    ]);
    assert_eq!(init, 0xea0060);
    assert_eq!(boot, 0xea00f8);
    assert_eq!(m.bus.rd8(0xea0000), 0xff);
    let magic: Vec<u8> = (0..8).map(|i| m.bus.rd8(boot - 8 + i)).collect();
    assert_eq!(magic, b"Human68k");
}

#[test]
fn iocs_reads_and_writes_a_disk() {
    let mut m = machine();
    let prog: &[u8] = &[
        0x4e, 0xb9, 0x00, 0xea, 0x00, 0x60, // jsr init
        0x22, 0x7c, 0x00, 0x00, 0x50, 0x00, // movea.l #$5000,a1
        0x74, 0x00, // moveq #0,d2
        0x76, 0x01, // moveq #1,d3
        0x78, 0x00, // moveq #0,d4
        0x7a, 0x02, // moveq #2,d5
        0x72, 0x21, // moveq #$21,d1
        0x70, 0xf5, // moveq #$f5,d0
        0x4e, 0x4f, // trap #15
        0x23, 0xc0, 0x00, 0x00, 0x30, 0x04, // move.l d0,$3004
        0x13, 0xfc, 0x00, 0xa5, 0x00, 0x00, 0x30, 0x00, // move.b #$a5,$3000
        0x4e, 0x72, 0x27, 0x00, // stop
    ];
    // Program lives in RAM; reset starts in ROM, so copy it after reset.
    assert!(m.attach_scsi(image(0x5a)));
    m.reset();
    install_iocs(&mut m);
    m.bus.ram[0x1000..0x1000 + prog.len()].copy_from_slice(prog);
    m.cpu.pc = 0x1000;
    m.cpu.invalidate_prefetch();
    run_until(&mut m, 0x3000, 0xa5);
    assert_eq!(m.bus.ram[0x3000], 0xa5, "pc={:06x}", m.cpu.pc);
    assert_eq!(&m.bus.ram[0x3004..0x3008], &[0, 0, 0, 0]);
    assert_eq!(&m.bus.ram[0x5000..0x5008], b"X68SCSI1");
    assert_eq!(m.bus.sram[0x6f], b'V');

    m.bus.ram[0x5000] = 0x11;
    let prog: &[u8] = &[
        0x22, 0x7c, 0x00, 0x00, 0x50, 0x00,
        0x74, 0x01,
        0x76, 0x01,
        0x78, 0x00,
        0x7a, 0x02,
        0x72, 0x22,
        0x70, 0xf5,
        0x4e, 0x4f,
        0x13, 0xfc, 0x00, 0xa5, 0x00, 0x00, 0x30, 0x00,
        0x4e, 0x72, 0x27, 0x00,
    ];
    m.bus.ram[0x3000] = 0;
    m.bus.ram[0x6000..0x6000 + prog.len()].copy_from_slice(prog);
    m.cpu.stopped = 0;
    m.cpu.pc = 0x6000;
    m.cpu.invalidate_prefetch();
    run_until(&mut m, 0x3000, 0xa5);
    assert_eq!(m.bus.scsi.disks[0].as_ref().unwrap().data[1024], 0x11);
}

#[test]
fn board_startup_loads_the_scsi_boot_block() {
    let mut data = image(0);
    data[1024] = 0x60;
    data[1025] = 0xfe;
    let mut m = machine();
    assert!(m.attach_scsi(data));
    m.reset();
    let prog: &[u8] = &[
        0x20, 0x79, 0x00, 0xea, 0x00, 0x20, // movea.l $ea0020,a0
        0x4e, 0x90, // jsr (a0)
        0x4e, 0x72, 0x27, 0x00,
    ];
    m.bus.ram[0x1000..0x1000 + prog.len()].copy_from_slice(prog);
    m.cpu.pc = 0x1000;
    m.cpu.invalidate_prefetch();
    for _ in 0..10 {
        m.run_frame();
        if m.bus.ram[0x2000] == 0x60 && (m.cpu.pc & 0xffffff) < 0x2100 {
            break;
        }
    }
    assert_eq!(&m.bus.ram[0x2000..0x2002], &[0x60, 0xfe]);
    assert!(m.cpu.pc & 0xffffff < 0x2100, "pc={:06x}", m.cpu.pc);
}

#[test]
fn states_keep_scsi_changes() {
    let mut m = machine();
    assert!(m.attach_scsi(image(0)));
    m.reset();
    m.bus.scsi.disks[0].as_mut().unwrap().write(1, &[0x33; 1024], 1024);
    let state = m.save_state();
    assert!(state.starts_with(b"X68KRS\0\x04"));
    m.bus.scsi.disks[0].as_mut().unwrap().write(1, &[0x44; 1024], 1024);
    m.load_state(&state).unwrap();
    assert_eq!(m.bus.scsi.disks[0].as_ref().unwrap().data[1024], 0x33);

    let mut other = machine();
    assert_eq!(other.load_state(&state), Err(StateError::OtherDisk));
}

#[test]
fn installer_copies_the_disk_driver() {
    let mut m = machine();
    assert!(m.attach_scsi(human_disk()));
    m.reset();
    install_iocs(&mut m);
    let prog: &[u8] = &[
        0x22, 0x7c, 0x00, 0x00, 0x80, 0x00, // movea.l #$8000,a1
        0x74, 0x00, // moveq #0,d2
        0x4e, 0xb9, 0x00, 0xea, 0x00, 0xb0, // jsr installer
        0x23, 0xc2, 0x00, 0x00, 0x30, 0x00, // move.l d2,$3000
        0x13, 0xfc, 0x00, 0xa5, 0x00, 0x00, 0x30, 0x04, // move.b #$a5,$3004
        0x4e, 0x72, 0x27, 0x00,
    ];
    m.bus.ram[0x1000..0x1000 + prog.len()].copy_from_slice(prog);
    m.cpu.pc = 0x1000;
    m.cpu.invalidate_prefetch();
    run_until(&mut m, 0x3004, 0xa5);
    assert_eq!(&m.bus.ram[0x3000..0x3004], &[0, 0, 0, 1], "pc={:06x}", m.cpu.pc);
    assert_eq!(&m.bus.ram[0x800e..0x8016], b"\x01SCSIHD ");
    let strat = u32::from_be_bytes(m.bus.ram[0x8006..0x800a].try_into().unwrap());
    assert_eq!(strat, 0x8000 + 0x18);
    assert_eq!(m.bus.ram[0x8016], 1);
    assert_eq!(m.bus.sram[0x6f], b'V');
}

#[test]
fn copied_driver_reads_the_partition_table() {
    let mut m = machine();
    assert!(m.attach_scsi(human_disk()));
    m.reset();
    install_iocs(&mut m);
    // Copy and relocate the driver, then call its init entry.
    let driver = human_disk()[0x0c00..0x8000].to_vec();
    m.bus.ram[0x8000..0x8000 + driver.len()].copy_from_slice(&driver);
    for off in [6usize, 10] {
        let ptr = u32::from_be_bytes(m.bus.ram[0x8000 + off..0x8004 + off].try_into().unwrap());
        m.bus.ram[0x8000 + off..0x8004 + off].copy_from_slice(&(ptr + 0x8000).to_be_bytes());
    }
    let prog: &[u8] = &[
        0x4e, 0xb9, 0x00, 0xea, 0x00, 0x60, // jsr init board
        0x41, 0xf9, 0x00, 0x00, 0x90, 0x00, // lea $9000,a0 request
        0x10, 0xbc, 0x00, 0x16, // move.b #$16,(a0)
        0x42, 0x28, 0x00, 0x02, // clr.b 2(a0)
        0x2a, 0x48, // movea.l a0,a5
        0x74, 0x01, // moveq #1,d2
        0x22, 0x7c, 0x00, 0x00, 0x80, 0x00, // movea.l #$8000,a1
        0x28, 0x69, 0x00, 0x06, // movea.l 6(a1),a4
        0x4e, 0x94, // jsr (a4)
        0x28, 0x69, 0x00, 0x0a, // movea.l 10(a1),a4
        0x4e, 0x94, // jsr (a4)
        0x13, 0xf9, 0x00, 0x00, 0x90, 0x03, 0x00, 0x00, 0x30, 0x00, // move.b $9003,$3000
        0x13, 0xfc, 0x00, 0xa5, 0x00, 0x00, 0x30, 0x04,
        0x4e, 0x72, 0x27, 0x00,
    ];
    m.bus.ram[0x1000..0x1000 + prog.len()].copy_from_slice(prog);
    m.cpu.pc = 0x1000;
    m.cpu.invalidate_prefetch();
    run_until(&mut m, 0x3004, 0xa5);
    assert_eq!(m.bus.ram[0x3004], 0xa5, "pc={:06x}", m.cpu.pc);
    assert_eq!(m.bus.ram[0x3000], 0, "status");
    assert_eq!(m.bus.ram[0x8016], 1);
}

#[test]
fn human68k_reads_an_attached_scsi_disk() {
    let (Some(ipl), Some(cg), Some(floppy)) = (media("iplrom.dat"), media("cgrom.dat"), media("disk.xdf")) else {
        eprintln!("skipped: firmware not found");
        return;
    };
    let mut m = Machine::new(&ipl, &cg).unwrap();
    m.render = false;
    assert!(m.insert_disk(0, &floppy, false));
    assert!(m.attach_scsi(human_disk()));
    m.reset();
    let mut text = String::new();
    for _ in 0..40 {
        for _ in 0..50 {
            m.run_frame();
        }
        text = screen_text(&m);
        if text.contains("Command version") {
            break;
        }
    }
    assert!(
        text.contains("Command version") && m.bus.scsi.transferred > 1024,
        "Human68k did not read the SCSI disk, pc={:06x} sram={:02x} moved={} frames={}\n{text}",
        m.cpu.pc,
        m.bus.sram[0x6f],
        m.bus.scsi.transferred,
        m.frames
    );
    for _ in 0..100 {
        m.run_frame();
    }
    let before = m.bus.scsi.transferred;
    type_line(&mut m, "dir c:");
    let text = screen_text(&m);
    assert!(
        text.contains("TEST"),
        "SCSI directory was not listed, transferred {} -> {}:\n{text}",
        before,
        m.bus.scsi.transferred
    );
}

fn screen_text(m: &Machine) -> String {
    let t = &m.bus.video.tvram;
    let font = &m.bus.font[0x3a800..0x3a800 + 256 * 16];
    let mut out = String::new();
    for row in 0..32 {
        for col in 0..96 {
            let cell: Vec<u8> = (0..16)
                .map(|y| {
                    let a = (row * 16 + y) * 128 + col;
                    t[a] | t[a + 0x20000]
                })
                .collect();
            let ch = (0x20..0x7fu8)
                .find(|&c| font[c as usize * 16..c as usize * 16 + 16] == cell[..])
                .unwrap_or(b'?');
            out.push(ch as char);
        }
        out.push('\n');
    }
    out
}

fn type_line(m: &mut Machine, line: &str) {
    let rows = [
        (0x02, "1234567890-"),
        (0x11, "qwertyuiop"),
        (0x1e, "asdfghjkl;:"),
        (0x2a, "zxcvbnm,./"),
        (0x35, " "),
        (0x1d, "\n"),
    ];
    for c in line.chars().chain(['\n']) {
        let code = rows
            .iter()
            .find_map(|&(base, row)| Some(base + row.find(c)? as u8))
            .unwrap();
        m.key(code, true);
        for _ in 0..2 {
            m.run_frame();
        }
        m.key(code, false);
        for _ in 0..2 {
            m.run_frame();
        }
    }
    for _ in 0..200 {
        m.run_frame();
    }
}

fn run(m: &mut Machine, n: usize) {
    for _ in 0..n {
        m.run_frame();
    }
}

fn tap(m: &mut Machine, codes: &[u8], wait: usize) {
    for &code in codes {
        m.key(code, true);
        run(m, 2);
        m.key(code, false);
        run(m, 2);
    }
    run(m, wait);
}

fn boot_human(m: &mut Machine) -> String {
    let mut text = String::new();
    for _ in 0..40 {
        run(m, 50);
        text = screen_text(m);
        if text.contains("Command version") {
            run(m, 100);
            return screen_text(m);
        }
    }
    text
}

#[test]
fn formats_and_reads_a_scsi_disk() {
    let (Some(ipl), Some(cg), Some(floppy)) = (media("iplrom.dat"), media("cgrom.dat"), media("disk.xdf")) else {
        eprintln!("skipped: firmware not found");
        return;
    };
    let mut m = Machine::new(&ipl, &cg).unwrap();
    m.render = false;
    m.set_fast_load(true);
    assert!(m.insert_disk(0, &floppy, false));
    assert!(m.attach_scsi(x68k_core::scsi::blank_disk()));
    m.reset();
    let text = boot_human(&mut m);
    assert!(text.contains("Command version"), "{text}");

    const ENTER: u8 = 0x1d;
    const UP: u8 = 0x3c;
    const DOWN: u8 = 0x3e;
    const YES: u8 = 0x16;
    type_line(&mut m, "format");
    run(&mut m, 300);
    tap(&mut m, &[DOWN, DOWN, ENTER], 800);
    tap(&mut m, &[ENTER], 400);
    tap(&mut m, &[ENTER], 400);
    tap(&mut m, &[YES], 4000);
    tap(&mut m, &[0x35], 200);
    tap(&mut m, &[UP, UP, UP, ENTER], 300);
    tap(&mut m, &[ENTER], 80);
    tap(&mut m, &[0x02, 0x0b, ENTER], 80);
    tap(&mut m, &[DOWN, DOWN, DOWN, ENTER], 120);
    tap(&mut m, &[YES], 3000);

    let disk = m.bus.scsi.disks[0].as_ref().unwrap();
    assert!(disk.data.starts_with(b"X68SCSI1"), "{}", screen_text(&m));
    assert_eq!(&disk.data[0x800..0x804], b"X68K");
    assert_eq!(&disk.data[0x810..0x818], b"Human68k");

    // This IPL starts Human68k from the floppy. The SCSI disk is read after that.
    m.reset();
    let text = boot_human(&mut m);
    assert!(
        text.contains("Command version") && m.bus.scsi.transferred > 1024,
        "Human68k did not read the formatted SCSI disk, transferred={}\n{text}",
        m.bus.scsi.transferred
    );
    type_line(&mut m, "dir c:");
    let text = screen_text(&m);
    assert!(text.contains("COMMAND"), "{text}");
}

fn media(name: &str) -> Option<Vec<u8>> {
    let dir = std::env::var("X68K_MEDIA").unwrap_or_else(|_| {
        concat!(env!("CARGO_MANIFEST_DIR"), "/../media").into()
    });
    std::fs::read(std::path::Path::new(&dir).join(name)).ok()
}
