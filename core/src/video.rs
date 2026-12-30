//! CRTC, video controller, palette and VRAM (crtc.c, palette.c, tvram.c, gvram.c, bg.c).

#[path = "render.rs"]
mod render;

/// Frame length in 10 MHz clocks.
pub const VSYNC_HIGH: i32 = 180310;
pub const VSYNC_NORM: i32 = 162707;

pub const MAX_DIM: usize = 1024;

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Video {
    #[serde(with = "crate::state::array")]
    pub regs: [u8; 48],
    pub mode: u8,
    pub width: usize,
    pub height: usize,
    pub vstart: i32,
    pub vend: i32,
    pub hstart: i32,
    pub hend: i32,
    pub vtotal: i32,
    pub hsync_clk: i32,
    pub vstep: i32,
    pub int_line: i32,
    pub vline: i32,
    scroll_x: usize,
    scroll_y: usize,
    gscroll: [[usize; 2]; 4],
    fast_clr: u8,
    fast_clr_mask: u16,
    rc_dst_set: bool,
    pub vc: [[u8; 2]; 3],
    pal: Vec<u8>,
    #[serde(with = "crate::state::array")]
    gpal: [u16; 256],
    #[serde(with = "crate::state::array")]
    tpal: [u16; 256],
    /// Per-channel output level for the current contrast.
    #[serde(with = "crate::state::array")]
    level: [u8; 64],
    #[serde(skip)]
    line: Box<render::Line>,
    bg_adjust: (i32, i32),
    contrast: u32,
    pub tvram: Vec<u8>,
    /// Stored as 256K native 16-bit words.
    pub gvram: Vec<u16>,
    sprite: Vec<u8>,
    bg_regs: [u8; 0x12],
    bg: Vec<u8>,
    /// RGBA output, tightly packed at `fb_width` pixels per row.
    #[serde(skip)]
    pub fb: Vec<u8>,
    pub fb_width: usize,
    pub fb_height: usize,
}

/// GRB555I to RGBA, scaled by the contrast setting (0-15).
pub fn rgba(c: u16, contrast: u32) -> [u8; 4] {
    let i = (c & 1) as u32;
    let ch = |shift: u32| {
        let v = ((((c >> shift) & 31) as u32) << 1) | i;
        ((v * 255 / 63) * contrast / 15) as u8
    };
    [ch(6), ch(11), ch(1), 255]
}

fn levels(contrast: u32) -> [u8; 64] {
    std::array::from_fn(|v| ((v as u32 * 255 / 63) * contrast / 15) as u8)
}

impl Default for Video {
    fn default() -> Self {
        Self {
            regs: [0; 48],
            mode: 0,
            width: 768,
            height: 512,
            vstart: 40,
            vend: 552,
            hstart: 28,
            hend: 124,
            vtotal: 567,
            hsync_clk: 324,
            vstep: 2,
            int_line: 0,
            vline: 0,
            scroll_x: 0,
            scroll_y: 0,
            gscroll: [[0; 2]; 4],
            fast_clr: 0,
            fast_clr_mask: 0,
            rc_dst_set: false,
            vc: [[0; 2]; 3],
            pal: vec![0; 0x400],
            gpal: [0; 256],
            tpal: [0; 256],
            level: levels(15),
            line: Box::default(),
            bg_adjust: (0, 0),
            contrast: 15,
            tvram: vec![0; 0x80000],
            gvram: vec![0; 0x40000],
            sprite: vec![0; 0x400],
            bg_regs: [0; 0x12],
            bg: vec![0; 0x8000],
            fb: vec![0; 768 * 512 * 4],
            fb_width: 768,
            fb_height: 512,
        }
    }
}

