// Keyboard and gamepad input to X68000 joystick bits.

import { tr } from './i18n.js';
import { pref, setPref } from './store.js';

export const UP = 0x01, DOWN = 0x02, LEFT = 0x04, RIGHT = 0x08, TRIG1 = 0x20, TRIG2 = 0x40;

// `key` is the default keyboard code; `pad` lists default standard gamepad buttons.
export const ACTIONS = [
  { id: 'up', get label() { return tr('上'); }, bit: UP, key: 'ArrowUp', pad: [12] },
  { id: 'down', get label() { return tr('下'); }, bit: DOWN, key: 'ArrowDown', pad: [13] },
  { id: 'left', get label() { return tr('左'); }, bit: LEFT, key: 'ArrowLeft', pad: [14] },
  { id: 'right', get label() { return tr('右'); }, bit: RIGHT, key: 'ArrowRight', pad: [15] },
  { id: 'trig1', get label() { return tr('ボタン 1'); }, bit: TRIG1, key: 'KeyZ', pad: [0, 3] },
  { id: 'trig2', get label() { return tr('ボタン 2'); }, bit: TRIG2, key: 'KeyX', pad: [1, 2] },
  { id: 'start', get label() { return tr('スタート（Enter）'); }, bit: 0, key: 'Enter', pad: [9] },
];

export const bindings = {
  keys: {}, // action id -> keyboard code
  pad: {}, // action id -> button numbers
  extra: {}, // keyboard code -> X68000 scan code
};

export function resetBindings() {
  bindings.keys = Object.fromEntries(ACTIONS.map((a) => [a.id, a.key]));
  bindings.pad = Object.fromEntries(ACTIONS.map((a) => [a.id, [...a.pad]]));
  bindings.extra = {};
}

resetBindings();
{
  const saved = pref('bindings', {});
  Object.assign(bindings.keys, saved.keys);
  Object.assign(bindings.pad, saved.pad);
  Object.assign(bindings.extra, saved.extra);
}

export const saveBindings = () => setPref('bindings', bindings);

export const keyAction = (code) => ACTIONS.find((a) => bindings.keys[a.id] === code);

export const pressed = (pad, i) => !!pad.buttons[i]?.pressed;
export const padHeld = (pad, id) => bindings.pad[id].some((i) => pressed(pad, i));

export function padBits(pad) {
  let bits = 0;
  for (const a of ACTIONS) if (padHeld(pad, a.id)) bits |= a.bit;
  const [ax = 0, ay = 0] = pad.axes;
  if (ay < -0.5) bits |= UP;
  if (ay > 0.5) bits |= DOWN;
  if (ax < -0.5) bits |= LEFT;
  if (ax > 0.5) bits |= RIGHT;
  return bits;
}

// Opposite directions cancel out, as on a real stick.
export function normalize(bits) {
  if ((bits & (UP | DOWN)) === (UP | DOWN)) bits &= ~(UP | DOWN);
  if ((bits & (LEFT | RIGHT)) === (LEFT | RIGHT)) bits &= ~(LEFT | RIGHT);
  return bits;
}

export function pads() {
  return [...(navigator.getGamepads?.() ?? [])].filter((p) => p?.connected).slice(0, 2);
}
