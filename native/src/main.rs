//! Native frontend for the handheld and the desktop.
//!
//! `x68k [disk|hard-disk|scsi-disk]...`
//! `x68k --serve [port|host|host:port] [disk|hard-disk|scsi-disk]...`
//! Settings come from `x68k.toml`, or from the file named by `--config`.
//! ROMs come from `$X68K_MEDIA`, then the settings file, then the usual firmware folders.

mod config;
mod serve;

use sdl2::audio::AudioSpecDesired;
use sdl2::keyboard::Keycode;
use sdl2::pixels::PixelFormatEnum;
use sdl2::rect::Rect;
use sdl2::render::{Canvas, Texture};
use sdl2::video::Window;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use x68k_core::sound::SAMPLE_RATE;
use x68k_core::Machine;

const SHIFT: u8 = 0x70;
const ENTER: u8 = 0x1d;
const SPACE: u8 = 0x35;
#[cfg(target_os = "linux")]
const ESC: u8 = 0x01;
const BS: u8 = 0x0f;
const UP: u8 = 0x3c;
const DOWN: u8 = 0x3e;
const LEFT: u8 = 0x3b;
const RIGHT: u8 = 0x3d;

// Linux evdev codes printed on the RG40XX V. The firmware reports A as 304.
#[cfg(target_os = "linux")]
const EV_A: u16 = 304;
#[cfg(target_os = "linux")]
const EV_B: u16 = 305;
#[cfg(target_os = "linux")]
const EV_Y: u16 = 306;
#[cfg(target_os = "linux")]
const EV_X: u16 = 307;
#[cfg(target_os = "linux")]
const EV_L: u16 = 308;
#[cfg(target_os = "linux")]
const EV_R: u16 = 309;
#[cfg(target_os = "linux")]
const EV_SELECT: u16 = 310;
#[cfg(target_os = "linux")]
const EV_START: u16 = 311;
#[cfg(target_os = "linux")]
const EV_MENU: u16 = 312;
#[cfg(target_os = "linux")]
#[allow(dead_code)]
const EV_L2: u16 = 314;
#[cfg(target_os = "linux")]
const EV_R2: u16 = 315;

const ROWS: [&str; 4] = ["abcdefghijklm", "nopqrstuvwxyz", "0123456789", " -.,/"];
const MENU_ITEMS: [&str; 4] = ["つづける", "キーボード", "リセット", "終了"];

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

#[derive(Default)]
struct DesktopMouse {
    captured: bool,
    buttons: u8,
}

impl DesktopMouse {
    fn set_captured(&mut self, on: bool, machine: &mut Machine) {
        if self.captured == on {
            return;
        }
        self.captured = on;
        let flag = if on {
            sdl2::sys::SDL_bool::SDL_TRUE
        } else {
            sdl2::sys::SDL_bool::SDL_FALSE
        };
        unsafe {
            sdl2::sys::SDL_SetRelativeMouseMode(flag);
        }
        if !on && self.buttons != 0 {
            self.buttons = 0;
            machine.mouse_buttons(0);
        }
    }
}

