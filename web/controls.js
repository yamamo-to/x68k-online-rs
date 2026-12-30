// The key assignment panel.

import { tr } from './i18n.js';
import { ACTIONS, bindings, resetBindings, saveBindings, pads, pressed } from './joystick.js';
import { SPEEDS, speed, setSpeed } from './mouse.js';
import { X68K_KEYS, keyLabel, x68kLabel } from './keymap.js';
import { $, el, button, note, openPanel } from './ui.js';

const padNames = () => [tr('下ボタン'), tr('右ボタン'), tr('左ボタン'), tr('上ボタン'), 'L1', 'R1', 'L2', 'R2', 'Select', 'Start', 'L3', 'R3', tr('十字 ↑'), tr('十字 ↓'), tr('十字 ←'), tr('十字 →')];
const padLabel = (list) => list.map((i) => padNames()[i] ?? tr('ボタン {0}', i)).join(tr('・')) || tr('未設定');

let cancel = null;

function stop() {
  cancel?.();
  cancel = null;
}

function begin(target, text) {
  stop();
  const label = target.textContent;
  target.textContent = text;
  return (cleanup) => { cancel = () => { cleanup(); target.textContent = label; }; };
}

/** Waits for one key press. Escape cancels. */
function captureKey(target, done) {
  const onStop = begin(target, tr('キーを押してください'));
  const onKey = (e) => {
    e.preventDefault();
    e.stopPropagation();
    stop();
    if (e.code !== 'Escape' && e.code) done(e.code);
    render();
  };
  addEventListener('keydown', onKey, true);
  onStop(() => removeEventListener('keydown', onKey, true));
}

function capturePad(target, done) {
  const onStop = begin(target, pads().length ? tr('ボタンを押してください') : tr('ゲームパッドが見つかりません'));
  const down = () => pads().flatMap((p) => p.buttons.map((_, i) => i).filter((i) => pressed(p, i)));
  let before = down();
  let raf = requestAnimationFrame(function poll() {
    const now = down();
    const hit = now.find((i) => !before.includes(i));
    before = now;
    if (hit === undefined) { raf = requestAnimationFrame(poll); return; }
    stop();
    done(hit);
    render();
  });
  const onKey = (e) => {
    if (e.code !== 'Escape') return;
    e.preventDefault();
    e.stopPropagation();
    stop();
    render();
  };
  addEventListener('keydown', onKey, true);
  onStop(() => { cancelAnimationFrame(raf); removeEventListener('keydown', onKey, true); });
}

function assignKey(id, code) {
  // Swap with whichever action already used this key.
  const other = ACTIONS.find((a) => a.id !== id && bindings.keys[a.id] === code);
  if (other) bindings.keys[other.id] = bindings.keys[id];
  bindings.keys[id] = code;
  saveBindings();
}

function assignPad(id, i) {
  const other = ACTIONS.find((a) => a.id !== id && bindings.pad[a.id].includes(i));
  if (other) {
    bindings.pad[other.id] = bindings.pad[other.id].filter((b) => b !== i);
    if (!bindings.pad[other.id].length) bindings.pad[other.id] = bindings.pad[id];
  }
  bindings.pad[id] = [i];
  saveBindings();
}

let onChange = () => {};

function render() {
  onChange();
  const body = $('panel-body'), scroll = body.scrollTop;
  const rows = ACTIONS.map((a) => el('tr', { 'data-action': a.id },
    el('th', { scope: 'row' }, a.label),
    el('td', {}, button(keyLabel(bindings.keys[a.id]), (e) => captureKey(e.currentTarget, (c) => assignKey(a.id, c)), { className: 'bind key' })),
    el('td', {}, button(padLabel(bindings.pad[a.id]), (e) => capturePad(e.currentTarget, (i) => assignPad(a.id, i)), { className: 'bind pad' })),
  ));

  const extra = Object.entries(bindings.extra).map(([code, scan]) => el('div', { className: 'row' },
    el('span', { className: 'grow' }, `${keyLabel(code)} → ${x68kLabel(X68K_KEYS.find(([, s]) => s === scan)?.[0] ?? String(scan))}`),
    button(tr('削除'), () => { delete bindings.extra[code]; saveBindings(); render(); }),
  ));
  const pick = el('select', { id: 'extra-key', 'aria-label': tr('割り当てる X68000 のキー') },
    ...X68K_KEYS.map(([name, scan]) => el('option', { value: scan }, x68kLabel(name))));
  pick.value = 0x55;

  const pace = el('select', { id: 'mouse-speed', 'aria-label': tr('マウスの速さ') },
    ...SPEEDS.map((v) => el('option', { value: v }, tr('{0} 倍', v))));
  pace.value = speed;
  pace.onchange = () => setSpeed(Number(pace.value));

  openPanel(tr('キー設定'),
    el('h3', {}, tr('ジョイスティック')),
    note(tr('変更したい欄を押してから、割り当てるキーやボタンを押します。Esc で取り消せます。キーボードの割り当ては「キーをジョイスティックに」が有効なときに使われます。')),
    el('table', { className: 'keys' },
      el('thead', {}, el('tr', {}, el('th'), el('th', {}, tr('キーボード')), el('th', {}, tr('ゲームパッド')))),
      el('tbody', {}, ...rows)),
    note(tr('ゲームパッドの左スティックは常に方向入力になります。')),
    el('h3', {}, tr('マウス')),
    note(tr('「マウス: キー・パッドで操作」では、上の割り当てでポインタを動かします。ボタン 1 が左クリック、ボタン 2 が右クリックです。')),
    el('div', { className: 'row' }, el('span', {}, tr('ポインタの速さ')), pace),
    el('h3', {}, tr('X68000 のキー')),
    note(tr('XF キーや HELP など、PC のキーボードにないキーを好きなキーに割り当てます。')),
    ...extra,
    el('div', { className: 'row' }, pick,
      button(tr('割り当てるキーを選ぶ'), (e) => captureKey(e.currentTarget, (c) => { bindings.extra[c] = Number(pick.value); saveBindings(); }), { id: 'extra-add' })),
    el('div', { className: 'actions' },
      button(tr('初期設定に戻す'), () => { stop(); resetBindings(); saveBindings(); setSpeed(1); render(); }, { id: 'keys-reset' })),
  );
  body.scrollTop = scroll;
}

export function openControls(changed) {
  onChange = changed;
  stop();
  render();
}

$('panel').addEventListener('close', stop);
$('panel').addEventListener('pointerdown', stop, true);
