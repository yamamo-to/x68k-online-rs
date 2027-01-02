//! SDL2 framebuffer presentation and on-screen menu / keyboard overlays.

use crate::input::{Keyboard, Menu, MENU_ITEMS, ROWS};
use sdl2::pixels::PixelFormatEnum;
use sdl2::rect::Rect;
use sdl2::render::{Canvas, Texture};
use sdl2::video::Window;
use x68k_core::Machine;

#[allow(clippy::too_many_arguments)]
pub fn present<'a>(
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
    utf8_to_sjis(encoded)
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