impl Video {
    /// Checks a restored state and rebuilds the parts left out of it.
    pub(crate) fn restore(&mut self) -> bool {
        let ok = self.width <= MAX_DIM
            && self.height <= MAX_DIM
            && (1..=MAX_DIM).contains(&self.fb_width)
            && (1..=MAX_DIM).contains(&self.fb_height)
            && (1..1024).contains(&self.vtotal)
            && self.hsync_clk > 0
            && matches!(self.vstep, 1 | 2 | 4)
            && [
                self.vstart,
                self.vend,
                self.hstart,
                self.hend,
                self.int_line,
            ]
            .iter()
            .all(|v| (0..1024).contains(v))
            && [self.scroll_x, self.scroll_y]
                .iter()
                .chain(self.gscroll.iter().flatten())
                .all(|&v| v < 1024)
            && self.bg_adjust.0.abs_diff(0) < 1 << 16
            && self.bg_adjust.1.abs_diff(0) < 1 << 16
            && self.contrast <= 15
            && self.pal.len() == 0x400
            && self.tvram.len() == 0x80000
            && self.gvram.len() == 0x40000
            && self.sprite.len() == 0x400
            && self.bg.len() == 0x8000;
        if ok {
            self.fb = vec![0; self.fb_width * self.fb_height * 4];
            self.begin_frame();
            let vline = self.vline;
            for line in 0..self.vtotal {
                self.vline = line;
                self.draw_scanline();
            }
            self.vline = vline;
        }
        ok
    }

    pub fn reset(&mut self) {
        self.regs = [0; 48];
        self.gscroll = [[0; 2]; 4];
        self.hstart = 28;
        self.hend = 124;
        self.vstart = 40;
        self.vend = 552;
        self.scroll_x = 0;
        self.scroll_y = 0;
        self.tvram.fill(0);
        self.gvram.fill(0);
        self.sprite.fill(0);
        self.bg.fill(0);
        self.bg_regs = [0; 0x12];
        self.update_bg_adjust();
        self.pal.fill(0);
        self.gpal = [0; 256];
        self.tpal = [0; 256];
        self.set_contrast(15);
    }

    pub fn frame_clocks(&self) -> i32 {
        if self.regs[0x29] & 0x10 != 0 {
            VSYNC_HIGH
        } else {
            VSYNC_NORM
        }
    }

    fn reg16(&self, i: usize) -> i32 {
        ((self.regs[i] as i32) << 8) | self.regs[i + 1] as i32
    }

    /// GPIP bits that depend on the beam position.
    pub fn gpip(&self, icount: i32) -> u8 {
        let mut r = 0x23;
        if self.vline >= self.vstart && self.vline < self.vend {
            r |= 0x10;
        }
        let htotal = self.regs[1] as i32;
        let hpos = icount % self.hsync_clk;
        let inside = htotal != 0
            && hpos >= self.regs[5] as i32 * self.hsync_clk / htotal
            && hpos < self.regs[7] as i32 * self.hsync_clk / htotal;
        if !inside {
            r |= 0x80;
        }
        if self.vline != self.int_line {
            r |= 0x40;
        }
        r
    }

    pub fn crtc_read(&self, adr: u32) -> u8 {
        if adr < 0xe803ff {
            let reg = (adr & 0x3f) as usize;
            if (0x28..=0x2b).contains(&reg) {
                return self.regs[reg];
            }
        } else if adr == 0xe80481 {
            return if self.fast_clr != 0 {
                self.mode | 2
            } else {
                self.mode & 0xfd
            };
        }
        0
    }

    fn screen_changed(&mut self) {
        let mut h = (self.vend - self.vstart).max(0) as usize;
        match self.regs[0x29] & 0x14 {
            0x10 => {
                h /= 2;
                self.vstep = 1;
            }
            0x04 => {
                h *= 2;
                self.vstep = 4;
            }
            _ => self.vstep = 2,
        }
        self.height = h.min(MAX_DIM);
    }

    fn update_hsync(&mut self) {
        self.hsync_clk = (self.frame_clocks() / self.vtotal).max(1);
    }

