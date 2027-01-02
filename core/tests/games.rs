//! Compatibility checks that play real software from `media/`.
//! Each test is skipped when its disks are absent.
//!
//! Scenarios for your own disks go in `media/games/*.txt`, one per file:
//!
//! ```text
//! # Lines starting with # are comments. One step per line.
//! disk games/a.xdf        # up to two, relative to media/
//! wait 1200               # frames; "wait 5200 3200" uses the second with fast loading
//! key 1d                  # tap a scan code (hex)
//! joy 20 10               # hold joystick bits (hex) for 10 frames
//! click                   # left mouse button
//! shot                    # capture the screen for the checks below
//! size 256 256
//! lit 30 80               # percentage of lit pixels; also blue, yellow, green, cyan
//! sound 100               # sound is heard over the next 100 frames
//! written                 # something was written to a disk
//! ```

use x68k_core::Machine;

fn media_dir() -> String {
    std::env::var("X68K_MEDIA")
        .unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../media").into())
}

fn media(name: &str) -> Option<Vec<u8>> {
    std::fs::read(format!("{}/{name}", media_dir())).ok()
}

fn fast_load() -> bool {
    std::env::var_os("X68K_FAST_LOAD").is_some()
}

fn launch(disks: &[&str]) -> Option<Machine> {
    let load = || {
        let mut m = Machine::new(&media("iplrom.dat")?, &media("cgrom.dat")?).ok()?;
        for (i, d) in disks.iter().enumerate() {
            assert!(m.insert_disk(i, &media(d)?, false));
        }
        m.render = false;
        m.set_fast_load(fast_load());
        Some(m)
    };
    let m = load();
    if m.is_none() {
        eprintln!("skipped: {} not found", disks[0]);
    }
    m
}

fn wait(m: &mut Machine, n: usize) {
    for _ in 0..n {
        m.run_frame();
    }
}

fn key(m: &mut Machine, code: u8) {
    m.key(code, true);
    wait(m, 6);
    m.key(code, false);
    wait(m, 6);
}

fn joy(m: &mut Machine, bits: u8, n: usize) {
    m.joystick(0, bits);
    wait(m, n);
    m.joystick(0, 0);
    wait(m, 6);
}

fn click(m: &mut Machine) {
    m.mouse_buttons(1);
    wait(m, 10);
    m.mouse_buttons(0);
    wait(m, 10);
}

fn glide(m: &mut Machine, dx: i32, dy: i32, n: usize) {
    for _ in 0..n {
        m.mouse_move(dx, dy);
        m.run_frame();
    }
}

struct Shot {
    px: Vec<[i32; 3]>,
    size: (usize, usize),
}

fn shot(m: &mut Machine) -> Shot {
    m.render = true;
    wait(m, 2);
    m.render = false;
    let (fb, w, h) = m.framebuffer();
    let px = fb
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| [p[0] as i32, p[1] as i32, p[2] as i32])
        .collect();
    Shot { px, size: (w, h) }
}

impl Shot {
    /// Percentage of pixels matching `f`.
    fn share(&self, f: impl Fn(i32, i32, i32) -> bool) -> f64 {
        let n = self.px.iter().filter(|&&[r, g, b]| f(r, g, b)).count();
        100.0 * n as f64 / self.px.len() as f64
    }

    /// Number of pixels that differ from another shot of the same size.
    fn diff(&self, o: &Shot) -> usize {
        assert_eq!(self.size, o.size);
        self.px.iter().zip(&o.px).filter(|(a, b)| a != b).count()
    }

    #[track_caller]
    fn expect(&self, what: &str, got: f64, min: f64, max: f64) {
        assert!(
            (min..=max).contains(&got),
            "{what}: {got:.1}% is outside {min}..{max} ({:?})",
            self.size
        );
    }
}

fn blue(r: i32, _: i32, b: i32) -> bool {
    b > 150 && b > r + 60
}
fn yellow(r: i32, g: i32, b: i32) -> bool {
    r > 180 && g > 120 && b < 100
}
fn green(r: i32, g: i32, b: i32) -> bool {
    g > r + 20 && g > b + 20
}
fn cyan(r: i32, g: i32, b: i32) -> bool {
    g > r + 30 && b > r + 30
}

