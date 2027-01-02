// Dedicated Web Worker running the x68k-rs WebAssembly emulator off the UI thread.

let x = null;
let running = false;
let paused = false;
let fast = false;
let audioOn = false;
let inputBusy = false;
let hurrying = false;

const SWAP_FRAMES = 30;
const swapWait = [0, 0];
const pendingDisk = [null, null];

let loopTimer = null;
let last = 0;
let acc = 0;
let frameMs = 0;
let hudFrames = 0;
let hudAt = 0;
let hudFps = 0;
let lastRenderAt = 0;
let freeBuf = null;

function stage(bytes) {
  const ptr = x.x68k_alloc(bytes.length);
  new Uint8Array(x.memory.buffer, ptr, bytes.length).set(bytes);
}

function output(n) {
  return new Uint8Array(x.memory.buffer, x.x68k_output(), n).slice();
}

function mountDiskNow(d, bytes) {
  swapWait[d] = 0;
  pendingDisk[d] = null;
  stage(bytes);
  x.x68k_insert_disk(d);
  x.x68k_export_disk(d, 1);
}

function tickSwap() {
  for (const d of [0, 1]) {
    if (swapWait[d] && --swapWait[d] === 0 && pendingDisk[d]) {
      mountDiskNow(d, pendingDisk[d]);
    }
  }
}

function pumpAudio() {
  if (!audioOn) return;
  const n = x.x68k_audio_len();
  if (!n) return;
  const samples = new Int16Array(x.memory.buffer, x.x68k_audio(), n).slice();
  x.x68k_audio_clear();
  self.postMessage({ type: 'audio', samples }, [samples.buffer]);
}

function pumpNet() {
  if (!x?.x68k_net_pop_tx) return;
  for (let i = 0; i < 16; i++) {
    const n = x.x68k_net_pop_tx();
    if (!n) break;
    const frame = output(n);
    self.postMessage({ type: 'netTx', frame }, [frame.buffer]);
  }
}

function makeStats(t) {
  const elapsed = t - hudAt;
  if (elapsed >= 200) {
    hudFps = (hudFrames * 1000) / elapsed;
    hudFrames = 0;
    hudAt = t;
  }
  return {
    fps: hudFps,
    frameMs,
    budgetMs: (x.x68k_frame_seconds() || (1 / 60)) * 1000,
    cpuKind: x.x68k_cpu_kind(),
    clockMhz: x.x68k_clock_mhz(),
    ramMb: x.x68k_ram_mb(),
    wasmMb: Math.round(x.memory.buffer.byteLength / (1 << 20)),
    diskActivity: x.x68k_disk_activity ? x.x68k_disk_activity() : 0,
    hurrying,
  };
}

function postFrame(t) {
  const w = x.x68k_width();
  const h = x.x68k_height();
  const len = w * h * 4;
  const src = new Uint8Array(x.memory.buffer, x.x68k_framebuffer(), len);
  let buf = freeBuf && freeBuf.byteLength === len ? freeBuf : new ArrayBuffer(len);
  freeBuf = null;
  new Uint8Array(buf).set(src);
  lastRenderAt = t;
  self.postMessage({ type: 'frame', buf, w, h, stats: makeStats(t) }, [buf]);
}

function runFrame(render) {
  tickSwap();
  x.x68k_set_render(render ? 1 : 0);
  x.x68k_run_frame();
  hudFrames++;
}

const isHurry = () => !fast && !!x.x68k_hurrying() && !inputBusy;

function stopLoop() {
  if (loopTimer !== null) {
    clearTimeout(loopTimer);
    loopTimer = null;
  }
}

function scheduleLoop(delay = 0) {
  if (loopTimer !== null || !running || paused) return;
  loopTimer = setTimeout(stepLoop, delay);
}

