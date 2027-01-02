//! Scanline renderer for graphics, text, sprites and BG
//! (gvram.c, tvram.c, bg.c, windraw.c). Colors stay in GRB555I until output.

use super::{MAX_DIM, Video};

const PAD: usize = 16;
const WIDE: usize = MAX_DIM + 64;

pub struct Line {
    grp: [u16; MAX_DIM],
    /// Pixels of the base page marked for special priority or blending.
    sp: [u16; MAX_DIM],
    /// The remaining pixels of the base page.
    sp2: [u16; MAX_DIM],
    sp_black: [bool; MAX_DIM],
    /// Shared text/sprite buffer with 16 pixels of padding on the left.
    bg: [u16; WIDE],
    /// Bit 0: text pixel present. Bit 1: sprite/BG pixel present.
    flag: [u8; WIDE],
    pri: [u8; WIDE],
    out: [u16; MAX_DIM],
    opaque: bool,
}

impl Default for Line {
    fn default() -> Self {
        Self {
            grp: [0; MAX_DIM],
            sp: [0; MAX_DIM],
            sp2: [0; MAX_DIM],
            sp_black: [false; MAX_DIM],
            bg: [0; WIDE],
            flag: [0; WIDE],
            pri: [0xff; WIDE],
            out: [0; MAX_DIM],
            opaque: true,
        }
    }
}

/// Average two colors, keeping the intensity bit of `under`.
pub fn blend(over: u16, under: u16) -> u16 {
    let ch = |s: u16| ((((over >> s) & 31) + ((under >> s) & 31)) >> 1) << s;
    ch(11) | ch(6) | ch(1) | (under & 1)
}

impl Line {
    fn put(&mut self, w: usize, f: impl Fn(&Line, usize) -> Option<u16>) {
        for i in 0..w {
            match f(self, i) {
                Some(c) if self.opaque || c != 0 => self.out[i] = c,
                _ if self.opaque => self.out[i] = 0,
                _ => {}
            }
        }
        self.opaque = false;
    }

    fn put_grp(&mut self, w: usize) {
        self.put(w, |l, i| Some(l.grp[i]));
    }

    fn put_non_sp(&mut self, w: usize) {
        self.put(w, |l, i| Some(l.sp2[i]));
    }

    fn put_layer(&mut self, w: usize, mask: u8) {
        let masked = !self.opaque && mask != 0;
        self.put(w, |l, i| {
            (!masked || l.flag[i + PAD] & mask != 0).then(|| l.bg[i + PAD])
        });
    }

    fn put_layer_tr(&mut self, w: usize, mask: u8) {
        let opaque = self.opaque;
        for i in 0..w {
            let (s, v, set) = (self.sp[i], self.bg[i + PAD], self.flag[i + PAD] & mask != 0);
            if opaque {
                self.out[i] = if s != 0 {
                    blend(s, v)
                } else if set || mask == 2 {
                    v
                } else {
                    0
                };
            } else if set && v != 0 {
                self.out[i] = if s != 0 { blend(s, v) } else { v };
            }
        }
        self.opaque = false;
    }
}

fn shift_of(r: u8) -> u32 {
    (if r & 4 != 0 { 2 } else { 1 }) - (if r & 16 != 0 { 1 } else { 0 })
}

fn nibble(b: u8, x: usize) -> u8 {
    if x & 1 == 0 { b >> 4 } else { b & 15 }
}

impl Video {
    fn src_y(&self, scroll: usize, y: usize) -> usize {
        scroll
            + if self.regs[0x29] & 0x1c == 0x1c {
                y * 2
            } else {
                y
            }
    }

    fn row(&self, page: usize, y: usize) -> (&[u16], usize) {
        let [sx, sy] = self.gscroll[page];
        let r = (self.src_y(sy, y) & 511) << 9;
        (&self.gvram[r..r + 512], sx & 511)
    }

