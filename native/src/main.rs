//! Native frontend for the handheld and the desktop.
//!
//! `x68k [disk|hard-disk|scsi-disk]...`
//! `x68k --serve [port|host|host:port] [disk|hard-disk|scsi-disk]...`
//! Settings come from `x68k.toml`, or from the file named by `--config`.
//! ROMs come from `$X68K_MEDIA`, then the settings file, then the usual firmware folders.

mod config;
mod input;
mod overlay;
mod serve;

use input::{poll_desktop, DesktopMouse, Input, Keyboard, Menu, Pad};
use overlay::present;
use sdl2::audio::AudioSpecDesired;
use sdl2::pixels::PixelFormatEnum;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use x68k_core::sound::SAMPLE_RATE;
use x68k_core::Machine;

fn main() {
    if let Err(e) = run() {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = env::args().skip(1).collect();
    let mut frames_limit = None;
    let mut shot = None;
    let mut media = Vec::new();
    let mut serve = None;
    let mut serve_listen = None;
    let mut config_path = None;
    let mut cli_kernel = None;
    let mut cli_bootdev = None;
    let mut cli_cpu = None;
    let mut cli_ipl = None;
    let mut cli_clock = None;
    let mut cli_ram = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--frames" => {
                frames_limit = Some(args.get(i + 1).ok_or("--frames")?.parse::<u32>().map_err(|e| e.to_string())?);
                i += 2;
            }
            "--shot" => {
                shot = Some(PathBuf::from(args.get(i + 1).ok_or("--shot")?));
                i += 2;
            }
            "--config" => {
                config_path = Some(PathBuf::from(args.get(i + 1).ok_or("--config")?));
                i += 2;
            }
            "--kernel" => {
                cli_kernel = Some(PathBuf::from(args.get(i + 1).ok_or("--kernel")?));
                i += 2;
            }
            "--bootdev" => {
                let s = args.get(i + 1).ok_or("--bootdev")?;
                let v = if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
                    u32::from_str_radix(hex, 16)
                } else {
                    s.parse::<u32>()
                }
                .map_err(|e| format!("--bootdev: {e}"))?;
                cli_bootdev = Some(v);
                i += 2;
            }
            "--cpu" => {
                let v = args.get(i + 1).ok_or("--cpu")?.parse::<u32>().map_err(|e| e.to_string())?;
                if !matches!(v, 68000 | 68030 | 68040) {
                    return Err("--cpu must be 68000, 68030, or 68040".into());
                }
                cli_cpu = Some(v);
                i += 2;
            }
            "--ipl" => {
                cli_ipl = Some(PathBuf::from(args.get(i + 1).ok_or("--ipl")?));
                i += 2;
            }
            "--clock" => {
                let v = args.get(i + 1).ok_or("--clock")?.parse::<u32>().map_err(|e| e.to_string())?;
                if !(1..=50).contains(&v) {
                    return Err("--clock must be 1-50 (MHz)".into());
                }
                cli_clock = Some(v);
                i += 2;
            }
            "--ram" => {
                let v = args.get(i + 1).ok_or("--ram")?.parse::<u32>().map_err(|e| e.to_string())?;
                if !(1..=12).contains(&v) {
                    return Err("--ram must be 1-12 (MB)".into());
                }
                cli_ram = Some(v);
                i += 2;
            }
            "--serve" => {
                let value = args.get(i + 1).filter(|v| serve::looks_like_listen(v)).map(String::as_str);
                serve = Some(());
                serve_listen = value.map(str::to_string);
                i += if value.is_some() { 2 } else { 1 };
            }
            other if other.starts_with("--") => return Err(format!("unknown option {other}")),
            other => {
                media.push(other.to_string());
                i += 1;
            }
        }
    }
    let settings = config::load(config_path.as_deref())?;
    if media.is_empty() {
        media = settings
            .disks()
            .into_iter()
            .map(|path| path.to_string_lossy().into_owned())
            .collect();
    }
    if serve.is_some() {
        if frames_limit.is_some() || shot.is_some() {
            return Err("--serve does not take --frames or --shot".into());
        }
        let (host, port) = if let Some(value) = serve_listen.as_deref() {
            serve::parse_listen(Some(value))?
        } else {
            (
                settings.serve_host.unwrap_or_else(|| "127.0.0.1".into()),
                settings.serve_port.unwrap_or(8068),
            )
        };
        let disks = serve_disks(&media)?;
        return serve::run(&host, port, disks, settings.media);
    }

    let rom_dir = rom_dir(settings.media.as_deref())?;
    let ipl_path = cli_ipl
        .or(settings.ipl)
        .unwrap_or_else(|| rom_dir.join("iplrom.dat"));
    let ipl = fs::read(&ipl_path).map_err(|e| format!("{}: {e}", ipl_path.display()))?;
    let cg = fs::read(rom_dir.join("cgrom.dat")).map_err(|e| format!("cgrom.dat: {e}"))?;
    let mut machine = Machine::new(&ipl, &cg).map_err(|e| e.to_string())?;
    match cli_cpu.or(settings.cpu) {
        Some(68030) => machine.set_cpu_68030(true),
        Some(68040) => machine.set_cpu_68040(true),
        _ => {}
    }
    if let Some(mb) = cli_ram.or(settings.ram) {
        let size = mb << 20;
        machine.ram_size = size;
        machine.bus.set_ram_size(size);
        machine.reset();
    }
    if let Some(mhz) = cli_clock.or(settings.clock) {
        machine.clock_mhz = mhz as i32;
    }
    machine.set_fast_load(true);
    machine.set_audio(true);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    machine.set_time(now);

    let save_dir = save_dir(settings.saves);
    fs::create_dir_all(&save_dir).ok();
    let mut disks: [Option<Saved>; 2] = [None, None];
    let mut hdd: Vec<Saved> = Vec::new();
    let mut scsi: Vec<Saved> = Vec::new();
    let mut drive = 0;
    for path in &media {
        let path = PathBuf::from(path);
        if path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("hdf")) {
            if hdd.len() == x68k_core::sasi::SLOTS {
                return Err("only 16 hard disks can be attached".into());
            }
            let saved = Saved::open(&path, &save_dir)?;
            if !machine.attach_hdd(saved.bytes.clone()) {
                return Err(format!("{}: not a hard disk image", path.display()));
            }
            hdd.push(saved);
        } else if path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("hds")) {
            if scsi.len() == x68k_core::scsi::IDS {
                return Err("only 7 SCSI disks can be attached".into());
            }
            let saved = Saved::open(&path, &save_dir)?;
            if !machine.attach_scsi(saved.bytes.clone()) {
                return Err(format!("{}: not a SCSI disk image", path.display()));
            }
            scsi.push(saved);
        } else if drive < 2 {
            let saved = Saved::open(&path, &save_dir)?;
            if !machine.insert_disk(drive, &saved.bytes, false) {
                return Err(format!("{}: not a disk image", path.display()));
            }
            disks[drive] = Some(saved);
            drive += 1;
        }
    }

    if let Some(kernel_path) = cli_kernel.or(settings.kernel) {
        let elf = fs::read(&kernel_path).map_err(|e| format!("{}: {e}", kernel_path.display()))?;
        if elf.starts_with(&[0x1f, 0x8b]) {
            return Err(format!(
                "{}: kernel is gzip-compressed; decompress it first (e.g. gunzip)",
                kernel_path.display()
            ));
        }
        let bootdev = cli_bootdev
            .or(settings.bootdev)
            .unwrap_or(if scsi.is_empty() { 0 } else { 0xa110_0204 });
        if !machine.boot_netbsd_elf(&elf, bootdev, 0) {
            return Err(format!("{}: not a valid m68k ELF kernel", kernel_path.display()));
        }
    }

    let sdl = sdl2::init()?;
    let video = sdl.video()?;
    let audio = sdl.audio()?;
    let handheld = Path::new("/dev/input/event1").exists() && env::var_os("DISPLAY").is_none();
    let window = if handheld {
        video.window("x68k", 640, 480).fullscreen().build()
    } else {
        video.window("x68k", 768, 512).position_centered().resizable().build()
    }
    .map_err(|e| e.to_string())?;
    sdl2::hint::set("SDL_RENDER_SCALE_QUALITY", "0");
    let mut canvas = window.into_canvas().accelerated().present_vsync().build().map_err(|e| e.to_string())?;
    let creator = canvas.texture_creator();
    let mut texture = creator
        .create_texture_streaming(PixelFormatEnum::RGBA32, 768, 512)
        .map_err(|e| e.to_string())?;
    let mut tex_size = (768u32, 512u32);
    let spec = AudioSpecDesired {
        freq: Some(SAMPLE_RATE as i32),
        channels: Some(2),
        samples: Some(4096),
    };
    let queue = match audio.open_queue::<i16, _>(None, &spec) {
        Ok(queue) => {
            // Start with a cushion so the first slow frame does not underrun.
            let silence = vec![0i16; SAMPLE_RATE as usize / 8 * 2];
            let _ = queue.queue_audio(&silence);
            queue.resume();
            Some(queue)
        }
        Err(e) => {
            eprintln!("audio: {e}");
            None
        }
    };

    let mut events = sdl.event_pump()?;
    let mut mouse = DesktopMouse::default();
    let mut input = Input::open();
    let mut keys = Keyboard::default();
    let mut pad = Pad::default();
    let mut paused = false;
    let mut menu = Menu::default();
    let mut fast = false;
    let mut frames = 0u32;
    let mut shown = 0u32;
    let mut fps_frames = 0u32;
    let mut fps_at = Instant::now();
    let mut next = Instant::now();
    let mut flush_at = Instant::now();

    loop {
        if poll_desktop(&mut events, &mut machine, &mut mouse)? {
            flush(&mut machine, &disks, &hdd, &scsi)?;
            return Ok(());
        }
        input.poll(&mut machine, &mut keys, &mut pad, &mut paused, &mut menu, &mut fast);
        if input.quit {
            flush(&mut machine, &disks, &hdd, &scsi)?;
            return Ok(());
        }
        if paused {
            if let Some(queue) = &queue {
                queue.pause();
            }
            present(&mut canvas, &creator, &mut texture, &mut tex_size, &machine, &keys, paused, &menu)?;
            std::thread::sleep(Duration::from_millis(16));
            continue;
        }
        if let Some(queue) = &queue {
            queue.resume();
        }

        let step = Duration::from_secs_f64(machine.frame_seconds());
        let hurry = fast || machine.hurrying();
        if !hurry && Instant::now() < next {
            std::thread::sleep(next - Instant::now());
        }
        // Keep audio ahead, but do not let a slow frame spiral.
        let queued = queue.as_ref().map(|q| q.size() as usize / 4).unwrap_or(0);
        if !hurry && queued > SAMPLE_RATE as usize / 8 {
            std::thread::sleep(Duration::from_millis(2));
        }

        let draw = hurry || frames.is_multiple_of(2) || shown == 0;
        machine.render = draw;
        machine.run_frame();
        let samples = machine.take_audio();
        if let Some(queue) = &queue {
            if hurry {
                queue.pause();
                queue.clear();
            } else if !samples.is_empty() {
                // The handheld often runs below real time. Stretch the frame
                // so the device stays fed instead of crackling on underrun.
                let queued = queue.size() as usize / 4;
                let frames = samples.len() / 2;
                let target = SAMPLE_RATE as usize / 10;
                let out = if queued < target {
                    stretch_stereo(&samples, (target - queued).max(frames))
                } else {
                    samples
                };
                let _ = queue.queue_audio(&out);
            }
        }
        if draw {
            present(&mut canvas, &creator, &mut texture, &mut tex_size, &machine, &keys, paused, &menu)?;
            shown += 1;
        }
        frames += 1;
        fps_frames += 1;
        next += step;
        if Instant::now() > next + step * 4 {
            next = Instant::now();
        }
        if fps_at.elapsed() >= Duration::from_secs(1) {
            eprintln!("{fps_frames} fps");
            shown = 0;
            fps_frames = 0;
            fps_at = Instant::now();
        }
        if flush_at.elapsed() >= Duration::from_secs(2) {
            flush(&mut machine, &disks, &hdd, &scsi)?;
            flush_at = Instant::now();
        }
        if frames_limit.is_some_and(|n| frames >= n) {
            if let Some(path) = &shot {
                save_ppm(path, &machine)?;
            }
            flush(&mut machine, &disks, &hdd, &scsi)?;
            return Ok(());
        }
    }
}