function stepLoop() {
  loopTimer = null;
  if (!running || paused) return;
  const t = performance.now();
  const dt = Math.min(Math.max((t - last) / 1000, 0), 0.1);
  acc = Math.min(acc + dt, 0.1);
  last = t;

  let ran = false;
  let rendered = false;
  let nextDelay = 4;

  if (fast) {
    // Run continuously in 30ms bursts with 20 FPS preview so ~98% of a CPU core
    // goes directly into emulation while keeping messages responsive.
    const until = t + 30;
    const needRender = t - lastRenderAt >= 50;
    while (performance.now() < until) {
      const f0 = performance.now();
      runFrame(false);
      const fd = performance.now() - f0;
      frameMs = frameMs ? frameMs * 0.8 + fd * 0.2 : fd;
      ran = true;
    }
    if (needRender) {
      runFrame(true);
      rendered = true;
      ran = true;
    }
    acc = 0;
    nextDelay = 0;
  } else if (isHurry()) {
    const until = t + 24;
    x.x68k_audio_clear();
    do {
      tickSwap();
      x.x68k_skip_frame();
      hudFrames++;
      ran = true;
    } while (performance.now() < until && isHurry());
    if (t - lastRenderAt >= 50) {
      runFrame(true);
      rendered = true;
    }
    acc = 0;
    nextDelay = 0;
  } else {
    const budget = t + 16;
    for (let step = x.x68k_frame_seconds(); acc >= step; step = x.x68k_frame_seconds()) {
      acc -= step;
      const more = acc >= step && performance.now() + frameMs < budget;
      const f0 = performance.now();
      runFrame(!more);
      const fd = performance.now() - f0;
      frameMs = frameMs ? frameMs * 0.8 + fd * 0.2 : fd;
      ran = true;
      if (!more) {
        rendered = true;
        if (acc >= step) acc = 0;
        break;
      }
    }
    const step = x.x68k_frame_seconds() || (1 / 60);
    const remainMs = Math.max(0, (step - acc) * 1000);
    nextDelay = Math.min(12, Math.max(1, Math.floor(remainMs * 0.8)));
  }

  const nowHurry = isHurry();
  if (nowHurry !== hurrying) hurrying = nowHurry;

  if (ran) {
    pumpAudio();
    pumpNet();
    const now = performance.now();
    if (rendered) postFrame(now);
    else self.postMessage({ type: 'stats', stats: makeStats(now) });
  }

  scheduleLoop(nextDelay);
}

function collectDirty() {
  const fdds = [];
  for (const d of [0, 1]) {
    if (swapWait[d]) continue;
    const dirty = x.x68k_disk_dirty(d);
    const has = !!x.x68k_has_disk(d);
    let bytes = null;
    if (dirty & 2) bytes = output(x.x68k_export_disk(d, 1));
    if (dirty & 1) bytes = output(x.x68k_export_disk(d, 0));
    if (bytes || !has) fdds.push({ d, bytes, has });
  }
  const hdds = [];
  for (let slot = 0; slot < 16; slot++) {
    if (!x.x68k_hdd_dirty_slot(slot)) continue;
    hdds.push({ slot, changes: output(x.x68k_hdd_changes_slot(slot)) });
    x.x68k_release_output();
  }
  const scsis = [];
  for (let id = 0; id < 7; id++) {
    if (!x.x68k_scsi_dirty(id)) continue;
    scsis.push({ id, changes: output(x.x68k_scsi_changes(id)) });
    x.x68k_release_output();
  }
  return { fdds, hdds, scsis };
}

