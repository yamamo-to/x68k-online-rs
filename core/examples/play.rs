//! Scripted headless run for checking games.
//!
//! `play <disk0> [disk1|-] <step>...`
//! Steps: `w300` wait 300 frames, `k1d` tap a scan code (hex),
//! `j20:30` hold joystick bits (hex) for 30 frames,
//! `m4,-2,1,30` move the mouse by (4, -2) every frame for 30 frames with
//! buttons 1 held (left 1, right 2), `s:name` save name.ppm,
//! `o1:name.xdf` write out the disk in drive 1,
//! `h:name.hdf` write out the hard disk attached from `$X68K_HDD`,
//! `a:name` start recording audio, `e` save it as name.wav.

use std::fs;
use x68k_core::Machine;

struct Rec(Option<(String, Vec<i16>)>);

fn wait(m: &mut Machine, rec: &mut Rec, n: u32) {
    for i in 0..n {
        m.render = i + 2 >= n;
        m.run_frame();
        if let Some((_, buf)) = &mut rec.0 {
            buf.extend(m.take_audio());
        }
    }
}

fn save_wav(name: &str, buf: &[i16]) {
    let rate = x68k_core::sound::SAMPLE_RATE;
    let len = buf.len() as u32 * 2;
    let mut w = b"RIFF".to_vec();
    w.extend((36 + len).to_le_bytes());
    w.extend(b"WAVEfmt ");
    for v in [16u32, 0x0002_0001, rate, rate * 4, 0x0010_0004] {
        w.extend(v.to_le_bytes());
    }
    w.extend(b"data");
    w.extend(len.to_le_bytes());
    w.extend(buf.iter().flat_map(|s| s.to_le_bytes()));
    fs::write(format!("{name}.wav"), w).unwrap();
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dir = std::env::var("X68K_MEDIA").unwrap_or("media".into());
    let load = |f: &str| fs::read(f).expect(f);
    let mut m = Machine::new(
        &load(&format!("{dir}/iplrom.dat")),
        &load(&format!("{dir}/cgrom.dat")),
    )
    .unwrap();
    let hdd = std::env::var("X68K_HDD").ok();
    if let Some(f) = &hdd {
        assert!(m.attach_hdd(load(f)));
    }
    m.set_fast_load(std::env::var_os("X68K_FAST_LOAD").is_some());
    let mut steps = &args[..];
    for d in 0..2 {
        if steps[0] != "-" {
            m.insert_disk(d, &load(&steps[0]), false);
        }
        steps = &steps[1..];
    }
    let mut rec = Rec(None);
    let t = std::time::Instant::now();
    for s in steps {
        let hex = |v: &str| u8::from_str_radix(v, 16).unwrap();
        match s.split_at(1) {
            ("w", n) => wait(&mut m, &mut rec, n.parse().unwrap()),
            ("k", c) => {
                m.key(hex(c), true);
                wait(&mut m, &mut rec, 6);
                m.key(hex(c), false);
                wait(&mut m, &mut rec, 6);
            }
            ("j", c) => {
                let (b, n) = c.split_once(':').unwrap_or((c, "6"));
                m.joystick(0, hex(b));
                wait(&mut m, &mut rec, n.parse().unwrap());
                m.joystick(0, 0);
                wait(&mut m, &mut rec, 6);
            }
            ("m", c) => {
                let v: Vec<i32> = c.split(',').map(|v| v.parse().unwrap()).collect();
                m.mouse_buttons(v[2] as u8);
                for _ in 0..v[3] {
                    m.mouse_move(v[0], v[1]);
                    wait(&mut m, &mut rec, 1);
                }
            }
            ("h", c) => fs::write(&c[1..], &m.bus.sasi.disks[0].as_ref().unwrap().data).unwrap(),
            ("o", c) => {
                let (d, name) = c.split_once(':').unwrap();
                let d: usize = d.parse().unwrap();
                let f = &m.bus.fdc.fdd;
                let disk = f.drives[d].as_ref().or(f.ejected[d].as_ref()).unwrap();
                fs::write(name, disk.export()).unwrap();
            }
            ("s", name) => {
                let (fb, w, h) = m.framebuffer();
                let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
                for px in fb.as_chunks::<4>().0 {
                    ppm.extend_from_slice(&px[..3]);
                }
                fs::write(format!("{}.ppm", &name[1..]), ppm).unwrap();
                let v = &m.bus.video;
                eprintln!(
                    "{name} {w}x{h} pc={:06x} vc={:02x?} crtc={:02x?}",
                    m.cpu.pc,
                    v.vc,
                    &v.regs[0x28..0x2a]
                );
            }
            ("a", name) => {
                m.set_audio(true);
                rec.0 = Some((name[1..].into(), Vec::new()));
            }
            ("e", _) => {
                let (name, buf) = rec.0.take().unwrap();
                m.set_audio(false);
                save_wav(&name, &buf);
            }
            _ => panic!("unknown step {s}"),
        }
    }
    eprintln!("{} frames in {:?}", m.frames, t.elapsed());
}