    fn px4(&self, page: usize, y: usize) -> impl Fn(usize) -> usize + '_ {
        let (row, sx) = self.row(page, y);
        move |i| ((row[(sx + i) & 511] >> (page * 4)) & 15) as usize
    }

    fn px8(&self, page: usize, y: usize) -> impl Fn(usize) -> usize + '_ {
        let (lo, lx) = self.row(page * 2, y);
        let (hi, hx) = self.row(page * 2 + 1, y);
        let s = page * 8;
        move |i| (((lo[(lx + i) & 511] >> s) & 15) | ((hi[(hx + i) & 511] >> s) & 0xf0)) as usize
    }

    fn px4h(&self, y: usize) -> impl Fn(usize) -> usize + '_ {
        let [sx, sy] = self.gscroll[0];
        let ty = self.src_y(sy, y) & 1023;
        let r = (ty & 511) << 9;
        let row = &self.gvram[r..r + 512];
        let base = (ty >> 9) * 8;
        move |i| {
            let x = (sx + i) & 1023;
            ((row[x & 511] >> (base + (x >> 9) * 4)) & 15) as usize
        }
    }

    fn draw_grp(&self, l: &mut Line, w: usize, opaque: bool, px: impl Fn(usize) -> usize) {
        for i in 0..w {
            let v = px(i);
            if opaque || v != 0 {
                l.grp[i] = self.gpal[v];
            }
        }
    }

    fn draw_grp_sp4(&self, l: &mut Line, w: usize, px: impl Fn(usize) -> usize) {
        for i in 0..w {
            let v = px(i);
            let c = self.gpal[v & !1];
            (l.sp[i], l.sp2[i]) = if v & 1 != 0 { (c, 0) } else { (0, c) };
        }
    }

    fn draw_grp_sp8(&self, l: &mut Line, w: usize, px: impl Fn(usize) -> usize) {
        for i in 0..w {
            let v = px(i);
            let c = if v & !1 != 0 { self.gpal[v & !1] } else { 0 };
            l.sp_black[i] = v & 1 == 0 && v != 0 && c == 0;
            (l.sp[i], l.sp2[i]) = match v & 1 {
                0 => (0, c),
                _ if v > 1 => (c | 1, 0),
                _ => (0, 0),
            };
        }
    }

    fn draw_grp_tr(&self, l: &mut Line, w: usize, opaque: bool, px: impl Fn(usize) -> usize) {
        for i in 0..w {
            let (s, v) = (l.sp[i], px(i));
            if s != 0 {
                if v != 0 {
                    let c = self.gpal[v];
                    if c != 0 {
                        l.grp[i] = blend(s, c);
                        continue;
                    }
                }
                l.grp[i] = 0;
            } else if opaque || v != 0 {
                l.grp[i] = self.gpal[v];
            }
        }
    }

    fn draw_grp16(&self, l: &mut Line, w: usize, y: usize, special: bool) {
        let (row, sx) = self.row(0, y);
        let adr = |b: usize| (b >> 1) * 4 + (b & 1);
        for i in 0..w {
            let v = row[(sx + i) & 511] as usize;
            let (lo, hi) = (v & 0xff, v >> 8);
            if special {
                let c = u16::from_be_bytes([self.pal[hi * 2], self.pal[lo * 2 + 1]]) & !1;
                (l.sp[i], l.sp2[i]) = if v & 1 != 0 { (c, 0) } else { (0, c) };
            } else if v == 0 {
                l.grp[i] = 0;
            } else {
                l.grp[i] = u16::from_be_bytes([self.pal[adr(hi) + 2], self.pal[adr(lo)]]);
            }
        }
    }

    /// Returns (graphics drawn, special mode active).
    fn draw_graphics(&self, l: &mut Line, w: usize, y: usize) -> (bool, bool) {
        let [fx, on] = self.vc[2];
        let order = self.vc[1][1];
        let mode = self.vc[0][1];
        let special = fx & 0x10 != 0;
        let hide_base = fx & 0x14 == 0x14;
        let mix = fx & 0x1e == 0x1e;
        let mut gon = false;
        match mode & 3 {
            0 if mode & 4 != 0 => {
                if on & 0x10 != 0 {
                    if hide_base {
                        self.draw_grp_sp4(l, w, self.px4h(y));
                        return (false, true);
                    }
                    self.draw_grp(l, w, true, self.px4h(y));
                    gon = true;
                }
            }
            0 => {
                let page = |n: u8| ((order >> (n * 2)) & 3) as usize;
                let tron = special && on & 1 != 0;
                if tron {
                    self.draw_grp_sp4(l, w, self.px4(page(0), y));
                }
                for n in (1..4).rev() {
                    if on & (1 << n) == 0 {
                        continue;
                    }
                    if n == 1 && mix && tron {
                        self.draw_grp_tr(l, w, !gon, self.px4(page(n), y));
                    } else {
                        self.draw_grp(l, w, !gon, self.px4(page(n), y));
                    }
                    gon = true;
                }
                if on & 1 != 0 && !hide_base {
                    self.draw_grp(l, w, !gon, self.px4(page(0), y));
                    gon = true;
                }
                return (gon, tron);
            }
            1 | 2 => {
                let front = ((order & 3) > ((order >> 4) & 3)) as usize;
                let back = front ^ 1;
                let tron = special && on & 1 != 0;
                if tron {
                    self.draw_grp_sp8(l, w, self.px8(front, y));
                }
                if on & 4 != 0 {
                    let px = self.px8(back, y);
                    if mix && tron {
                        self.draw_grp_tr(l, w, true, px);
                    } else if fx & 0x1d == 0x1d && tron {
                        for i in 0..w {
                            let hidden = l.sp[i] != 0 || l.sp_black[i];
                            l.grp[i] = if hidden { 0 } else { self.gpal[px(i)] };
                        }
                    } else {
                        self.draw_grp(l, w, true, px);
                    }
                    gon = true;
                }
                if on & 1 != 0 && !hide_base {
                    self.draw_grp(l, w, !gon, self.px8(front, y));
                    gon = true;
                }
                return (gon, tron);
            }
            _ => {
                if on & 15 != 0 {
                    self.draw_grp16(l, w, y, hide_base);
                    return (!hide_base, hide_base);
                }
            }
        }
        (gon, false)
    }

    fn draw_text(&self, l: &mut Line, w: usize, y: usize, opaque: bool) {
        let row = (self.src_y(self.scroll_y, y) & 1023) << 7;
        let t = &self.tvram;
        let mut i = 0;
        while i < w {
            let tx = self.scroll_x + i;
            if tx >= 1024 {
                if opaque {
                    l.bg[i + PAD..w + PAD].fill(self.tpal[0]);
                    l.flag[i + PAD..w + PAD].fill(0);
                }
                return;
            }
            let a = row + (tx >> 3);
            let p = [t[a], t[a + 0x20000], t[a + 0x40000], t[a + 0x60000]];
            for bit in (tx & 7)..8 {
                if i == w {
                    break;
                }
                let s = 7 - bit;
                let c = ((p[0] >> s) & 1)
                    | (((p[1] >> s) & 1) << 1)
                    | (((p[2] >> s) & 1) << 2)
                    | (((p[3] >> s) & 1) << 3);
                if opaque {
                    l.flag[i + PAD] = (c != 0) as u8;
                    l.bg[i + PAD] = self.tpal[c as usize];
                } else if c != 0 {
                    l.flag[i + PAD] |= 1;
                    l.bg[i + PAD] = self.tpal[c as usize];
                }
                i += 1;
            }
        }
    }

    fn chr16(&self, n: usize, x: usize, y: usize) -> u8 {
        let a = n * 128 + (x >> 3) * 64 + y * 4 + ((x & 7) >> 1);
        nibble(self.bg[a], x)
    }

    fn chr8(&self, n: usize, x: usize, y: usize) -> u8 {
        nibble(self.bg[n * 32 + y * 4 + (x >> 1)], x)
    }

    fn draw_sprites(&self, l: &mut Line, w: usize, line: i32, pri: u8) {
        let (hadj, vadj) = self.bg_adjust;
        for n in (0..128).rev() {
            let s = &self.sprite[n * 8..n * 8 + 8];
            if s[7] & 3 != pri {
                continue;
            }
            let word = |i: usize| u16::from_be_bytes([s[i], s[i + 1]]) as i32;
            let x0 = ((word(0) + hadj) & 1023) as usize;
            let dy = line - vadj + 16 - (word(2) & 1023);
            if x0 >= w + PAD || !(0..16).contains(&dy) {
                continue;
            }
            let (attr, chr) = (s[4], s[5] as usize);
            let mut cy = dy as usize;
            if attr & 0x80 != 0 {
                cy ^= 15;
            }
            for i in 0..16 {
                let cx = if attr & 0x40 != 0 { 15 - i } else { i };
                let c = self.chr16(chr, cx, cy);
                let o = x0 + i;
                if c != 0 && l.pri[o] >= n as u8 {
                    l.bg[o] = self.tpal[((attr << 4) | c) as usize];
                    l.flag[o] |= 2;
                    l.pri[o] = n as u8;
                }
            }
        }
    }

    fn draw_bg_plane(&self, l: &mut Line, w: usize, line: i32, plane: usize, fill: bool) {
        let r = &self.bg_regs;
        let big = r[0x11] & 3 != 0;
        let size = if big { 16 } else { 8 };
        let mask = size * 64 - 1;
        let reg = |i: usize| (((r[i] as usize) << 8) | r[i + 1] as usize) & mask;
        let (sx, sy) = (reg(plane * 4) as i32, reg(plane * 4 + 2) as i32);
        let second = if plane == 0 { r[9] & 0x06 } else { r[9] & 0x30 };
        let top = if second != 0 { 0x6000 } else { 0x4000 };
        let hadj = if big && !fill { 0 } else { self.bg_adjust.0 };
        let y = (sy + line - self.bg_adjust.1) as usize & mask;
        let mut x = (sx - hadj) as usize & mask;
        let mut i = 0;
        while i < w {
            let a = top + (y / size) * 128 + (x / size) * 2;
            let (attr, chr) = (self.bg[a], self.bg[a + 1] as usize);
            let cy = (y % size) ^ if attr & 0x80 != 0 { size - 1 } else { 0 };
            for col in x % size..size {
                if i == w {
                    break;
                }
                let cx = if attr & 0x40 != 0 {
                    size - 1 - col
                } else {
                    col
                };
                let c = if big {
                    self.chr16(chr, cx, cy)
                } else {
                    self.chr8(chr, cx, cy)
                };
                let idx = (attr << 4) | c;
                let o = i + PAD;
                // Behind text, px68k lets color 0 of other palettes fill gaps.
                if c != 0 || (fill && idx != 0 && l.flag[o] & 2 == 0) {
                    l.bg[o] = self.tpal[idx as usize];
                    l.flag[o] |= 2;
                }
                i += 1;
                x = (x + 1) & mask;
            }
        }
    }

    fn draw_bg(&self, l: &mut Line, w: usize, y: usize, opaque: bool, fill: bool) {
        let (br, cr) = (self.bg_regs[0x11], self.regs[0x29]);
        let (s1, s2) = (shift_of(br), shift_of(cr));
        let mut line = ((y as i32) << s1) >> s2;
        if br & 16 == 0 {
            line -= ((self.bg_regs[0x0f] as i32) >> s1) - ((self.regs[0x0d] as i32) >> s2);
        }
        if opaque {
            l.bg[PAD..w + PAD].fill(self.tpal[0]);
        }
        l.pri.fill(0xff);
        let ctl = self.bg_regs[9];
        self.draw_sprites(l, w, line, 1);
        if ctl & 8 != 0 && br & 3 == 0 {
            self.draw_bg_plane(l, w, line, 1, fill);
        }
        self.draw_sprites(l, w, line, 2);
        if ctl & 1 != 0 {
            self.draw_bg_plane(l, w, line, 0, fill);
        }
        self.draw_sprites(l, w, line, 3);
    }

    pub(super) fn draw_line(&mut self, y: usize) {
        if y >= self.fb_height {
            return;
        }
        let w = self.fb_width;
        let mut l = std::mem::take(&mut self.line);
        self.compose(&mut l, w, y);
        let lv = &self.level;
        let out = &mut self.fb[y * w * 4..(y + 1) * w * 4];
        for (px, &c) in out.as_chunks_mut::<4>().0.iter_mut().zip(&l.out[..w]) {
            let c = c as usize;
            let i = c & 1;
            px[0] = lv[(((c >> 6) & 31) << 1) | i];
            px[1] = lv[((c >> 10) & 0x3e) | i];
            px[2] = lv[(c & 0x3e) | i];
            px[3] = 255;
        }
        self.line = l;
    }

    fn compose(&self, l: &mut Line, w: usize, y: usize) {
        let (gon, tron) = self.draw_graphics(l, w, y);
        let [fx, on] = self.vc[2];
        let p = self.vc[1][0];
        let (gp, tp, bp) = (p & 3, (p >> 2) & 3, (p >> 4) & 3);
        let text = on & 0x20 != 0;
        let bg = on & 0x40 != 0 && self.bg_regs[8] & 2 != 0 && self.bg_regs[0x11] & 2 == 0;
        l.flag[..w + PAD].fill(0);
        let bgon;
        if bp < tp {
            if text {
                self.draw_text(l, w, y, true);
            }
            if bg {
                self.draw_bg(l, w, y, !text, false);
            }
            bgon = bg;
        } else {
            if bg {
                self.draw_bg(l, w, y, true, true);
            } else {
                l.bg[PAD..w + PAD].fill(if text { self.tpal[0] } else { 0 });
            }
            bgon = true;
            if text {
                self.draw_text(l, w, y, false);
            }
        }

        let tr = fx & 0x5d == 0x1d && tron;
        let mut drawn = false;
        l.opaque = true;

        // Back to front. On equal priority graphics is lowest, then sprites.
        if gp >= 2 {
            if gon {
                l.put_grp(w);
            }
            if tron {
                l.put_non_sp(w);
            }
        }
        if bp >= 2 && bgon {
            if tr && gp != 2 {
                if gp < tp {
                    l.put_layer_tr(w, 2);
                    drawn = true;
                }
            } else {
                l.put_layer(w, if drawn { 2 } else { 0 });
                drawn = true;
            }
        }
        if tp >= 2 && text {
            if tr && gp != 2 {
                l.put_layer_tr(w, 1);
            } else {
                l.put_layer(w, if drawn { 1 } else { 0 });
            }
        }

        if gp == 1 && gon {
            l.put_grp(w);
        }
        if bp == 1 && bgon {
            if tr && gp == 0 {
                if gp < tp {
                    l.put_layer_tr(w, 2);
                }
            } else {
                l.put_layer(w, if tp == 2 { 2 } else { 0 });
            }
        }
        if tp == 1 && tr && gp != 0 && bp > gp && bgon {
            l.put_layer_tr(w, 2);
            l.put_non_sp(w);
        } else if gp == 1 && tron && gon {
            l.put_non_sp(w);
        }
        if tp == 1 && text {
            if tr && gp == 0 {
                l.put_layer_tr(w, 1);
            } else {
                l.put_layer(w, if bp >= 1 { 1 } else { 0 });
            }
        }

        if gp == 0 && gon {
            l.put_grp(w);
        }
        if bp == 0 && bgon {
            l.put_layer(w, if tp >= 1 { 2 } else { 0 });
        }
        if tp == 0 && tr && bp > gp && bgon {
            l.put_layer_tr(w, 2);
            l.put_non_sp(w);
        } else if gp == 0 && tron {
            l.put_non_sp(w);
        }
        if tp == 0 && text {
            l.put_layer(w, 1);
        }

        if tron && fx & 0x5c == 0x14 {
            for i in 0..w {
                if l.sp[i] != 0 {
                    l.out[i] = l.sp[i];
                }
            }
        } else if tron && fx & 0x5d == 0x1c {
            for i in 0..w {
                if l.sp[i] != 0 && l.out[i] == 0 {
                    l.out[i] = blend(l.sp[i], 0);
                }
            }
        }
        if l.opaque {
            l.out[..w].fill(0);
        }
    }
}