    pub fn crtc_write(&mut self, adr: u32, data: u8) {
        if adr == 0xe80481 {
            self.mode = data | (self.mode & 2);
            if self.mode & 8 != 0 {
                self.raster_copy();
                self.rc_dst_set = false;
            }
            if self.mode & 2 != 0 {
                self.fast_clr_mask = 0xffff;
                for p in 0..4 {
                    if self.regs[0x2b] & (1 << p) != 0 {
                        self.fast_clr_mask &= !(0xf << (p * 4));
                    }
                }
            }
            return;
        }
        let reg = (adr & 0x3f) as usize;
        if adr >= 0xe80400 || reg >= 0x30 || self.regs[reg] == data {
            return;
        }
        self.regs[reg] = data;
        let base = reg & !1;
        let v = self.reg16(base) & 1023;
        match base {
            0x04 | 0x06 => {
                if base == 4 {
                    self.hstart = v;
                    self.bg_adjust.0 = (self.bg_regs[0x0d] as i32 - (v + 4)) * 8;
                } else {
                    self.hend = v;
                }
                if self.hend > self.hstart {
                    self.width = (((self.hend - self.hstart) * 8) as usize).min(MAX_DIM);
                }
            }
            0x08 => {
                if v > 0 {
                    self.vtotal = v;
                    self.update_hsync();
                }
            }
            0x0c => {
                self.vstart = v;
                self.update_bg_vadjust();
                self.screen_changed();
            }
            0x0e => {
                self.vend = v;
                self.screen_changed();
            }
            0x12 => self.int_line = v,
            0x14 => self.scroll_x = v as usize,
            0x16 => self.scroll_y = v as usize,
            0x18..=0x26 => {
                let page = (base - 0x18) / 4;
                let axis = (base - 0x18) / 2 % 2;
                self.gscroll[page][axis] = if page == 0 { v } else { v & 511 } as usize;
            }
            0x28 if reg == 0x29 => {
                self.update_hsync();
                self.screen_changed();
            }
            0x2c => {
                if reg == 0x2d {
                    self.rc_dst_set = true;
                }
                if self.mode & 8 != 0 && self.rc_dst_set {
                    self.raster_copy();
                    self.rc_dst_set = false;
                }
            }
            _ => {}
        }
    }

    fn raster_copy(&mut self) {
        let src = (self.regs[0x2c] as usize) << 9;
        let dst = (self.regs[0x2d] as usize) << 9;
        for p in 0..4 {
            if self.regs[0x2b] & (1 << p) != 0 {
                let off = p * 0x20000;
                self.tvram
                    .copy_within(off + src..off + src + 512, off + dst);
            }
        }
    }

    pub fn end_frame(&mut self) {
        if self.mode & 2 == 0 {
            return;
        }
        if self.fast_clr != 0 {
            self.fast_clr -= 1;
            if self.fast_clr == 0 {
                self.mode &= 0xfd;
            }
            return;
        }
        self.fast_clr = if self.regs[0x29] & 0x10 != 0 { 1 } else { 2 };
        let v = if self.regs[0x29] & 4 != 0 { 512 } else { 256 };
        let h = if self.regs[0x29] & 3 != 0 { 512 } else { 256 };
        let [sx, sy] = self.gscroll[0];
        for y in 0..v {
            let row = ((y + sy) & 511) << 9;
            for x in 0..h {
                self.gvram[row + ((x + sx) & 511)] &= self.fast_clr_mask;
            }
        }
    }

    pub fn set_contrast(&mut self, c: u8) {
        self.contrast = c as u32;
        self.level = levels(self.contrast);
    }

    pub fn vctrl_read(&self, adr: u32) -> u8 {
        let off = (adr - 0xe82000) as usize;
        match off {
            0..0x400 => self.pal[off],
            0x400..0x700 => self.vc[(off >> 8) - 4][off & 1],
            _ => 0xff,
        }
    }

    pub fn vctrl_write(&mut self, adr: u32, data: u8) {
        let off = (adr - 0xe82000) as usize;
        match off {
            0..0x400 => {
                self.pal[off] = data;
                let c = u16::from_be_bytes([self.pal[off & !1], self.pal[off | 1]]);
                if off < 0x200 {
                    self.gpal[off >> 1] = c;
                } else {
                    self.tpal[(off - 0x200) >> 1] = c;
                }
            }
            0x400..0x700 => self.vc[(off >> 8) - 4][off & 1] = data,
            _ => {}
        }
    }

    pub fn tvram_read(&self, adr: u32) -> u8 {
        self.tvram[(adr & 0x7ffff) as usize]
    }

    pub fn tvram_write(&mut self, adr: u32, data: u8) {
        let a = (adr & 0x7ffff) as usize;
        let ctl = self.regs[0x2a];
        let mask = if ctl & 2 != 0 {
            self.regs[0x2e + (a & 1)]
        } else {
            0
        };
        if ctl & 1 != 0 {
            let a = a & 0x1ffff;
            for p in 0..4 {
                if self.regs[0x2b] & (0x10 << p) != 0 {
                    let b = &mut self.tvram[a + p * 0x20000];
                    *b = (*b & mask) | (data & !mask);
                }
            }
        } else {
            let b = &mut self.tvram[a];
            *b = (*b & mask) | (data & !mask);
        }
    }

