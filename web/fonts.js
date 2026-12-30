// Font ROM choices listed in media/fonts/fonts.json.

import { tr } from './i18n.js';
import { pref, setPref } from './store.js';
import { el, note, openPanel, closePanel } from './ui.js';

export const CGROM_SIZE = 0xc0000;
const BASE = { id: 'machine', get label() { return tr('実機フォント'); }, get note() { return tr('標準'); } };
let fonts = [BASE];
let current = BASE;
const cache = new Map();

export const usableFont = (b) => b?.length === CGROM_SIZE && b.subarray(0x3a800 + 0x41 * 16, 0x3a800 + 0x42 * 16).some((v) => v);

export const currentFont = () => current;
export const hasFonts = () => fonts.length > 1;

async function load(font, base) {
  if (font === BASE) return base();
  if (!cache.has(font.id)) {
    const p = fetch(font.url).then(async (r) => {
      const b = r.ok ? new Uint8Array(await r.arrayBuffer()) : null;
      if (!usableFont(b)) throw new Error(tr('{0} を読み込めませんでした', font.label));
      return b;
    });
    p.catch(() => cache.delete(font.id));
    cache.set(font.id, p);
  }
  return cache.get(font.id);
}

/** Loads the list and returns the remembered font, or null for the base ROM. */
export async function initFonts() {
  const url = new URL('media/fonts/fonts.json', location.href);
  try {
    const r = await fetch(url);
    if (!r.ok) return null;
    const list = (await r.json()).fonts ?? [];
    fonts = [BASE, ...list.filter((f) => f.id && f.file).map((f) => ({
      id: String(f.id), label: String(f.label || f.id), note: String(f.note || ''), url: new URL(f.file, url).href,
    }))];
  } catch {
    return null;
  }
  const saved = fonts.find((f) => f.id === pref('font', BASE.id));
  if (!saved || saved === BASE) return null;
  try {
    const b = await load(saved);
    current = saved;
    return b;
  } catch {
    return null;
  }
}

export function forgetFont() {
  current = BASE;
  setPref('font', BASE.id);
}

// 「日本語のフォント」 in JIS codes.
const SAMPLE = [0x467c, 0x4b5c, 0x386c, 0x244e, 0x2555, 0x2529, 0x2573, 0x2548, ...Array.from(' ABC abc 123', (c) => c.charCodeAt(0))];

function preview(canvas, rom) {
  const ctx = canvas.getContext('2d');
  ctx.fillStyle = '#000';
  ctx.fillRect(0, 0, canvas.width, canvas.height);
  ctx.fillStyle = '#fff';
  let x = 4;
  for (const code of SAMPLE) {
    const wide = code > 0xff, w = wide ? 16 : 8;
    const ku = (code >> 8) - 0x20;
    const at = wide ? ((ku <= 8 ? ku - 1 : ku - 8) * 94 + (code & 0xff) - 0x21) * 32 : 0x3a800 + code * 16;
    for (let y = 0; y < 16; y++) {
      for (let i = 0; i < w; i++) if (rom[at + y * (w / 8) + (i >> 3)] & (0x80 >> (i & 7))) ctx.fillRect(x + i, y + 4, 1, 1);
    }
    x += w;
  }
}

export function openFonts(base, apply, running) {
  const msg = note(running ? tr('選んだフォントは、これから描かれる文字に使われます。画面全体を切り替えるにはリセットしてください。') : tr('起動したときに使うフォントを選びます。'));
  const list = fonts.map((f) => {
    const canvas = el('canvas', { width: 232, height: 24, 'aria-hidden': 'true' });
    const item = el('button', { type: 'button', className: 'font', 'data-font': f.id, 'aria-pressed': String(f === current) },
      el('span', {}, f.label, el('small', {}, f.note)), canvas);
    load(f, base).then((b) => b && preview(canvas, b), () => { item.disabled = true; item.firstChild.append(el('small', {}, tr('読み込めません'))); });
    item.onclick = async () => {
      try {
        const b = await load(f, base);
        if (!b) { msg.textContent = tr('先に CGROM を選んでください。'); return; }
        current = f;
        setPref('font', f.id);
        apply(b);
        closePanel();
      } catch (err) {
        msg.textContent = err.message;
      }
    };
    return item;
  });
  openPanel(tr('フォント'), msg, el('div', { className: 'fonts' }, ...list));
}
