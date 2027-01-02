//! Boots Human68k when firmware is present in `media/` (or `$X68K_MEDIA`).

use x68k_core::Machine;

fn media(name: &str) -> Option<Vec<u8>> {
    let dir = std::env::var("X68K_MEDIA")
        .unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../media").into());
    std::fs::read(format!("{dir}/{name}")).ok()
}

/// Reads the text screen back by matching 8x16 cells against the CGROM font.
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

#[test]
fn human68k_boots_and_accepts_keys() {
    let (Some(ipl), Some(cg), Some(disk)) =
        (media("iplrom.dat"), media("cgrom.dat"), media("disk.xdf"))
    else {
        eprintln!("skipped: firmware not found");
        return;
    };
    let mut m = Machine::new(&ipl, &cg).unwrap();
    m.insert_disk(0, &disk, false);
    m.render = false;
    let mut text = String::new();
    for _ in 0..30 {
        for _ in 0..50 {
            m.run_frame();
        }
        text = screen_text(&m);
        if text.contains("Command version") {
            break;
        }
    }
    assert!(text.contains("Command version"), "{text}");
    for _ in 0..100 {
        m.run_frame();
    }

    // "ver" + Enter
    for code in [0x2d, 0x13, 0x14, 0x1d] {
        m.key(code, true);
        m.key(code, false);
    }
    for _ in 0..30 {
        m.run_frame();
    }
    m.render = true;
    m.run_frame();
    let text = screen_text(&m);
    assert!(text.contains("A>ver"), "{text}");
    assert!(text.contains("Human68k"), "{text}");
    let (fb, w, h) = m.framebuffer();
    assert_eq!((w, h), (768, 512));
    assert!(fb.as_chunks::<4>().0.iter().any(|p| p[0] > 128));
}

#[test]
fn waits_for_disk_and_survives_reset() {
    let (Some(ipl), Some(cg), Some(disk)) =
        (media("iplrom.dat"), media("cgrom.dat"), media("disk.xdf"))
    else {
        eprintln!("skipped: firmware not found");
        return;
    };
    let mut m = Machine::new(&ipl, &cg).unwrap();
    m.render = false;
    for _ in 0..400 {
        m.run_frame();
    }
    // 0xff0598 is the IPL's fatal error loop.
    assert_ne!(m.cpu.pc & 0xffffff, 0xff0598);
    assert!(m.bus.video.tvram.iter().any(|&b| b != 0));

    m.insert_disk(0, &disk, false);
    for round in 0..2 {
        let mut text = String::new();
        for _ in 0..30 {
            for _ in 0..50 {
                m.run_frame();
            }
            text = screen_text(&m);
            if text.contains("Command version") {
                break;
            }
        }
        assert!(text.contains("Command version"), "round {round}: {text}");
        m.reset();
    }
}

fn run(m: &mut Machine, n: usize) {
    for _ in 0..n {
        m.run_frame();
    }
}

fn boot_human(m: &mut Machine) {
    for _ in 0..40 {
        run(m, 50);
        if screen_text(m).contains("Command version") {
            run(m, 100);
            return;
        }
    }
    panic!("Human68k did not boot:\n{}", screen_text(m));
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
        run(m, 2);
        m.key(code, false);
        run(m, 2);
    }
    run(m, 200);
}

/// Wraps an XDF image in the D88 container.
fn to_d88(xdf: &[u8]) -> Vec<u8> {
    let mut d = vec![0u8; 0x2b0];
    d[0x1b] = 0x20;
    for (t, track) in xdf.chunks(8192).enumerate() {
        let at = d.len() as u32;
        d[0x20 + t * 4..0x24 + t * 4].copy_from_slice(&at.to_le_bytes());
        for (i, s) in track.chunks(1024).enumerate() {
            d.extend([(t / 2) as u8, (t % 2) as u8, i as u8 + 1, 3, 8, 0]);
            d.extend([0; 8]);
            d.extend([0, 4]);
            d.extend(s);
        }
    }
    let len = d.len() as u32;
    d[0x1c..0x20].copy_from_slice(&len.to_le_bytes());
    d
}

fn has_file(image: &[u8], name: &[u8]) -> bool {
    image.windows(name.len()).any(|w| w == name)
}