/// Checks that sound is playing over the next `n` frames.
#[track_caller]
fn expect_sound(m: &mut Machine, n: usize) {
    m.set_audio(true);
    m.take_audio();
    wait(m, n);
    let a = m.take_audio();
    m.set_audio(false);
    let rms = (a.iter().map(|&s| (s as f64).powi(2)).sum::<f64>() / a.len() as f64).sqrt();
    assert!(rms > 100.0, "too quiet: rms {rms:.0}");
}

fn play(script: &str) {
    let steps: Vec<Vec<&str>> = script
        .lines()
        .map(|l| l.split('#').next().unwrap().split_whitespace().collect())
        .filter(|v: &Vec<&str>| !v.is_empty())
        .collect();
    let disks: Vec<&str> = steps
        .iter()
        .filter(|v| v[0] == "disk")
        .map(|v| v[1])
        .collect();
    assert!((1..=2).contains(&disks.len()), "give one or two disks");
    let Some(mut m) = launch(&disks) else {
        return;
    };
    let mut screen: Option<Shot> = None;
    for v in &steps {
        let what = v.join(" ");
        let num = |i: usize| -> usize { v[i].parse().expect(&what) };
        let hex = || u8::from_str_radix(v[1], 16).expect(&what);
        let color: fn(i32, i32, i32) -> bool = match v[0] {
            "disk" => continue,
            "wait" => {
                let n = if fast_load() { v.len() - 1 } else { 1 };
                wait(&mut m, num(n));
                continue;
            }
            "key" => {
                key(&mut m, hex());
                continue;
            }
            "joy" => {
                joy(&mut m, hex(), num(2));
                continue;
            }
            "click" => {
                click(&mut m);
                continue;
            }
            "shot" => {
                screen = Some(shot(&mut m));
                continue;
            }
            "size" => {
                let s = screen.as_ref().expect("no shot before size");
                assert_eq!(s.size, (num(1), num(2)));
                continue;
            }
            "sound" => {
                expect_sound(&mut m, num(1));
                continue;
            }
            "written" => {
                let saved = m.bus.fdc.fdd.drives.iter().flatten().any(|d| d.dirty);
                assert!(saved, "nothing was written to disk");
                continue;
            }
            "lit" => |r, g, b| r.max(g).max(b) > 60,
            "blue" => blue,
            "yellow" => yellow,
            "green" => green,
            "cyan" => cyan,
            _ => panic!("unknown step: {what}"),
        };
        let pct = |i: usize| -> f64 { v[i].parse().expect(&what) };
        let s = screen.as_ref().expect("no shot before a color check");
        s.expect(&what, s.share(color), pct(1), pct(2));
    }
}

#[test]
fn scenarios_play() {
    let Ok(dir) = std::fs::read_dir(format!("{}/games", media_dir())) else {
        eprintln!("skipped: media/games not found");
        return;
    };
    let runs: Vec<_> = dir
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "txt"))
        .map(|p| {
            let script = std::fs::read_to_string(&p).unwrap();
            let name = p.file_name().unwrap().to_string_lossy().into_owned();
            let run = std::thread::Builder::new()
                .name(name.clone())
                .spawn(move || play(&script))
                .unwrap();
            (name, run)
        })
        .collect();
    let failed: Vec<String> = runs
        .into_iter()
        .filter_map(|(name, run)| run.join().err().map(|_| name))
        .collect();
    assert!(failed.is_empty(), "failed: {}", failed.join(", "));
}

#[test]
fn sx_window_follows_the_mouse() {
    let Some(mut m) = launch(&["disks/sx-window/disk.xdf"]) else {
        return;
    };
    wait(&mut m, 2500);
    let desk = shot(&mut m);
    let gray = |r: i32, g: i32, b: i32| (r - g).abs() < 16 && (g - b).abs() < 16 && r > 90;
    desk.expect("desktop", desk.share(gray), 90.0, 100.0);
    glide(&mut m, -10, -10, 60);
    glide(&mut m, 5, 3, 20);
    wait(&mut m, 10);
    let moved = shot(&mut m);
    assert!(
        (20..5000).contains(&desk.diff(&moved)),
        "pointer did not move"
    );
    m.mouse_buttons(2);
    wait(&mut m, 30);
    let menu = shot(&mut m);
    assert!(moved.diff(&menu) > 5000, "menu did not open");
}
