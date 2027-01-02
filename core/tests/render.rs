//! Rendering tests for graphics, sprites, BG and layer compositing.

use x68k_core::video::{Video, rgba};

const RED: u16 = 30 << 6;
const GREEN: u16 = 30 << 11;
const BLUE: u16 = 30 << 1;
const WHITE: u16 = 0xfffe;

fn w16(v: &mut Video, adr: u32, val: u16) {
    for (i, b) in val.to_be_bytes().into_iter().enumerate() {
        let a = adr + i as u32;
        match a {
            0xc00000..0xe00000 => v.gvram_write(a, b),
            0xe80000..0xe82000 => v.crtc_write(a, b),
            0xe82000..0xe84000 => v.vctrl_write(a, b),
            _ => v.bg_write(a, b),
        }
    }
}

fn crtc(v: &mut Video, reg: u32, val: u16) {
    w16(v, 0xe80000 + reg, val);
}

fn gpal(v: &mut Video, i: u32, c: u16) {
    w16(v, 0xe82000 + i * 2, c);
}

fn tpal(v: &mut Video, i: u32, c: u16) {
    w16(v, 0xe82200 + i * 2, c);
}

fn vc(v: &mut Video, mode: u16, pri: u16, on: u16) {
    w16(v, 0xe82400, mode);
    w16(v, 0xe82500, pri);
    w16(v, 0xe82600, on);
}

/// 256x256 in the 31 kHz mode, with the sprite controller aligned to it.
fn video(colors: u16) -> Video {
    let mut v = Video::default();
    crtc(&mut v, 0x04, 6);
    crtc(&mut v, 0x06, 38);
    crtc(&mut v, 0x0c, 40);
    crtc(&mut v, 0x0e, 552);
    crtc(&mut v, 0x28, colors << 8 | 0x10);
    w16(&mut v, 0xeb080c, 10);
    w16(&mut v, 0xeb080e, 40);
    w16(&mut v, 0xeb0810, 0x10);
    w16(&mut v, 0xeb0808, 0x0200);
    for (i, c) in [RED, GREEN, BLUE, WHITE].into_iter().enumerate() {
        gpal(&mut v, i as u32 + 1, c);
        tpal(&mut v, i as u32 + 1, c);
        tpal(&mut v, 0x11 + i as u32, c);
    }
    v.begin_frame();
    assert_eq!((v.fb_width, v.fb_height), (256, 256));
    v
}

fn render(v: &mut Video) {
    v.begin_frame();
    for line in v.vstart..v.vend {
        v.vline = line;
        v.draw_scanline();
    }
}

#[track_caller]
fn expect(v: &Video, x: usize, y: usize, c: u16) {
    let i = (y * v.fb_width + x) * 4;
    assert_eq!(v.fb[i..i + 4], rgba(c, 15), "pixel ({x}, {y})");
}

fn gput(v: &mut Video, page: u32, x: u32, y: u32, val: u16) {
    w16(v, 0xc00000 + page * 0x80000 + (y * 512 + x) * 2, val);
}

fn text(v: &mut Video, x: u32, y: u32, c: u8) {
    for p in 0..4 {
        if c >> p & 1 != 0 {
            let a = 0xe00000 + p * 0x20000 + y * 128 + x / 8;
            let b = v.tvram_read(a) | 0x80 >> (x % 8);
            v.tvram_write(a, b);
        }
    }
}

fn chr16(v: &mut Video, n: u32, x: u32, y: u32, c: u8) {
    let a = 0xeb8000 + n * 128 + (x / 8) * 64 + y * 4 + (x % 8) / 2;
    let b = v.bg_read(a) | if x.is_multiple_of(2) { c << 4 } else { c };
    v.bg_write(a, b);
}

fn fill16(v: &mut Video, n: u32, c: u8) {
    for i in 0..128 {
        v.bg_write(0xeb8000 + n * 128 + i, c << 4 | c);
    }
}

