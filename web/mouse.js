// Mouse input: pointer capture, touch dragging, and joystick-driven movement.

import { UP, DOWN, LEFT, RIGHT, TRIG1, TRIG2 } from './joystick.js';
import { pref, setPref } from './store.js';

export const MODES = ['off', 'on', 'pad'];
export const SPEEDS = [0.5, 0.75, 1, 1.5, 2];
// Pixels per second when a direction is held, before the speed setting.
const PAD_SPEED = 360;
const TAP_MS = 300, TAP_SLOP = 8;
// Frames a click is held at least. Some games miss shorter ones.
const MIN_CLICK = 6;

export let speed = SPEEDS.includes(pref('mouse-speed', 1)) ? pref('mouse-speed', 1) : 1;
export function setSpeed(v) { speed = v; setPref('mouse-speed', v); }

/** The mode chosen for an entry, or the default given in catalog.json. */
export function modeFor(game) {
  const saved = pref('mouse', {})[game ? `game:${game.id}` : 'local'];
  if (MODES.includes(saved)) return saved;
  if (MODES.includes(game?.mouse)) return game.mouse;
  return game?.mouse === true ? 'on' : 'off';
}

export function saveMode(game, mode) {
  setPref('mouse', { ...pref('mouse', {}), [game ? `game:${game.id}` : 'local']: mode });
}

export class Mouse {
  /** `core` returns the wasm exports; `active` tells whether input is wanted. */
  constructor(canvas, { core, active, changed }) {
    Object.assign(this, { canvas, core, active, changed });
    this.mode = 'off';
    this.free = false; // Pointer lock is unavailable, so follow the free pointer.
    this.reset();

    canvas.addEventListener('mousedown', (e) => this.down(e));
    addEventListener('mouseup', (e) => { if (this.held) this.buttons(e.buttons & 3); });
    addEventListener('mousemove', (e) => {
      if (!this.enabled) return;
      if (this.locked || (this.free && (e.target === canvas || this.held))) this.move(e.movementX, e.movementY);
    });
    canvas.addEventListener('contextmenu', (e) => { if (this.mode !== 'off') e.preventDefault(); });
    document.addEventListener('pointerlockchange', () => {
      if (this.locked) this.free = false;
      else { this.unlockedAt = performance.now(); this.buttons(0); }
      if (this.locked && !this.enabled) this.release();
      changed();
    });
    document.addEventListener('pointerlockerror', () => this.refused());

    canvas.addEventListener('touchstart', (e) => this.touchStart(e), { passive: false });
    canvas.addEventListener('touchmove', (e) => this.touchMove(e), { passive: false });
    canvas.addEventListener('touchend', (e) => this.touchEnd(e), { passive: false });
    canvas.addEventListener('touchcancel', () => { this.touch = null; });
  }

  get enabled() { return this.mode !== 'off' && this.active(); }
  get locked() { return document.pointerLockElement === this.canvas; }

  setMode(mode) {
    this.mode = mode;
    this.free = false;
    this.canvas.classList.toggle('mouse', mode !== 'off');
    if (mode === 'off') this.release();
  }

  /** Forgets held input after the machine was recreated. */
  reset() {
    this.rx = this.ry = 0;
    this.letGo();
  }

  letGo() {
    this.held = this.pad = this.sent = 0;
    this.keep = [0, 0];
    this.touch = null;
    this.core()?.x68k_mouse_buttons(0);
  }

  release() {
    this.letGo();
    if (this.locked) document.exitPointerLock();
  }

  send() {
    let bits = this.held | this.pad;
    for (const i of [0, 1]) {
      const bit = 1 << i;
      if (bits & bit && !(this.sent & bit)) this.keep[i] = MIN_CLICK;
      else if (this.keep[i] > 0) bits |= bit;
    }
    if (bits === this.sent) return;
    this.sent = bits;
    this.core()?.x68k_mouse_buttons(bits);
  }

