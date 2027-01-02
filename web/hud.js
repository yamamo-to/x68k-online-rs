// Performance & I/O activity HUD overlay.

import { el } from './ui.js';

/**
 * host: { canvas, net, running, paused, fast }
 */
export function createHud(hudEl, host) {
  let enabled = false;
  let at = 0;
  let ledMask = -1;
  let lastStats = null;
  const ledUntil = [0, 0, 0]; // [FDD, SASI, SCSI]

  function update(t = performance.now(), force = false, stats = lastStats) {
    if (stats) lastStats = stats;
    const show = enabled && host.running() && !host.paused() && !!lastStats;
    hudEl.hidden = !show;
    if (!show) return;
    const s = lastStats;
    for (let i = 0; i < 3; i++) if (s.diskActivity & (1 << i)) ledUntil[i] = t + 180;
    const net = host.net;
    const netBit = net.active ? (net.activityAt > t ? 16 : net.connected ? 32 : 0) : 0;
    const mask =
      (ledUntil[0] > t ? 1 : 0) |
      (ledUntil[1] > t ? 2 : 0) |
      (ledUntil[2] > t ? 4 : 0) |
      (s.hurrying ? 8 : 0) |
      netBit;
    const ledChanged = mask !== ledMask;
    const elapsed = t - at;
    if (!force && !ledChanged && elapsed < 350) return;
    ledMask = mask;
    if (elapsed >= 200) at = t;
    const pct = `${Math.min(999, Math.round((s.frameMs / s.budgetMs) * 100))}%`;
    const cpu = `${s.cpuKind} ${s.clockMhz}MHz${host.fast() ? ' · FF' : ''}`;
    const jsHeap = performance.memory?.usedJSHeapSize
      ? ` · JS ${(performance.memory.usedJSHeapSize / (1 << 20)).toFixed(0)}MB`
      : '';
    const canvas = host.canvas;
    const text =
      `FPS  ${s.fps.toFixed(1)} (${s.frameMs.toFixed(1)} ms/f)\n` +
      `CPU  ${pct} · ${cpu}\n` +
      `MEM  X68k ${s.ramMb}MB · WASM ${s.wasmMb}MB${jsHeap}\n` +
      `RES  ${canvas.width}×${canvas.height}`;
    hudEl.replaceChildren(
      text,
      el('div', { className: 'io' },
        el('span', { className: `led fdd${mask & 1 ? ' on' : ''}` }, 'FDD'),
        el('span', { className: `led hdd${mask & 2 ? ' on' : ''}` }, 'SASI'),
        el('span', { className: `led hdd${mask & 4 ? ' on' : ''}` }, 'SCSI'),
        el('span', { className: `led fast${mask & 8 ? ' on' : ''}` }, 'FAST'),
        net.active && el('span', { className: `led net${mask & 16 ? ' on' : mask & 32 ? ' link' : ''}` }, 'NET')),
    );
  }

  return {
    setEnabled(on) {
      enabled = !!on;
      at = performance.now();
      ledMask = -1;
      update(at, true);
    },
    hide(t) {
      at = t;
      hudEl.hidden = true;
    },
    update,
  };
}