fn poll_desktop(
    events: &mut sdl2::EventPump,
    machine: &mut Machine,
    mouse: &mut DesktopMouse,
) -> Result<bool, String> {
    // rust-sdl2 0.37 panics on event numbers it does not know, including the
    // SDL3 window events that sdl2-compat reports. Read the queue directly.
    events.pump_events();
    loop {
        let mut raw = sdl2::sys::SDL_Event { type_: 0 };
        let got = unsafe { sdl2::sys::SDL_PollEvent(&mut raw) };
        if got == 0 {
            return Ok(false);
        }
        let kind = unsafe { raw.type_ };
        if kind == sdl2::sys::SDL_EventType::SDL_QUIT as u32 {
            mouse.set_captured(false, machine);
            return Ok(true);
        }
        if kind == sdl2::sys::SDL_EventType::SDL_WINDOWEVENT as u32 {
            let win = unsafe { raw.window };
            if win.event == sdl2::sys::SDL_WindowEventID::SDL_WINDOWEVENT_FOCUS_LOST as u8 {
                mouse.set_captured(false, machine);
            }
            continue;
        }
        if kind == sdl2::sys::SDL_EventType::SDL_MOUSEMOTION as u32 {
            if mouse.captured {
                let m = unsafe { raw.motion };
                machine.mouse_move(m.xrel, m.yrel);
            }
            continue;
        }
        if kind == sdl2::sys::SDL_EventType::SDL_MOUSEBUTTONDOWN as u32
            || kind == sdl2::sys::SDL_EventType::SDL_MOUSEBUTTONUP as u32
        {
            let b = unsafe { raw.button };
            let down = kind == sdl2::sys::SDL_EventType::SDL_MOUSEBUTTONDOWN as u32;
            if !mouse.captured {
                if down && b.button == sdl2::sys::SDL_BUTTON_LEFT as u8 {
                    mouse.set_captured(true, machine);
                }
                continue;
            }
            let bit = match b.button as u32 {
                sdl2::sys::SDL_BUTTON_LEFT => 1,
                sdl2::sys::SDL_BUTTON_RIGHT => 2,
                _ => 0,
            };
            if bit != 0 {
                if down {
                    mouse.buttons |= bit;
                } else {
                    mouse.buttons &= !bit;
                }
                machine.mouse_buttons(mouse.buttons);
            }
            continue;
        }
        if kind != sdl2::sys::SDL_EventType::SDL_KEYDOWN as u32
            && kind != sdl2::sys::SDL_EventType::SDL_KEYUP as u32
        {
            continue;
        }
        let key = unsafe { raw.key };
        let Some(code) = Keycode::from_i32(key.keysym.sym) else { continue };
        if kind == sdl2::sys::SDL_EventType::SDL_KEYDOWN as u32 {
            if key.repeat != 0 {
                continue;
            }
            if code == Keycode::Escape && mouse.captured {
                mouse.set_captured(false, machine);
            } else if let Some(scan) = desktop_key(code) {
                machine.key(scan, true);
            } else if code == Keycode::Escape {
                return Ok(true);
            }
        } else if let Some(scan) = desktop_key(code) {
            machine.key(scan, false);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn present<'a>(
    canvas: &mut Canvas<Window>,
    creator: &'a sdl2::render::TextureCreator<sdl2::video::WindowContext>,
    texture: &mut Texture<'a>,
    tex_size: &mut (u32, u32),
    machine: &Machine,
    keys: &Keyboard,
    paused: bool,
    menu: &Menu,
) -> Result<(), String> {
    let (fb, w, h) = machine.framebuffer();
    if *tex_size != (w as u32, h as u32) {
        *texture = creator
            .create_texture_streaming(PixelFormatEnum::RGBA32, w as u32, h as u32)
            .map_err(|e| e.to_string())?;
        *tex_size = (w as u32, h as u32);
    }
    texture.update(None, fb, w * 4).map_err(|e| e.to_string())?;
    canvas.set_draw_color(sdl2::pixels::Color::RGB(0, 0, 0));
    canvas.clear();
    let (cw, ch) = canvas.output_size().map_err(|e| e.to_string())?;
    // The X68000 monitor is 4:3. Square framebuffer pixels would leave side bars.
    let (dw, dh) = if cw * 3 > ch * 4 {
        (((ch as f32) * 4.0 / 3.0) as u32, ch)
    } else {
        (cw, ((cw as f32) * 3.0 / 4.0) as u32)
    };
    let dst = Rect::new(((cw - dw) / 2) as i32, ((ch - dh) / 2) as i32, dw, dh);
    canvas.copy(texture, None, dst).map_err(|e| e.to_string())?;
    if keys.open {
        draw_keyboard(canvas, machine, keys, cw, ch)?;
    }
    if menu.open {
        draw_menu(canvas, machine, menu, cw, ch)?;
    } else if paused {
        draw_banner(canvas, machine, "一時停止", cw, ch)?;
    }
    canvas.present();
    Ok(())
}

fn draw_banner(canvas: &mut Canvas<Window>, machine: &Machine, text: &str, cw: u32, ch: u32) -> Result<(), String> {
    let w = text_width(text) + 24;
    let x = ((cw as i32) - w) / 2;
    let y = (ch as i32) / 2 - 16;
    canvas.set_draw_color(sdl2::pixels::Color::RGBA(0, 0, 0, 210));
    canvas.fill_rect(Rect::new(x, y, w as u32, 32)).map_err(|e| e.to_string())?;
    blit_text(canvas, &machine.bus.font, text, x + 12, y + 8, false)?;
    Ok(())
}

fn draw_menu(canvas: &mut Canvas<Window>, machine: &Machine, menu: &Menu, cw: u32, ch: u32) -> Result<(), String> {
    let box_w = 220u32;
    let box_h = 148u32;
    let x = ((cw - box_w) / 2) as i32;
    let y = ((ch - box_h) / 2) as i32;
    canvas.set_draw_color(sdl2::pixels::Color::RGBA(0, 0, 0, 220));
    canvas.fill_rect(Rect::new(x, y, box_w, box_h)).map_err(|e| e.to_string())?;
    for (i, label) in MENU_ITEMS.iter().enumerate() {
        let row_y = y + 12 + i as i32 * 28;
        if i == menu.index {
            canvas.set_draw_color(sdl2::pixels::Color::RGB(40, 90, 70));
            canvas.fill_rect(Rect::new(x + 10, row_y - 4, box_w - 20, 24)).ok();
        }
        blit_text(canvas, &machine.bus.font, label, x + 24, row_y, i == menu.index)?;
    }
    blit_text(canvas, &machine.bus.font, "A 決定   B 閉じる", x + 16, y + 124, false)?;
    Ok(())
}

fn text_width(text: &str) -> i32 {
    text.chars().map(|ch| if ch.is_ascii() { 8 } else { 16 }).sum()
}

fn blit_text(canvas: &mut Canvas<Window>, font: &[u8], text: &str, mut x: i32, y: i32, selected: bool) -> Result<(), String> {
    canvas.set_draw_color(if selected {
        sdl2::pixels::Color::RGB(220, 255, 230)
    } else {
        sdl2::pixels::Color::RGB(210, 210, 210)
    });
    for ch in text.chars() {
        if ch.is_ascii() {
            blit_glyph(canvas, font, ch as u8, x, y)?;
            x += 8;
        } else if let Some((lead, trail)) = sjis_pair(ch) {
            blit_kanji(canvas, font, lead, trail, x, y)?;
            x += 16;
        }
    }
    Ok(())
}

fn sjis_pair(ch: char) -> Option<(u8, u8)> {
    let mut buf = [0u8; 4];
    let encoded = ch.encode_utf8(&mut buf);
    // The handheld font is the machine CGROM. Convert the UTF-8 label through Shift-JIS.
    let sjis = utf8_to_sjis(encoded)?;
    Some(sjis)
}

fn utf8_to_sjis(text: &str) -> Option<(u8, u8)> {
    // Labels are fixed, so the few characters used by the menu are listed directly.
    let pair = match text {
        "一" => (0x88, 0xea),
        "時" => (0x8e, 0x9e),
        "停" => (0x92, 0xe2),
        "止" => (0x8e, 0x7e),
        "つ" => (0x82, 0xc2),
        "づ" => (0x82, 0xc3),
        "け" => (0x82, 0xaf),
        "る" => (0x82, 0xe9),
        "キ" => (0x83, 0x4c),
        "ー" => (0x81, 0x5b),
        "ボ" => (0x83, 0x7b),
        "ド" => (0x83, 0x68),
        "リ" => (0x83, 0x8a),
        "セ" => (0x83, 0x5a),
        "ッ" => (0x83, 0x62),
        "ト" => (0x83, 0x67),
        "終" => (0x8f, 0x49),
        "了" => (0x97, 0xb9),
        "決" => (0x8c, 0x88),
        "定" => (0x92, 0xe8),
        "閉" => (0x95, 0xc2),
        "じ" => (0x82, 0xb6),
        _ => return None,
    };
    Some(pair)
}

fn blit_glyph(canvas: &mut Canvas<Window>, font: &[u8], code: u8, x: i32, y: i32) -> Result<(), String> {
    if font.len() < 0x3a800 + 256 * 16 {
        return Ok(());
    }
    let glyph = &font[0x3a800 + code as usize * 16..0x3a800 + code as usize * 16 + 16];
    for (row, bits) in glyph.iter().enumerate() {
        for col in 0..8 {
            if bits & (0x80 >> col) != 0 {
                canvas.draw_point((x + col, y + row as i32)).ok();
            }
        }
    }
    Ok(())
}

fn blit_kanji(canvas: &mut Canvas<Window>, font: &[u8], lead: u8, trail: u8, x: i32, y: i32) -> Result<(), String> {
    let Some((jis1, jis2)) = sjis_to_jis(lead, trail) else { return Ok(()) };
    let ku = jis1 as i32 - 0x20;
    let row = if ku <= 8 { ku - 1 } else { ku - 8 };
    let at = ((row * 94 + jis2 as i32 - 0x21) * 32) as usize;
    if font.len() < at + 32 {
        return Ok(());
    }
    for gy in 0..16 {
        let bits = u16::from_be_bytes([font[at + gy * 2], font[at + gy * 2 + 1]]);
        for gx in 0..16 {
            if bits & (0x8000 >> gx) != 0 {
                canvas.draw_point((x + gx, y + gy as i32)).ok();
            }
        }
    }
    Ok(())
}

fn sjis_to_jis(mut c1: u8, mut c2: u8) -> Option<(u8, u8)> {
    if (0x81..=0x9f).contains(&c1) {
        c1 -= 0x71;
    } else if (0xe0..=0xef).contains(&c1) {
        c1 -= 0xb1;
    } else {
        return None;
    }
    c1 = c1.wrapping_mul(2).wrapping_add(1);
    if c2 >= 0x9f {
        c2 -= 0x7e;
        c1 = c1.wrapping_add(1);
    } else {
        if c2 >= 0x80 {
            c2 -= 1;
        }
        c2 -= 0x1f;
    }
    Some((c1, c2))
}

fn draw_keyboard(canvas: &mut Canvas<Window>, machine: &Machine, keys: &Keyboard, cw: u32, ch: u32) -> Result<(), String> {
    let font = &machine.bus.font;
    let top = ch.saturating_sub(96) as i32;
    canvas.set_draw_color(sdl2::pixels::Color::RGBA(0, 0, 0, 200));
    canvas.fill_rect(Rect::new(0, top, cw, 96)).map_err(|e| e.to_string())?;
    for (r, row) in ROWS.iter().enumerate() {
        for (c, ch) in row.chars().enumerate() {
            let selected = r == keys.row && c == keys.col;
            let x = 16 + c as i32 * 18;
            let y = top + 8 + r as i32 * 20;
            if selected {
                canvas.set_draw_color(sdl2::pixels::Color::RGB(40, 90, 70));
                canvas.fill_rect(Rect::new(x - 2, y - 2, 16, 20)).ok();
            }
            blit_char(canvas, font, ch, x, y, selected)?;
        }
    }
    Ok(())
}

fn blit_char(canvas: &mut Canvas<Window>, font: &[u8], ch: char, x: i32, y: i32, selected: bool) -> Result<(), String> {
    let code = ch as usize;
    if font.len() < 0x3a800 + 256 * 16 || code >= 256 {
        return Ok(());
    }
    let glyph = &font[0x3a800 + code * 16..0x3a800 + code * 16 + 16];
    canvas.set_draw_color(if selected {
        sdl2::pixels::Color::RGB(220, 255, 230)
    } else {
        sdl2::pixels::Color::RGB(210, 210, 210)
    });
    for (row, bits) in glyph.iter().enumerate() {
        for col in 0..8 {
            if bits & (0x80 >> col) != 0 {
                canvas.draw_point((x + col, y + row as i32)).ok();
            }
        }
    }
    Ok(())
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

fn desktop_key(k: Keycode) -> Option<u8> {
    Some(match k {
        Keycode::Return => ENTER,
        Keycode::Space => SPACE,
        Keycode::Backspace => BS,
        Keycode::Tab => 0x10,
        Keycode::Up => UP,
        Keycode::Down => DOWN,
        Keycode::Left => LEFT,
        Keycode::Right => RIGHT,
        Keycode::LShift | Keycode::RShift => SHIFT,
        Keycode::Num1 => 0x02,
        Keycode::Num2 => 0x03,
        Keycode::A => 0x1e,
        Keycode::B => 0x2e,
        Keycode::C => 0x2c,
        Keycode::D => 0x20,
        Keycode::E => 0x13,
        Keycode::F => 0x21,
        Keycode::G => 0x22,
        Keycode::H => 0x23,
        Keycode::I => 0x18,
        Keycode::J => 0x24,
        Keycode::K => 0x25,
        Keycode::L => 0x26,
        Keycode::M => 0x30,
        Keycode::N => 0x2f,
        Keycode::O => 0x19,
        Keycode::P => 0x1a,
        Keycode::Q => 0x11,
        Keycode::R => 0x14,
        Keycode::S => 0x1f,
        Keycode::T => 0x15,
        Keycode::U => 0x17,
        Keycode::V => 0x2d,
        Keycode::W => 0x12,
        Keycode::X => 0x2b,
        Keycode::Y => 0x16,
        Keycode::Z => 0x2a,
        _ => return None,
    })
}

#[cfg(target_os = "linux")]
fn char_key(ch: char) -> Option<(u8, bool)> {
    let rows = [
        (0x02, "1234567890-"),
        (0x11, "qwertyuiop"),
        (0x1e, "asdfghjkl"),
        (0x2a, "zxcvbnm,./"),
    ];
    if ch == ' ' {
        return Some((SPACE, false));
    }
    rows.iter().find_map(|&(base, row)| row.find(ch).map(|i| (base + i as u8, false)))
}

#[derive(Default)]
struct Keyboard {
    open: bool,
    row: usize,
    col: usize,
}

#[cfg(target_os = "linux")]
impl Keyboard {
    fn ch(&self) -> char {
        let row = ROWS[self.row];
        row.chars().nth(self.col % row.len()).unwrap_or(' ')
    }
}

#[derive(Default)]
struct Pad {
    #[cfg(target_os = "linux")]
    bits: u8,
}

#[derive(Default)]
struct Menu {
    open: bool,
    index: usize,
}

struct Input {
    #[cfg(target_os = "linux")]
    files: Vec<fs::File>,
    quit: bool,
    #[cfg(target_os = "linux")]
    held: Vec<u16>,
}

impl Input {
    fn open() -> Self {
        #[cfg(target_os = "linux")]
        let mut files = Vec::new();
        #[cfg(target_os = "linux")]
        if let Ok(dir) = fs::read_dir("/dev/input") {
            for e in dir.flatten() {
                let name = e.file_name();
                let name = name.to_string_lossy();
                if name.starts_with("event")
                    && let Ok(file) = open_input(&e.path())
                {
                    files.push(file);
                }
            }
        }
        Self {
            #[cfg(target_os = "linux")]
            files,
            quit: false,
            #[cfg(target_os = "linux")]
            held: Vec::new(),
        }
    }

    fn poll(&mut self, machine: &mut Machine, keys: &mut Keyboard, pad: &mut Pad, paused: &mut bool, menu: &mut Menu, fast: &mut bool) {
        #[cfg(target_os = "linux")]
        {
            use std::io::Read;
            let mut i = 0;
            while i < self.files.len() {
                loop {
                    let mut buf = [0u8; 24];
                    if self.files[i].read(&mut buf).ok() != Some(24) {
                        break;
                    }
                    let kind = u16::from_le_bytes([buf[16], buf[17]]);
                    let code = u16::from_le_bytes([buf[18], buf[19]]);
                    let value = i32::from_le_bytes([buf[20], buf[21], buf[22], buf[23]]);
                    if kind == 1 {
                        self.button(machine, keys, pad, paused, menu, fast, code, value != 0);
                    } else if kind == 3 && (code == 16 || code == 17) {
                        self.hat(machine, keys, pad, paused, menu, code, value);
                    }
                }
                i += 1;
            }
        }
        let _ = (machine, keys, pad, paused, menu, fast);
    }

    #[cfg(target_os = "linux")]
    #[allow(clippy::too_many_arguments)]
    fn button(&mut self, machine: &mut Machine, keys: &mut Keyboard, pad: &mut Pad, paused: &mut bool, menu: &mut Menu, fast: &mut bool, code: u16, down: bool) {
        if down {
            if self.held.contains(&code) {
                return;
            }
            self.held.push(code);
        } else {
            self.held.retain(|&c| c != code);
        }
        if code == EV_MENU && down {
            menu.open = !menu.open;
            if menu.open {
                menu.index = 0;
                keys.open = false;
                hold(machine, pad);
                *paused = true;
            } else {
                *paused = false;
            }
            return;
        }
        if menu.open {
            if !down {
                return;
            }
            match code {
                EV_A | EV_START => self.choose(machine, keys, pad, paused, menu),
                EV_B => {
                    menu.open = false;
                    *paused = false;
                }
                _ => {}
            }
            return;
        }
        if code == EV_SELECT && down {
            if keys.open {
                keys.open = false;
                return;
            }
            *paused = !*paused;
            if *paused {
                hold(machine, pad);
            }
            return;
        }
        if *paused {
            if down && (code == EV_START || code == EV_B) {
                *paused = false;
            }
            return;
        }
        if code == EV_R2 {
            *fast = down;
            return;
        }
        if keys.open {
            if !down {
                return;
            }
            match code {
                EV_A => {
                    if let Some((scan, _)) = char_key(keys.ch()) {
                        machine.key(scan, true);
                        machine.key(scan, false);
                    }
                }
                EV_B => tap(machine, BS),
                EV_X => tap(machine, SPACE),
                EV_Y => tap(machine, ESC),
                EV_START => tap(machine, ENTER),
                EV_L => tap(machine, 0x63),
                EV_R => tap(machine, 0x64),
                _ => {}
            }
            return;
        }
        // Face buttons act as a joystick. START is Enter. L and R are F1 and F2.
        let bit = match code {
            EV_A => 0x20,
            EV_B => 0x40,
            EV_X => 0x20,
            EV_Y => 0x40,
            _ => 0,
        };
        if bit != 0 {
            if down {
                pad.bits |= bit;
            } else {
                pad.bits &= !bit;
            }
            machine.joystick(0, pad.bits);
        }
        if code == EV_START {
            machine.key(ENTER, down);
        }
        if code == EV_L || code == EV_R {
            machine.key(if code == EV_L { 0x63 } else { 0x64 }, down);
        }
    }

    #[cfg(target_os = "linux")]
    fn choose(&mut self, machine: &mut Machine, keys: &mut Keyboard, pad: &mut Pad, paused: &mut bool, menu: &mut Menu) {
        match menu.index {
            0 => {}
            1 => keys.open = true,
            2 => machine.reset(),
            _ => self.quit = true,
        }
        menu.open = false;
        *paused = false;
        let _ = pad;
    }

    #[cfg(target_os = "linux")]
    #[allow(clippy::too_many_arguments)]
    fn hat(&mut self, machine: &mut Machine, keys: &mut Keyboard, pad: &mut Pad, paused: &mut bool, menu: &mut Menu, axis: u16, value: i32) {
        if menu.open {
            if value == 0 || axis != 17 {
                return;
            }
            let n = MENU_ITEMS.len();
            menu.index = (menu.index + n + if value > 0 { 1 } else { n - 1 }) % n;
            return;
        }
        if *paused {
            return;
        }
        if keys.open {
            if value == 0 {
                return;
            }
            if axis == 16 {
                let row = ROWS[keys.row];
                let n = row.len();
                keys.col = (keys.col + n + if value > 0 { 1 } else { n - 1 }) % n;
            } else {
                keys.row = (keys.row + ROWS.len() + if value > 0 { 1 } else { ROWS.len() - 1 }) % ROWS.len();
                keys.col %= ROWS[keys.row].len();
            }
            return;
        }
        let (neg, pos) = if axis == 16 { (4, 8) } else { (1, 2) };
        pad.bits &= !(neg | pos);
        if value < 0 {
            pad.bits |= neg;
        } else if value > 0 {
            pad.bits |= pos;
        }
        machine.joystick(0, pad.bits);
    }
}

#[cfg(target_os = "linux")]
fn hold(machine: &mut Machine, pad: &mut Pad) {
    pad.bits = 0;
    machine.joystick(0, 0);
    machine.key(ENTER, false);
    machine.key(0x63, false);
    machine.key(0x64, false);
}

#[cfg(target_os = "linux")]
fn tap(machine: &mut Machine, code: u8) {
    machine.key(code, true);
    machine.key(code, false);
}

#[cfg(target_os = "linux")]
fn open_input(path: &Path) -> std::io::Result<fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    // O_NONBLOCK. OpenOptions already opens the device read-only.
    fs::OpenOptions::new().read(true).custom_flags(0o4000).open(path)
}