fn stretch_stereo(input: &[i16], out_frames: usize) -> Vec<i16> {
    let in_frames = input.len() / 2;
    if in_frames == 0 || out_frames == 0 {
        return Vec::new();
    }
    if out_frames == in_frames {
        return input.to_vec();
    }
    let mut out = vec![0i16; out_frames * 2];
    let denom = (out_frames - 1).max(1) as f32;
    let last = (in_frames - 1) as f32;
    for i in 0..out_frames {
        let src = i as f32 * last / denom;
        let i0 = src.floor() as usize;
        let i1 = (i0 + 1).min(in_frames - 1);
        let frac = src - i0 as f32;
        for c in 0..2 {
            let a = input[i0 * 2 + c] as f32;
            let b = input[i1 * 2 + c] as f32;
            out[i * 2 + c] = (a + (b - a) * frac) as i16;
        }
    }
    out
}

fn save_ppm(path: &Path, machine: &Machine) -> Result<(), String> {
    let (fb, w, h) = machine.framebuffer();
    let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
    for px in fb.as_chunks::<4>().0 {
        out.extend_from_slice(&px[..3]);
    }
    fs::write(path, out).map_err(|e| e.to_string())
}

fn flush(machine: &mut Machine, disks: &[Option<Saved>; 2], hdd: &[Saved], scsi: &[Saved]) -> Result<(), String> {
    for (i, slot) in disks.iter().enumerate() {
        let Some(saved) = slot else { continue };
        let Some(disk) = machine.bus.fdc.fdd.drives[i].as_mut() else { continue };
        if disk.dirty {
            saved.write(&disk.export())?;
            disk.dirty = false;
        }
    }
    for (slot, saved) in hdd.iter().enumerate() {
        let Some(disk) = machine.bus.sasi.disks[slot].as_mut() else { continue };
        if disk.is_dirty() {
            saved.write(&disk.data)?;
            disk.take_pending();
        }
    }
    for (id, saved) in scsi.iter().enumerate() {
        let Some(disk) = machine.bus.scsi.disks[id].as_mut() else { continue };
        if disk.is_dirty() {
            saved.write(&disk.data)?;
            disk.take_pending();
        }
    }
    Ok(())
}

