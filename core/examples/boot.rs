//! Headless boot: `cargo run --release --example boot -- [frames] [keys] [out.ppm]`

use std::fs;
use x68k_core::Machine;

fn scancode(c: char) -> u8 {
    const ROWS: [(&str, u8); 4] = [
        ("1234567890", 0x02),
        ("qwertyuiop", 0x11),
        ("asdfghjkl", 0x1e),
        ("zxcvbnm", 0x2a),
    ];
    for (row, base) in ROWS {
        if let Some(i) = row.find(c) {
            return base + i as u8;
        }
    }
    match c {
        ' ' => 0x35,
        '|' => 0x1d,
        _ => 0,
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let frames: u32 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(600);
    let keys = args.get(2).cloned().unwrap_or_default();
    let out = args.get(3).cloned().unwrap_or("out.ppm".into());
    let dir = std::env::var("X68K_MEDIA").unwrap_or("media".into());
    let load = |f: &str| fs::read(format!("{dir}/{f}")).expect(f);

    let mut m = Machine::new(&load("iplrom.dat"), &load("cgrom.dat")).unwrap();
    m.insert_disk(0, &load("disk.xdf"), false);
    let t = std::time::Instant::now();
    for i in 0..frames {
        m.run_frame();
        if i % 100 == 0 {
            eprintln!("frame {i}: pc={:06x} sr={:04x}", m.cpu.pc, m.cpu.get_sr());
        }
    }
    eprintln!("{frames} frames in {:?}", t.elapsed());
    for c in keys.chars() {
        for down in [true, false] {
            m.key(scancode(c), down);
            m.run_frame();
        }
    }
    for _ in 0..120 {
        m.run_frame();
    }
    eprintln!("end: pc={:06x} halted={}", m.cpu.pc, m.cpu.is_halted());
    let (fb, w, h) = m.framebuffer();
    let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
    for px in fb.as_chunks::<4>().0 {
        ppm.extend_from_slice(&px[..3]);
    }
    fs::write(out, ppm).unwrap();
}