async function handleRpc(cmd, p) {
  switch (cmd) {
    case 'init': {
      const r = await fetch(new URL('./x68k.wasm', import.meta.url));
      if (!r.ok) throw new Error(`x68k.wasm (${r.status})`);
      ({ instance: { exports: x } } = await WebAssembly.instantiate(await r.arrayBuffer(), {}));
      return {
        result: {
          sampleRate: x.x68k_sample_rate(),
          hddBlankSize: x.x68k_hdd_blank_size(),
          scsiBlankSize: x.x68k_scsi_blank_size(),
        },
      };
    }
    case 'diskSupported': {
      if (!p.bytes || p.bytes.length > (4 << 20)) return { result: false };
      stage(p.bytes);
      return { result: !!x.x68k_disk_supported() };
    }
    case 'hddSupported':
      return { result: !!x.x68k_hdd_supported(p.len) };
    case 'scsiSupported':
      return { result: !!x.x68k_scsi_supported(p.len) };
    case 'blankDisk': {
      const bytes = output(x.x68k_blank_disk());
      return { result: bytes, transfer: [bytes.buffer] };
    }
    case 'start': {
      stopLoop();
      stage(p.ipl); x.x68k_load_rom(0);
      stage(p.cgrom); x.x68k_load_rom(1);
      if (x.x68k_create(p.unixTime) !== 0) return { result: { ok: false, error: 'rom' } };
      if (p.cpu === 68040 && x.x68k_set_cpu_68040) x.x68k_set_cpu_68040(1);
      else if (p.cpu === 68030) x.x68k_set_cpu_68030(1);
      if (p.ram) x.x68k_set_ram_mb(p.ram);
      if (p.clock) x.x68k_set_clock_mhz(p.clock);
      x.x68k_set_fast_load(p.fastLoad ? 1 : 0);
      for (const d of [0, 1]) {
        swapWait[d] = 0;
        pendingDisk[d] = null;
        if (p.disks[d]) mountDiskNow(d, p.disks[d]);
      }
      for (const h of p.hdds) {
        stage(h.base);
        x.x68k_attach_hdd_slot(h.slot);
        stage(h.changes);
        x.x68k_hdd_apply_slot(h.slot);
      }
      for (const s of p.scsis) {
        stage(s.base);
        x.x68k_attach_scsi_id(s.id);
        stage(s.changes);
        x.x68k_scsi_apply(s.id);
      }
      if (p.kernel) {
        stage(p.kernel);
        if (!x.x68k_boot_kernel(p.bootdev >>> 0, 0)) return { result: { ok: false, error: 'kernel' } };
        if (p.clock) x.x68k_set_clock_mhz(p.clock);
        if (p.mac && x.x68k_net_set_mac) {
          x.x68k_net_set_mac(p.mac[0], p.mac[1], p.mac[2], p.mac[3], p.mac[4], p.mac[5]);
        }
      }
      fast = false;
      audioOn = false;
      x.x68k_set_audio(0);
      running = true;
      const now = performance.now();
      last = hudAt = lastRenderAt = now;
      acc = 0;
      hudFrames = 0;
      frameMs = 0;
      scheduleLoop(0);
      return { result: { ok: true } };
    }
    case 'reset':
      x.x68k_reset();
      x.x68k_audio_clear();
      return { result: true };
    case 'insertDisk':
      if (p.wait) {
        pendingDisk[p.d] = p.bytes;
        swapWait[p.d] = SWAP_FRAMES;
      } else {
        mountDiskNow(p.d, p.bytes);
      }
      return { result: true };
    case 'ejectDisk': {
      let hadDisk = false;
      if (running && !swapWait[p.d] && x.x68k_has_disk(p.d)) {
        x.x68k_eject_disk(p.d);
        x.x68k_export_disk(p.d, 1);
        hadDisk = true;
      } else if (swapWait[p.d] > 0) {
        hadDisk = true;
      }
      swapWait[p.d] = 0;
      pendingDisk[p.d] = null;
      return { result: { hadDisk } };
    }
    case 'exportDisk': {
      if (!running || swapWait[p.d] || !x.x68k_has_disk(p.d)) return { result: null };
      const bytes = output(x.x68k_export_disk(p.d, p.clear ? 1 : 0));
      return { result: bytes, transfer: [bytes.buffer] };
    }
    case 'flush': {
      if (!running) return { result: { fdds: [], hdds: [], scsis: [] } };
      const dirty = collectDirty();
      const transfer = [];
      for (const f of dirty.fdds) if (f.bytes) transfer.push(f.bytes.buffer);
      for (const h of dirty.hdds) transfer.push(h.changes.buffer);
      for (const s of dirty.scsis) transfer.push(s.changes.buffer);
      return { result: dirty, transfer };
    }
    case 'saveState': {
      for (const d of [0, 1]) {
        if (swapWait[d] && pendingDisk[d]) mountDiskNow(d, pendingDisk[d]);
      }
      const core = output(x.x68k_save_state());
      return { result: core, transfer: [core.buffer] };
    }
    case 'loadState': {
      stage(p.core);
      const err = x.x68k_load_state();
      if (err) return { result: { err } };
      x.x68k_audio_clear();
      const fdds = [];
      for (const d of [0, 1]) {
        swapWait[d] = 0;
        pendingDisk[d] = null;
        if (x.x68k_has_disk(d)) {
          fdds.push({ d, bytes: output(x.x68k_export_disk(d, 0)) });
        }
      }
      const hdds = [];
      for (let slot = 0; slot < 16; slot++) {
        if (!x.x68k_hdd_dirty_slot(slot)) continue;
        hdds.push({ slot, changes: output(x.x68k_hdd_changes_slot(slot)) });
        x.x68k_release_output();
      }
      const scsis = [];
      for (let id = 0; id < 7; id++) {
        if (!x.x68k_scsi_dirty(id)) continue;
        scsis.push({ id, changes: output(x.x68k_scsi_changes(id)) });
        x.x68k_release_output();
      }
      postFrame(performance.now());
      const transfer = [
        ...fdds.map((f) => f.bytes.buffer),
        ...hdds.map((h) => h.changes.buffer),
        ...scsis.map((s) => s.changes.buffer),
      ];
      return { result: { err: 0, fdds, hdds, scsis }, transfer };
    }
    case 'setFont':
      stage(p.bytes);
      x.x68k_set_font();
      return { result: true };
    default:
      throw new Error(`unknown rpc: ${cmd}`);
  }
}

