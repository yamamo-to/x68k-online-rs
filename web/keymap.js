// Browser keyboard events to X68000 scan codes.

import { tr } from './i18n.js';

const SHIFT = 0x70;

const named = {
  Escape: 0x01, Backspace: 0x0f, Tab: 0x10, Enter: 0x1d, Space: 0x35,
  Home: 0x36, Delete: 0x37, PageUp: 0x38, PageDown: 0x39, End: 0x3a,
  ArrowLeft: 0x3b, ArrowUp: 0x3c, ArrowRight: 0x3d, ArrowDown: 0x3e,
  NumLock: 0x3f, NumpadDivide: 0x40, NumpadMultiply: 0x41, NumpadSubtract: 0x42,
  NumpadAdd: 0x46, NumpadEnter: 0x4e, NumpadDecimal: 0x51,
  ShiftLeft: SHIFT, ShiftRight: SHIFT, ControlLeft: 0x71, ControlRight: 0x71,
  AltLeft: 0x72, AltRight: 0x73, Insert: 0x5e, CapsLock: 0x5d, Pause: 0x61,
  F11: 0x61, F12: 0x62,
  Convert: 0x57, NonConvert: 0x55, KanaMode: 0x5a, Lang1: 0x56, Lang2: 0x5a,
  IntlRo: 0x34, IntlYen: 0x0e,
};
[0x4f, 0x4b, 0x4c, 0x4d, 0x47, 0x48, 0x49, 0x43, 0x44, 0x45].forEach((c, i) => (named[`Numpad${i}`] = c));
for (let i = 0; i < 10; i++) named[`F${i + 1}`] = 0x63 + i;

const rows = [
  [0x02, '1234567890-^\\', '!"#$%&\'()\0=~|'],
  [0x11, 'qwertyuiop@[', 'QWERTYUIOP`{'],
  [0x1e, 'asdfghjkl;:]', 'ASDFGHJKL+*}'],
  [0x2a, 'zxcvbnm,./\0', 'ZXCVBNM<>?_'],
];
const chars = new Map();
for (const [base, plain, shifted] of rows) {
  [...plain].forEach((ch, i) => chars.set(ch, { code: base + i, shift: false }));
  [...shifted].forEach((ch, i) => ch !== '\0' && chars.set(ch, { code: base + i, shift: true }));
}

const physical = { Minus: 0x0c, Equal: 0x0d, BracketLeft: 0x1b, BracketRight: 0x1c,
  Semicolon: 0x27, Quote: 0x28, Backslash: 0x29, Comma: 0x31, Period: 0x32, Slash: 0x33, Backquote: 0x0e };
for (const [base, plain] of rows) {
  [...plain].forEach((ch, i) => {
    if (/[a-z]/.test(ch)) physical[`Key${ch.toUpperCase()}`] = base + i;
    if (/[0-9]/.test(ch)) physical[`Digit${ch}`] = base + i;
  });
}

// Returns { code, shift } where shift is the Shift state the X68000 needs,
// or undefined to keep whatever the user is holding.
export function translate(e) {
  if (named[e.code] && !(e.code.startsWith('Intl') && chars.has(e.key))) return { code: named[e.code] };
  const hit = chars.get(e.key);
  if (hit && !e.ctrlKey) return hit;
  const code = physical[e.code] ?? hit?.code;
  return code ? { code } : null;
}

export { SHIFT };

// X68000 keys offered for custom assignment.
export const X68K_KEYS = [
  ['ESC', 0x01], ['BS', 0x0f], ['TAB', 0x10], ['RETURN', 0x1d], ['SPACE', 0x35],
  ['HOME', 0x36], ['DEL', 0x37], ['ROLL UP', 0x38], ['ROLL DOWN', 0x39], ['UNDO', 0x3a],
  ['←', 0x3b], ['↑', 0x3c], ['→', 0x3d], ['↓', 0x3e],
  ['XF1', 0x55], ['XF2', 0x56], ['XF3', 0x57], ['XF4', 0x58], ['XF5', 0x59],
  ['かな', 0x5a], ['ローマ字', 0x5b], ['コード入力', 0x5c], ['CAPS', 0x5d], ['INS', 0x5e],
  ['ひらがな', 0x5f], ['全角', 0x60], ['BREAK', 0x61], ['COPY', 0x62],
  ...Array.from({ length: 10 }, (_, i) => [`F${i + 1}`, 0x63 + i]),
  ['記号入力', 0x52], ['登録', 0x53], ['HELP', 0x54],
  ['SHIFT', SHIFT], ['CTRL', 0x71], ['OPT.1', 0x72], ['OPT.2', 0x73],
  ...Array.from({ length: 10 }, (_, i) => [`テンキー ${i}`, named[`Numpad${i}`]]),
  ['テンキー ENTER', 0x4e], ['CLR', 0x3f], ['テンキー /', 0x40], ['テンキー *', 0x41],
  ['テンキー -', 0x42], ['テンキー +', 0x46], ['テンキー =', 0x4a], ['テンキー ,', 0x50], ['テンキー .', 0x51],
  ...[...'abcdefghijklmnopqrstuvwxyz0123456789'].map((c) => [c.toUpperCase(), chars.get(c).code]),
];

const KEY_NAMES = { ArrowUp: '↑', ArrowDown: '↓', ArrowLeft: '←', ArrowRight: '→', Escape: 'Esc' };

/** Display name of an entry of X68K_KEYS. */
export const x68kLabel = (name) => (name.startsWith('テンキー ') ? tr('テンキー {0}', name.slice(5)) : tr(name));

export function keyLabel(code) {
  if (!code) return tr('未設定');
  const side = code.match(/^(Shift|Control|Alt)(Left|Right)$/);
  if (side) {
    const key = side[1].replace('Control', 'Ctrl');
    return side[2] === 'Left' ? tr('左 {0}', key) : tr('右 {0}', key);
  }
  if (code.startsWith('Numpad')) return tr('テンキー {0}', code.slice(6));
  return KEY_NAMES[code] ?? code.replace(/^(Key|Digit)/, '');
}