struct Saved {
    path: PathBuf,
    bytes: Vec<u8>,
}

impl Saved {
    fn open(original: &Path, save_dir: &Path) -> Result<Self, String> {
        let name = original.file_name().ok_or("bad path")?;
        let path = save_dir.join(name);
        let src = if path.exists() { &path } else { original };
        let bytes = fs::read(src).map_err(|e| format!("{}: {e}", src.display()))?;
        Ok(Self { path, bytes })
    }

    fn write(&self, bytes: &[u8]) -> Result<(), String> {
        fs::write(&self.path, bytes).map_err(|e| format!("{}: {e}", self.path.display()))
    }
}

fn serve_disks(media: &[String]) -> Result<Vec<PathBuf>, String> {
    let mut disks = Vec::new();
    let mut floppies = 0;
    let mut hdds = 0;
    let mut scsis = 0;
    for path in media {
        let path = PathBuf::from(path);
        if !path.is_file() {
            return Err(format!("{}: not found", path.display()));
        }
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        if ext.eq_ignore_ascii_case("hdf") {
            hdds += 1;
            if hdds > x68k_core::sasi::SLOTS {
                return Err("only 16 hard disks can be served".into());
            }
        } else if ext.eq_ignore_ascii_case("hds") {
            scsis += 1;
            if scsis > x68k_core::scsi::IDS {
                return Err("only 7 SCSI disks can be served".into());
            }
        } else {
            floppies += 1;
            if floppies > 2 {
                return Err("only two floppy disks can be served".into());
            }
        }
        disks.push(path);
    }
    Ok(disks)
}

fn rom_dir(configured: Option<&Path>) -> Result<PathBuf, String> {
    if let Ok(dir) = env::var("X68K_MEDIA") {
        return Ok(PathBuf::from(dir));
    }
    if let Some(dir) = configured {
        return Ok(dir.to_path_buf());
    }
    let dirs = [
        PathBuf::from("media"),
        PathBuf::from("/mnt/vendor/deep/retro/system/keropi"),
        PathBuf::from("/mnt/vendor/deep/retro/system"),
    ];
    dirs.into_iter()
        .find(|d| d.join("iplrom.dat").is_file() && d.join("cgrom.dat").is_file())
        .ok_or_else(|| "iplrom.dat and cgrom.dat not found".into())
}

fn save_dir(configured: Option<PathBuf>) -> PathBuf {
    if let Some(dir) = configured {
        return dir;
    }
    if Path::new("/mnt/mmc/save").is_dir() {
        PathBuf::from("/mnt/mmc/save/x68k")
    } else {
        PathBuf::from("saves")
    }
}