self.onmessage = async (e) => {
  const msg = e.data;
  if (msg.rpc) {
    try {
      const { result, transfer } = await handleRpc(msg.cmd, msg.payload);
      self.postMessage({ rpc: msg.rpc, ok: true, result }, transfer ?? []);
    } catch (err) {
      self.postMessage({ rpc: msg.rpc, ok: false, error: err?.message || String(err) });
    }
    return;
  }
  switch (msg.type) {
    case 'recycle':
      freeBuf = msg.buf;
      break;
    case 'key':
      x?.x68k_key(msg.code, msg.down);
      break;
    case 'joystick':
      x?.x68k_joystick(msg.port, msg.bits);
      break;
    case 'mouseMove':
      x?.x68k_mouse_move(msg.dx, msg.dy);
      break;
    case 'mouseButtons':
      x?.x68k_mouse_buttons(msg.bits);
      break;
    case 'setFast':
      fast = !!msg.on;
      acc = 0;
      break;
    case 'setFastLoad':
      x?.x68k_set_fast_load(msg.on ? 1 : 0);
      break;
    case 'setAudio':
      audioOn = !!msg.on;
      x?.x68k_set_audio(audioOn ? 1 : 0);
      break;
    case 'setPaused':
      paused = !!msg.on;
      if (paused) {
        stopLoop();
      } else if (running) {
        last = hudAt = performance.now();
        acc = 0;
        hudFrames = 0;
        scheduleLoop(0);
      }
      break;
    case 'setInputBusy':
      inputBusy = !!msg.busy;
      break;
    case 'netRx':
      if (x?.x68k_net_push_rx) {
        stage(msg.frame);
        x.x68k_net_push_rx();
      }
      break;
  }
};
