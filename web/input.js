// Keyboard, joystick/gamepad, mouse mode, and footer hint handling.

import { tr } from './i18n.js';
import { translate, SHIFT, keyLabel } from './keymap.js';
import { ACTIONS, bindings, keyAction, pads, padBits, padHeld, normalize } from './joystick.js';
import { Mouse } from './mouse.js';
import { $ } from './ui.js';

const ENTER = 0x1d;

/**
 * host: { core, running, paused, game }
 */
export function createInput(canvas, host) {
  const held = new Map();
  const joyHeld = new Set();
  let userShift = false;
  let tapped = 0;
  let padStart = false;
  let padCount = 0;
  let inputHeld = false;

  const mouse = new Mouse(canvas, {
    core: () => host.core(),
    active: () => host.running() && !host.paused(),
    changed: () => hint(),
  });

  function hint() {
    const parts = [];
    const g = host.game();
    if (g?.note) parts.push(g.note);
    const k = ACTIONS.map((a) => keyLabel(bindings.keys[a.id]));
    if (mouse.locked) parts.push(tr('マウスを操作中です。Esc で解放します'));
    else if (mouse.mode === 'on') {
      parts.push(mouse.free ? tr('画面の上でマウスを操作できます')
        : matchMedia('(pointer: coarse)').matches ? tr('なぞって移動、タップでクリック、2 本指のタップで右クリック')
          : tr('画面をクリックするとマウスを操作できます'));
    }
    if (mouse.mode === 'pad') parts.push(tr('{0} でポインタを移動、{1} で左クリック、{2} で右クリック', k.slice(0, 4).join(' '), k[4], k[5]));
    else if (host.keyjoy()) parts.push(tr('{0} で移動、{1} と {2} でボタン', k.slice(0, 4).join(' '), k[4], k[5]));
    if (padCount) parts.push(tr('ゲームパッド {0} 台を接続中', padCount));
    $('hint').textContent = parts.join(tr('　／　')) || tr('ドライブ 0 で 2 つのファイルか ZIP を選ぶと、両方のドライブに入ります。');
  }

  function releaseAll() {
    const x = host.core();
    for (const code of held.values()) x.x68k_key(code, 0);
    held.clear();
    joyHeld.clear();
    userShift = false;
    mouse.letGo();
  }

  function clear() {
    held.clear();
    joyHeld.clear();
    userShift = padStart = false;
    tapped = 0;
    mouse.reset();
  }

  function setMouse(mode) {
    releaseAll();
    if ($('mouse')) $('mouse').value = mode;
    mouse.setMode(mode);
    hint();
  }

  function poll(dt) {
    const x = host.core();
    const list = pads();
    if (list.length !== padCount) { padCount = list.length; hint(); }
    let bits = tapped;
    for (const code of joyHeld) bits |= keyAction(code)?.bit ?? 0;
    bits = normalize(bits | (list[0] ? padBits(list[0]) : 0));
    if (mouse.mode === 'pad') { mouse.drive(bits, list[0]?.axes, dt); bits = 0; }
    inputHeld = !!(bits || (list[1] && padBits(list[1])));
    x.x68k_joystick(0, bits);
    x.x68k_joystick(1, normalize(list[1] ? padBits(list[1]) : 0));
    const down = !!list[0] && padHeld(list[0], 'start');
    if (down !== padStart) { padStart = down; x.x68k_key(ENTER, down ? 1 : 0); }
  }

  function press(e) {
    if (!host.running() || e.metaKey) return;
    const x = host.core();
    const action = (host.keyjoy() || mouse.mode === 'pad') && keyAction(e.code);
    let k;
    if (action) {
      e.preventDefault();
      if (action.bit) {
        if (!e.repeat) tapped |= action.bit;
        joyHeld.add(e.code);
        return;
      }
      k = { code: ENTER };
    } else {
      k = bindings.extra[e.code] ? { code: bindings.extra[e.code] } : translate(e);
    }
    if (!k) return;
    e.preventDefault();
    if (k.code === SHIFT) userShift = true;
    if (k.shift !== undefined && k.shift !== userShift) {
      x.x68k_key(SHIFT, k.shift ? 1 : 0);
      x.x68k_key(k.code, 1);
      x.x68k_key(k.code, 0);
      x.x68k_key(SHIFT, userShift ? 1 : 0);
      return;
    }
    held.set(e.code, k.code);
    x.x68k_key(k.code, 1);
  }

  function release(e) {
    if (joyHeld.delete(e.code)) { e.preventDefault(); return; }
    const code = held.get(e.code);
    if (code === undefined) return;
    e.preventDefault();
    held.delete(e.code);
    if (code === SHIFT) userShift = false;
    host.core().x68k_key(code, 0);
  }

  return {
    mouse,
    hint,
    clear,
    setMouse,
    poll,
    press,
    release,
    releaseAll,
    isBusy: () => inputHeld || held.size > 0 || mouse.sent,
    resetTapped: () => { tapped = 0; },
  };
}
