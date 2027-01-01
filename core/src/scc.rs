//! Z8530 SCC, mouse channel only (scc.c, mouse.c).

use crate::irq::{AUTOVECTOR, Irq};
use std::collections::VecDeque;

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub struct Scc {
    num_a: u8,
    set_a: bool,
    regs_b: [u8; 16],
    num_b: u8,
    set_b: bool,
    vector: u8,
    dat: [u8; 3],
    dat_num: usize,
    /// Legacy field kept so that older save states still load.
    _mouse: (i8, i8, u8),
    /// Host input not yet delivered. It is not part of a save state.
    #[serde(skip)]
    mouse: Mouse,
}

/// Movement kept waiting for the next packets.
const MAX_PENDING: i32 = 2048;
/// Button changes kept waiting, so that quick clicks are not lost.
const MAX_CLICKS: usize = 8;

#[derive(Default)]
struct Mouse {
    dx: i32,
    dy: i32,
    buttons: u8,
    changes: VecDeque<u8>,
}

/// Takes one packet's worth of movement.
fn take(v: &mut i32) -> u8 {
    let d = (*v).clamp(-127, 127);
    *v -= d;
    d as i8 as u8
}

impl Mouse {
    fn latest(&self) -> u8 {
        self.changes.back().copied().unwrap_or(self.buttons)
    }
}

impl Scc {
    pub(crate) fn valid(&self) -> bool {
        self.num_a < 16 && self.num_b < 16 && self.dat_num <= 3
    }

    pub fn reset(&mut self) {
        *self = Self {
            regs_b: self.regs_b,
            dat: self.dat,
            mouse: Mouse {
                buttons: self.mouse.latest(),
                ..Mouse::default()
            },
            ..Self::default()
        };
    }

    pub fn mouse_move(&mut self, dx: i32, dy: i32) {
        let m = &mut self.mouse;
        m.dx = m.dx.saturating_add(dx).clamp(-MAX_PENDING, MAX_PENDING);
        m.dy = m.dy.saturating_add(dy).clamp(-MAX_PENDING, MAX_PENDING);
    }

    pub fn mouse_buttons(&mut self, buttons: u8) {
        let (m, b) = (&mut self.mouse, buttons & 3);
        if b == m.latest() {
            return;
        }
        if m.changes.len() == MAX_CLICKS {
            m.buttons = m.changes.pop_front().unwrap_or(b);
        }
        m.changes.push_back(b);
    }

    pub(crate) fn take_mouse(&mut self, from: &mut Scc) {
        self.mouse = std::mem::take(&mut from.mouse);
    }

    pub fn ack(&self) -> u32 {
        let wr9 = self.regs_b[9];
        if wr9 & 2 != 0 {
            AUTOVECTOR
        } else if wr9 & 1 == 0 {
            self.vector as u32
        } else if wr9 & 0x10 != 0 {
            (self.vector & 0x8f) as u32 + 0x20
        } else {
            (self.vector & 0xf1) as u32 + 4
        }
    }

    pub fn int_check(&self, irq: &mut Irq) {
        if self.regs_b[9] & 8 == 0 {
            return;
        }
        match self.regs_b[1] & 0x18 {
            0x10 | 0x18 if self.dat_num != 0 => irq.raise(5),
            0x08 if self.dat_num == 3 => irq.raise(5),
            _ => {}
        }
    }

    pub fn write(&mut self, adr: u32, data: u8) {
        if adr >= 0xe98008 {
            return;
        }
        match adr & 7 {
            1 if self.set_b => {
                match self.num_b {
                    5 if self.regs_b[5] & 2 == 0
                        && data & 2 != 0
                        && self.regs_b[3] & 1 != 0
                        && self.dat_num == 0 =>
                    {
                        let m = &mut self.mouse;
                        if let Some(b) = m.changes.pop_front() {
                            m.buttons = b;
                        }
                        self.dat = [take(&mut m.dy), take(&mut m.dx), m.buttons];
                        self.dat_num = 3;
                    }
                    2 => self.vector = data,
                    _ => {}
                }
                self.regs_b[self.num_b as usize] = data;
                self.set_b = false;
                self.num_b = 0;
            }
            1 => {
                self.set_b = data & 0xf0 == 0;
                self.num_b = if self.set_b { data & 15 } else { 0 };
            }
            5 if self.set_a => {
                self.set_a = false;
                match self.num_a {
                    2 => {
                        self.regs_b[2] = data;
                        self.vector = data;
                    }
                    9 => self.regs_b[9] = data,
                    _ => {}
                }
            }
            5 => {
                self.set_a = data & 0xf0 == 0 && (data & 15) != 0;
                self.num_a = if self.set_a { data & 15 } else { 0 };
            }
            _ => {}
        }
    }

    pub fn read(&mut self, adr: u32) -> u8 {
        if adr >= 0xe98008 {
            return 0;
        }
        match adr & 7 {
            1 => {
                let r = (self.num_b == 0 && self.dat_num != 0) as u8;
                self.num_b = 0;
                self.set_b = false;
                r
            }
            3 if self.dat_num != 0 => {
                self.dat_num -= 1;
                self.dat[self.dat_num]
            }
            5 => {
                let r = match self.num_a {
                    0 => 4,
                    3 if self.dat_num != 0 => 4,
                    _ => 0,
                };
                self.num_a = 0;
                self.set_a = false;
                r
            }
            _ => 0,
        }
    }
}