fn fill8(v: &mut Video, n: u32, c: u8) {
    for i in 0..32 {
        v.bg_write(0xeb8000 + n * 32 + i, c << 4 | c);
    }
}

fn sprite(v: &mut Video, n: u32, x: u16, y: u16, attr: u16, pri: u16) {
    let a = 0xeb0000 + n * 8;
    for (i, val) in [x + 16, y + 16, attr, pri].into_iter().enumerate() {
        w16(v, a + i as u32 * 2, val);
    }
}

#[test]
fn gvram_mapping_follows_crtc_mode() {
    let mut v = video(0);
    for p in 0..4 {
        gput(&mut v, p, 0, 0, 0xf0 | (p as u16 + 1));
    }
    assert_eq!(v.gvram[0], 0x4321);
    crtc(&mut v, 0x28, 0x0110);
    gput(&mut v, 1, 1, 0, 0xab);
    assert_eq!(v.gvram[1], 0xab00);
    for mode in [0x0310, 0x0b10] {
        crtc(&mut v, 0x28, mode);
        gput(&mut v, 0, 2, 0, 0x1234);
        assert_eq!(v.gvram[2], 0x1234);
        assert_eq!(
            (v.gvram_read(0xc00004), v.gvram_read(0xc00005)),
            (0x12, 0x34)
        );
        v.gvram[2] = 0;
    }
}

#[test]
fn sixteen_color_pages_stack_and_scroll() {
    let mut v = video(0);
    vc(&mut v, 0, 0x12e4, 0x000f);
    gput(&mut v, 0, 0, 0, 1);
    gput(&mut v, 1, 0, 0, 2);
    gput(&mut v, 3, 1, 0, 3);
    gput(&mut v, 2, 100, 50, 4);
    render(&mut v);
    expect(&v, 0, 0, RED);
    expect(&v, 1, 0, BLUE);

    vc(&mut v, 0, 0x12e1, 0x000f); // page 1 in front of page 0
    crtc(&mut v, 0x20, 90);
    crtc(&mut v, 0x22, 30);
    render(&mut v);
    expect(&v, 0, 0, GREEN);
    expect(&v, 10, 20, WHITE);

    vc(&mut v, 0, 0x12e1, 0x0000);
    render(&mut v);
    expect(&v, 0, 0, 0);
}

#[test]
fn eight_bit_color_pages() {
    let mut v = video(1);
    gpal(&mut v, 200, GREEN);
    gpal(&mut v, 100, BLUE);
    vc(&mut v, 1, 0x12e4, 0x000f);
    gput(&mut v, 0, 0, 0, 200);
    gput(&mut v, 1, 0, 0, 100);
    gput(&mut v, 1, 5, 5, 100);
    render(&mut v);
    expect(&v, 0, 0, GREEN);
    expect(&v, 5, 5, BLUE);
    vc(&mut v, 1, 0x124e, 0x000f);
    render(&mut v);
    expect(&v, 0, 0, BLUE);
}

#[test]
fn direct_color_goes_through_palette() {
    let mut v = video(3);
    for i in (0..256u16).step_by(2) {
        let pair = i << 8 | (i + 1);
        gpal(&mut v, i as u32, pair);
        gpal(&mut v, i as u32 + 1, pair);
    }
    vc(&mut v, 3, 0x12e4, 0x000f);
    gput(&mut v, 0, 3, 4, 0x1235);
    gput(&mut v, 0, 4, 4, 0x4321);
    render(&mut v);
    expect(&v, 3, 4, 0x1235);
    expect(&v, 4, 4, 0x4321);
    expect(&v, 5, 4, 0);
}

