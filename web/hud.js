// Performance & I/O activity HUD overlay.

import { el } from './ui.js';

/**
 * host: { core, canvas, net, running, paused, fast, hurrying, frameMs }
 */
export function createHud(hudEl, host) {
  let enabled = false;
  let at = 0;
  let frames = 0;
  let fps = 0;
  let ledMask = 0;
  const ledUntil = [0, 0, 0]; // [FDD, SASI, SCSI]

  function update(t = performance.now(), force = false) {
    const show = enabled && host.running() && !host.paused();
    hudEl.hidden = !show;
    if (!show) return;
    const x = host.core();
    const act = x.x68k_disk_activity ? x.x68k_disk_activity() : 0;
    for (let i = 0; i < 3; i++) if (act & (1 << i)) ledUntil[i] = t + 180;
    const net = host.net;
    const netBit = net.active ? (net.activityAt > t ? 16 : net.connected ? 32 : 0) : 0;
    const mask =
      (ledUntil[0] > t ? 1 : 0) |
      (ledUntil[1] > t ? 2 : 0) |
      (ledUntil[2] > t ? 4 : 0) |
      (host.hurrying() ? 8 : 0) |
      netBit;
    const ledChanged = mask !== ledMask;
    const elapsed = t - at;
    if (!force && !ledChanged && elapsed < 400) return;
    ledMask = mask;
    if (elapsed >= 200) {
      fps = (frames * 1000) / elapsed;
      frames = 0;
      at = t;
    }
    const budgetMs = (x.x68k_frame_seconds() || (1 / 60)) * 1000;
    const frameMs = host.frameMs();
    const pct = `${Math.min(999, Math.round((frameMs / budgetMs) * 100))}%`;
    const cpu = `${x.x68k_cpu_kind()} ${x.x68k_clock_mhz()}MHz${host.fast() ? ' · FF' : ''}`;
    const wasmMb = (x.memory.buffer.byteLength / (1 << 20)).toFixed(0);
    const jsHeap = performance.memory?.usedJSHeapSize
      ? ` · JS ${(performance.memory.usedJSHeapSize / (1 << 20)).toFixed(0)}MB`
      : '';
    const canvas = host.canvas;
    const text =
      `FPS  ${fps.toFixed(1)} (${frameMs.toFixed(1)} ms/f)\n` +
      `CPU  ${pct} · ${cpu}\n` +
      `MEM  X68k ${x.x68k_ram_mb()}MB · WASM ${wasmMb}MB${jsHeap}\n` +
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
      frames = 0;
      ledMask = -1;
      update(at, true);
    },
    onFrame() { frames++; },
    hide(t) {
      at = t;
      frames = 0;
      hudEl.hidden = true;
    },
    update,
  };
}