    /// Maps a CPU address to (word index, shift, bit width).
    fn gvram_map(&self, adr: u32) -> Option<(usize, u32, u32)> {
        let a = (adr & 0x1fffff) as usize;
        let mode = self.regs[0x28];
        if mode & 8 != 0 || mode & 7 == 3 {
            return (a < 0x80000).then_some((a >> 1, if a & 1 != 0 { 0 } else { 8 }, 8));
        }
        if a & 1 == 0 {
            return None;
        }
        if mode & 4 != 0 {
            let idx = ((a >> 11) & 0x1ff) * 512 + ((a >> 1) & 0x1ff);
            let page = ((a >> 10) & 1) | ((a >> 19) & 2);
            return Some((idx, page as u32 * 4, 4));
        }
        let idx = (a & 0x7ffff) >> 1;
        if mode & 3 == 0 {
            Some((idx, (a >> 19) as u32 * 4, 4))
        } else if a < 0x100000 {
            Some((idx, (a >> 19) as u32 * 8, 8))
        } else {
            None
        }
    }

    pub fn gvram_read(&self, adr: u32) -> u8 {
        match self.gvram_map(adr) {
            Some((i, s, w)) => ((self.gvram[i] >> s) & ((1 << w) - 1)) as u8,
            None => 0,
        }
    }

    pub fn gvram_write(&mut self, adr: u32, data: u8) {
        if let Some((i, s, w)) = self.gvram_map(adr) {
            let m = ((1u16 << w) - 1) << s;
            self.gvram[i] = (self.gvram[i] & !m) | (((data as u16) << s) & m);
        }
    }

    pub fn bg_read(&self, adr: u32) -> u8 {
        match adr {
            0xeb0000..0xeb0400 => self.sprite[(adr & 0x3ff) as usize],
            0xeb0800..0xeb0812 => self.bg_regs[(adr - 0xeb0800) as usize],
            0xeb8000..0xec0000 => self.bg[(adr & 0x7fff) as usize],
            _ => 0xff,
        }
    }

    pub fn bg_write(&mut self, adr: u32, data: u8) {
        match adr {
            0xeb0000..0xeb0400 => self.sprite[(adr & 0x3ff) as usize] = data,
            0xeb0800..0xeb0812 => {
                let r = (adr - 0xeb0800) as usize;
                if self.bg_regs[r] == data {
                    return;
                }
                self.bg_regs[r] = data;
                match r {
                    0x0d => self.bg_adjust.0 = (data as i32 - (self.hstart + 4)) * 8,
                    0x0f => self.update_bg_vadjust(),
                    0x11 => self.update_bg_adjust(),
                    _ => {}
                }
            }
            0xeb8000..0xec0000 => self.bg[(adr & 0x7fff) as usize] = data,
            _ => {}
        }
    }

    /// Latch the output size for the coming frame.
    pub fn begin_frame(&mut self) {
        if self.width == 0 || self.height == 0 {
            return;
        }
        if (self.width, self.height) != (self.fb_width, self.fb_height) {
            self.fb_width = self.width;
            self.fb_height = self.height;
            self.fb.clear();
            self.fb.resize(self.width * self.height * 4, 0);
        }
    }

    /// Render the scanline that just finished.
    pub fn draw_scanline(&mut self) {
        if self.vline < self.vstart || self.vline >= self.vend {
            return;
        }
        let y = ((self.vline - self.vstart) * self.vstep / 2) as usize;
        match self.vstep {
            1 => {
                if self.vline & 1 != 0 {
                    self.draw_line(y);
                }
            }
            4 => {
                self.draw_line(y);
                self.draw_line(y + 1);
            }
            _ => self.draw_line(y),
        }
    }

    fn update_bg_adjust(&mut self) {
        self.bg_adjust.0 = (self.bg_regs[0x0d] as i32 - (self.hstart + 4)) * 8;
        self.update_bg_vadjust();
    }

    fn update_bg_vadjust(&mut self) {
        let div = if self.bg_regs[0x11] & 4 != 0 { 1 } else { 2 };
        self.bg_adjust.1 = (self.bg_regs[0x0f] as i32 - self.vstart) / div;
    }
}