#[test]
fn large_graphics_page_covers_all_quadrants() {
    let mut v = video(4);
    vc(&mut v, 4, 0x12e4, 0x0010);
    for (x, y, c) in [(10, 10, 1), (600, 10, 2), (10, 600, 3), (600, 600, 4)] {
        w16(&mut v, 0xc00000 + (y * 1024 + x) * 2, c);
    }
    for (sx, sy, c) in [
        (0, 0, RED),
        (590, 0, GREEN),
        (0, 590, BLUE),
        (590, 590, WHITE),
    ] {
        crtc(&mut v, 0x18, sx);
        crtc(&mut v, 0x1a, sy);
        render(&mut v);
        expect(&v, 10, 10, c);
    }
}

#[test]
fn sprites_position_flip_and_overlap() {
    let mut v = video(0);
    vc(&mut v, 0, 0x06e4, 0x0040);
    chr16(&mut v, 1, 0, 0, 1);
    chr16(&mut v, 1, 9, 2, 2);
    sprite(&mut v, 0, 20, 30, 0x0101, 3);
    sprite(&mut v, 1, 60, 30, 0xc101, 3);
    render(&mut v);
    expect(&v, 20, 30, RED);
    expect(&v, 29, 32, GREEN);
    expect(&v, 21, 30, 0);
    expect(&v, 75, 45, RED);
    expect(&v, 66, 43, GREEN);

    fill16(&mut v, 2, 3);
    fill16(&mut v, 3, 4);
    sprite(&mut v, 5, 100, 100, 0x0102, 3);
    sprite(&mut v, 6, 100, 100, 0x0103, 3);
    sprite(&mut v, 7, 150, 100, 0x0103, 0); // hidden
    w16(&mut v, 0xeb0040, 8); // half off the left edge
    w16(&mut v, 0xeb0042, 216);
    w16(&mut v, 0xeb0044, 0x0102);
    w16(&mut v, 0xeb0046, 3);
    render(&mut v);
    expect(&v, 100, 100, BLUE);
    expect(&v, 150, 100, 0);
    expect(&v, 7, 200, BLUE);
    expect(&v, 8, 200, 0);

    w16(&mut v, 0xeb0808, 0);
    render(&mut v);
    expect(&v, 100, 100, 0);
}

#[test]
fn bg_planes_scroll_and_interleave_with_sprites() {
    let mut v = video(0);
    vc(&mut v, 0, 0x06e4, 0x0040);
    fill8(&mut v, 1, 1);
    fill8(&mut v, 2, 2);
    fill16(&mut v, 2, 3);
    // BG0 uses the first map, BG1 the second.
    w16(&mut v, 0xeb0808, 0x0219);
    w16(&mut v, 0xebc000 + 2 * 128 + 3 * 2, 0x0101); // tile (3, 2)
    w16(&mut v, 0xebe000, 0x0102);
    w16(&mut v, 0xeb0800, 4);
    w16(&mut v, 0xeb0802, 8);
    w16(&mut v, 0xeb0804, 508); // wraps around
    w16(&mut v, 0xeb0806, 500);
    render(&mut v);
    expect(&v, 20, 8, RED);
    expect(&v, 27, 15, RED);
    expect(&v, 19, 8, 0);
    expect(&v, 20, 16, 0);
    expect(&v, 4, 12, GREEN);
    expect(&v, 3, 12, 0);

    // BG0 over BG1, then sprites between and around them.
    w16(&mut v, 0xeb0800, 0);
    w16(&mut v, 0xeb0802, 0);
    w16(&mut v, 0xeb0804, 0);
    w16(&mut v, 0xeb0806, 0);
    w16(&mut v, 0xebc000, 0x0101);
    w16(&mut v, 0xebe002, 0x0102);
    render(&mut v);
    expect(&v, 0, 0, RED);
    expect(&v, 8, 0, GREEN);
    for (pri, front, back) in [(1, RED, GREEN), (2, RED, BLUE), (3, BLUE, BLUE)] {
        sprite(&mut v, 0, 0, 0, 0x0102, pri);
        render(&mut v);
        expect(&v, 0, 0, front);
        expect(&v, 8, 0, back);
    }
}