#[test]
fn human68k_writes_to_blank_and_d88_disks() {
    let (Some(ipl), Some(cg), Some(disk)) =
        (media("iplrom.dat"), media("cgrom.dat"), media("disk.xdf"))
    else {
        eprintln!("skipped: firmware not found");
        return;
    };
    let blank = x68k_core::fdc::blank_disk();
    let mut m = Machine::new(&ipl, &cg).unwrap();
    m.render = false;
    m.insert_disk(0, &to_d88(&disk), false);
    m.insert_disk(1, &blank, false);
    boot_human(&mut m);

    type_line(&mut m, "copy config.sys b:saved.txt");
    type_line(&mut m, "dir b:");
    let text = screen_text(&m);
    assert!(text.contains("saved"), "{text}");
    let out = m.bus.fdc.fdd.drives[1].as_ref().unwrap();
    assert!(out.dirty && has_file(&out.image[0x1400..0x2c00], b"saved   txt"));

    m.eject_disk(1);
    run(&mut m, 30);
    m.insert_disk(1, &to_d88(&blank), false);
    run(&mut m, 30);
    type_line(&mut m, "copy config.sys b:again.txt");
    let state = m.save_state();
    m.load_state(&state).unwrap();
    type_line(&mut m, "dir b:");
    let text = screen_text(&m);
    assert!(text.contains("again"), "{text}");
    assert!(has_file(
        &m.bus.fdc.fdd.drives[1].as_ref().unwrap().export(),
        b"again   txt"
    ));
}

#[test]
fn blank_disk_explains_itself_and_ejects() {
    let (Some(ipl), Some(cg)) = (media("iplrom.dat"), media("cgrom.dat")) else {
        eprintln!("skipped: firmware not found");
        return;
    };
    let mut m = Machine::new(&ipl, &cg).unwrap();
    m.render = false;
    m.insert_disk(0, &x68k_core::fdc::blank_disk(), false);
    run(&mut m, 600);
    let text = screen_text(&m);
    assert!(text.contains("This is a data disk."), "{text}");
    m.key(0x1d, true);
    m.key(0x1d, false);
    run(&mut m, 100);
    assert!(m.bus.fdc.fdd.drives[0].is_none());
}

#[test]
fn human68k_boots_sooner_with_fast_loading() {
    let (Some(ipl), Some(cg), Some(disk)) =
        (media("iplrom.dat"), media("cgrom.dat"), media("disk.xdf"))
    else {
        eprintln!("skipped: firmware not found");
        return;
    };
    let mut m = Machine::new(&ipl, &cg).unwrap();
    m.render = false;
    m.set_fast_load(true);
    m.insert_disk(0, &disk, false);
    let mut paced = 0;
    while !screen_text(&m).contains("Command version") {
        assert!(m.frames < 700, "{}", screen_text(&m));
        paced += !m.hurrying() as u32;
        run(&mut m, 1);
    }
    assert!(paced < 100, "{paced} frames at normal pace");
    run(&mut m, 300);
    assert!(!m.hurrying());
    type_line(&mut m, "ver");
    assert!(screen_text(&m).contains("A>ver"));
}

fn tap(m: &mut Machine, keys: &[u8], wait: usize) {
    for &k in keys {
        m.key(k, true);
        run(m, 6);
        m.key(k, false);
        run(m, 6);
    }
    run(m, wait);
}

#[test]
fn formats_and_boots_a_hard_disk() {
    let (Some(ipl), Some(cg), Some(floppy)) =
        (media("iplrom.dat"), media("cgrom.dat"), media("disk.xdf"))
    else {
        eprintln!("skipped: firmware not found");
        return;
    };
    let mut m = Machine::new(&ipl, &cg).unwrap();
    m.render = false;
    m.set_fast_load(true);
    m.insert_disk(0, &floppy, false);
    assert!(m.attach_hdd(x68k_core::sasi::blank_disk()));
    boot_human(&mut m);

    const ENTER: u8 = 0x1d;
    const UP: u8 = 0x3c;
    const DOWN: u8 = 0x3e;
    const YES: u8 = 0x16;
    type_line(&mut m, "format");
    run(&mut m, 200);
    // The SCSI board records its host ID, so FORMAT no longer asks for it.
    tap(&mut m, &[DOWN, ENTER], 200);
    // Initialize the drive as 40 MB.
    tap(&mut m, &[ENTER], 100);
    tap(&mut m, &[DOWN, DOWN, ENTER], 100);
    tap(&mut m, &[YES], 600);
    // Create a 10 MB partition with the system on it.
    tap(&mut m, &[UP, UP, UP, ENTER], 100);
    tap(&mut m, &[ENTER], 60);
    tap(&mut m, &[0x02, 0x0b, ENTER], 60);
    tap(&mut m, &[DOWN, DOWN, DOWN, ENTER], 100);
    tap(&mut m, &[YES], 2500);
    let hdd = m.bus.sasi.disks[0].as_ref().unwrap();
    assert_eq!(&hdd.data[0x400..0x404], b"X68K", "{}", screen_text(&m));
    assert_eq!(&hdd.data[0x410..0x418], b"Human68k", "{}", screen_text(&m));

    m.eject_disk(0);
    m.reset();
    boot_human(&mut m);
    let state = m.save_state();
    type_line(&mut m, "copy command.x saved.x");
    let saved = |m: &Machine| has_file(&m.bus.sasi.disks[0].as_ref().unwrap().data, b"saved   x");
    assert!(saved(&m), "{}", screen_text(&m));
    m.load_state(&state).unwrap();
    assert!(!saved(&m));
}
