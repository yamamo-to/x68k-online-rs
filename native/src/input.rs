//! Desktop (SDL2 keyboard/mouse) and handheld (Linux evdev) input handling.

use sdl2::keyboard::Keycode;
use x68k_core::Machine;

pub const ROWS: [&str; 4] = ["abcdefghijklm", "nopqrstuvwxyz", "0123456789", " -.,/"];
pub const MENU_ITEMS: [&str; 4] = ["つづける", "キーボード", "リセット", "終了"];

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

#[derive(Default)]
pub struct DesktopMouse {
    captured: bool,
    buttons: u8,
}

impl DesktopMouse {
    pub fn set_captured(&mut self, on: bool, machine: &mut Machine) {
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

pub fn poll_desktop(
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
pub struct Keyboard {
    pub open: bool,
    pub row: usize,
    pub col: usize,
}

#[cfg(target_os = "linux")]
impl Keyboard {
    fn ch(&self) -> char {
        let row = ROWS[self.row];
        row.chars().nth(self.col % row.len()).unwrap_or(' ')
    }
}

#[derive(Default)]
pub struct Pad {
    #[cfg(target_os = "linux")]
    bits: u8,
}

#[derive(Default)]
pub struct Menu {
    pub open: bool,
    pub index: usize,
}

pub struct Input {
    #[cfg(target_os = "linux")]
    files: Vec<std::fs::File>,
    pub quit: bool,
    #[cfg(target_os = "linux")]
    held: Vec<u16>,
}

impl Input {
    pub fn open() -> Self {
        #[cfg(target_os = "linux")]
        let mut files = Vec::new();
        #[cfg(target_os = "linux")]
        if let Ok(dir) = std::fs::read_dir("/dev/input") {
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

    pub fn poll(
        &mut self,
        machine: &mut Machine,
        keys: &mut Keyboard,
        pad: &mut Pad,
        paused: &mut bool,
        menu: &mut Menu,
        fast: &mut bool,
    ) {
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
    fn button(
        &mut self,
        machine: &mut Machine,
        keys: &mut Keyboard,
        pad: &mut Pad,
        paused: &mut bool,
        menu: &mut Menu,
        fast: &mut bool,
        code: u16,
        down: bool,
    ) {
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
    fn choose(
        &mut self,
        machine: &mut Machine,
        keys: &mut Keyboard,
        pad: &mut Pad,
        paused: &mut bool,
        menu: &mut Menu,
    ) {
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
    fn hat(
        &mut self,
        machine: &mut Machine,
        keys: &mut Keyboard,
        pad: &mut Pad,
        paused: &mut bool,
        menu: &mut Menu,
        axis: u16,
        value: i32,
    ) {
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
                keys.row = (keys.row + ROWS.len() + if value > 0 { 1 } else { ROWS.len() - 1 })
                    % ROWS.len();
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
fn open_input(path: &std::path::Path) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    // O_NONBLOCK. OpenOptions already opens the device read-only.
    std::fs::OpenOptions::new().read(true).custom_flags(0o4000).open(path)
}