#[test]
fn bg_with_sixteen_pixel_tiles() {
    let mut v = video(0);
    crtc(&mut v, 0x06, 70);
    crtc(&mut v, 0x28, 0x0015);
    w16(&mut v, 0xeb0810, 0x15);
    vc(&mut v, 0, 0x06e4, 0x0040);
    chr16(&mut v, 1, 0, 0, 1);
    w16(&mut v, 0xeb0808, 0x0201);
    w16(&mut v, 0xebc000 + 40 * 128 + 40 * 2, 0x0101);
    w16(&mut v, 0xebc000 + 40 * 128 + 41 * 2, 0x4101);
    w16(&mut v, 0xeb0800, 600);
    w16(&mut v, 0xeb0802, 620);
    render(&mut v);
    assert_eq!((v.fb_width, v.fb_height), (512, 512));
    expect(&v, 40, 20, RED);
    expect(&v, 71, 20, RED);
}

#[test]
fn layer_priority_orders_graphics_text_and_sprites() {
    let mut v = video(0);
    fill16(&mut v, 1, 3);
    sprite(&mut v, 0, 0, 0, 0x0101, 3);
    for x in 0..3 {
        gput(&mut v, 0, x, 0, 1);
    }
    text(&mut v, 0, 0, 2);
    // (priority register, color at (0, 0), color at (1, 0))
    for (pri, all, no_text) in [
        (0x06e4, BLUE, BLUE),  // sprites, text, graphics
        (0x12e4, GREEN, BLUE), // text, sprites, graphics
        (0x18e4, RED, RED),    // graphics, sprites, text
        (0x21e4, GREEN, RED),  // text, graphics, sprites
        (0x09e4, BLUE, BLUE),  // sprites, graphics, text
        (0x24e4, RED, RED),    // graphics, text, sprites
    ] {
        vc(&mut v, 0, pri, 0x0061);
        render(&mut v);
        expect(&v, 0, 0, all);
        expect(&v, 1, 0, no_text);
    }
    vc(&mut v, 0, 0x18e4, 0x0061);
    render(&mut v);
    expect(&v, 5, 0, BLUE); // graphics color 0 is transparent
}

#[test]
fn special_priority_and_blending() {
    let mut v = video(0);
    gpal(&mut v, 4, RED);
    gpal(&mut v, 6, BLUE);
    gput(&mut v, 0, 0, 0, 5); // marked
    gput(&mut v, 0, 1, 0, 4);
    text(&mut v, 0, 0, 2);
    text(&mut v, 1, 0, 2);
    vc(&mut v, 0, 0x12e4, 0x1421);
    render(&mut v);
    expect(&v, 0, 0, RED);
    expect(&v, 1, 0, GREEN);

    // Blend the base page with the page behind it.
    gput(&mut v, 1, 0, 0, 6);
    gput(&mut v, 1, 1, 0, 6);
    vc(&mut v, 0, 0x12e4, 0x1e03);
    render(&mut v);
    expect(&v, 0, 0, 15 << 6 | 15 << 1);
    expect(&v, 1, 0, RED);

    // Blend the base page with text.
    vc(&mut v, 0, 0x24e4, 0x1d21);
    render(&mut v);
    expect(&v, 0, 0, 15 << 6 | 15 << 11);
}

#[test]
fn mid_frame_palette_change_and_contrast() {
    let mut v = video(0);
    vc(&mut v, 0, 0x12e4, 0x0001);
    gput(&mut v, 0, 0, 0, 1);
    gput(&mut v, 0, 0, 1, 1);
    v.vline = 41;
    v.draw_scanline();
    gpal(&mut v, 1, GREEN);
    v.vline = 43;
    v.draw_scanline();
    expect(&v, 0, 0, RED);
    expect(&v, 0, 1, GREEN);

    v.set_contrast(7);
    render(&mut v);
    assert_eq!(v.fb[..4], rgba(GREEN, 7));
}