  /** Called after every emulated frame. */
  frame() {
    if (!this.keep[0] && !this.keep[1]) return;
    for (const i of [0, 1]) if (this.keep[i] > 0) this.keep[i]--;
    this.send();
  }

  buttons(bits) {
    if (bits === this.held) return;
    this.held = bits;
    this.send();
  }

  refused() {
    // Browsers refuse a new lock for a moment after the user left one.
    if (performance.now() - (this.unlockedAt ?? -1e9) < 2000) return;
    this.fallback();
  }

  fallback() {
    if (this.free || this.mode === 'off') return;
    this.free = true;
    this.changed();
  }

  down(e) {
    if (!this.enabled) return;
    e.preventDefault();
    this.canvas.focus();
    if (this.locked || this.free) { this.buttons(e.buttons & 3); return; }
    // The click that captures the pointer is not passed on.
    if (!this.canvas.requestPointerLock) { this.fallback(); this.buttons(e.buttons & 3); return; }
    try {
      this.canvas.requestPointerLock()?.catch(() => this.refused());
    } catch { this.fallback(); }
  }

  /** Moves by CSS pixels, scaled to the pixels of the emulated screen. */
  move(dx, dy) {
    const r = this.canvas.getBoundingClientRect();
    if (!r.width || !r.height) return;
    this.push((dx * this.canvas.width) / r.width, (dy * this.canvas.height) / r.height);
  }

  push(dx, dy) {
    this.rx += dx * speed;
    this.ry += dy * speed;
    const ix = Math.trunc(this.rx), iy = Math.trunc(this.ry);
    if (!ix && !iy) return;
    this.rx -= ix;
    this.ry -= iy;
    this.core().x68k_mouse_move(ix, iy);
  }

  /** Drives the mouse from joystick bits and an analog stick. */
  drive(bits, axes, seconds) {
    const axis = (neg, pos, a = 0) => {
      if (Math.abs(a) > 0.15) return a;
      return (bits & pos ? 1 : 0) - (bits & neg ? 1 : 0);
    };
    // Scale with the screen so that the pace feels alike in every mode.
    const step = PAD_SPEED * seconds;
    const [ax, ay] = axes ?? [];
    this.push(axis(LEFT, RIGHT, ax) * step * (this.canvas.width / 768), axis(UP, DOWN, ay) * step * (this.canvas.height / 512));
    const pad = (bits & TRIG1 ? 1 : 0) | (bits & TRIG2 ? 2 : 0);
    if (pad !== this.pad) { this.pad = pad; this.send(); }
  }

  // One finger drags the pointer, a tap clicks, a two-finger tap right-clicks.
  touchStart(e) {
    if (!this.enabled) return;
    e.preventDefault();
    const t = e.touches[0];
    this.touch ??= { at: performance.now(), moved: 0, fingers: 0 };
    Object.assign(this.touch, { x: t.clientX, y: t.clientY });
    this.touch.fingers = Math.max(this.touch.fingers, e.touches.length);
  }

  touchMove(e) {
    if (!this.touch) return;
    e.preventDefault();
    const t = e.touches[0], s = this.touch;
    const dx = t.clientX - s.x, dy = t.clientY - s.y;
    s.moved += Math.abs(dx) + Math.abs(dy);
    Object.assign(s, { x: t.clientX, y: t.clientY });
    if (this.enabled) this.move(dx, dy);
  }

  touchEnd(e) {
    if (!this.touch) return;
    e.preventDefault();
    const s = this.touch;
    if (e.touches.length) { Object.assign(s, { x: e.touches[0].clientX, y: e.touches[0].clientY }); return; }
    this.touch = null;
    if (this.enabled && s.moved < TAP_SLOP && performance.now() - s.at < TAP_MS) {
      this.buttons(s.fingers > 1 ? 2 : 1);
      this.buttons(0);
    }
  }
}
