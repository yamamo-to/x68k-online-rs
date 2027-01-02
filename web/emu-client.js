// Main-thread client for the dedicated x68k-rs WebAssembly Web Worker.

export class EmuClient {
  constructor(handlers = {}) {
    this.handlers = handlers;
    this.worker = new Worker(new URL('./emu-worker.js', import.meta.url), { type: 'module' });
    this.nextId = 1;
    this.pending = new Map();
    this.sampleRate = 44100;
    this.hddBlankSize = 40 << 20;
    this.scsiBlankSize = 40 << 20;
    this.lastStats = null;

    this.worker.onmessage = (e) => {
      const msg = e.data;
      if (msg.rpc) {
        const entry = this.pending.get(msg.rpc);
        if (!entry) return;
        this.pending.delete(msg.rpc);
        if (msg.ok) entry.resolve(msg.result);
        else entry.reject(new Error(msg.error));
        return;
      }
      switch (msg.type) {
        case 'frame':
          this.lastStats = msg.stats;
          this.handlers.onFrame?.(msg.buf, msg.w, msg.h, msg.stats);
          break;
        case 'stats':
          this.lastStats = msg.stats;
          this.handlers.onStats?.(msg.stats);
          break;
        case 'audio':
          this.handlers.onAudio?.(msg.samples);
          break;
        case 'netTx':
          this.handlers.onNetTx?.(msg.frame);
          break;
      }
    };
  }

  rpc(cmd, payload = {}, transfer = []) {
    const id = this.nextId++;
    return new Promise((resolve, reject) => {
      this.pending.set(id, { resolve, reject });
      this.worker.postMessage({ rpc: id, cmd, payload }, transfer);
    });
  }

  async init() {
    const info = await this.rpc('init');
    this.sampleRate = info.sampleRate;
    this.hddBlankSize = info.hddBlankSize;
    this.scsiBlankSize = info.scsiBlankSize;
    return info;
  }

  recycle(buf) {
    this.worker.postMessage({ type: 'recycle', buf }, [buf]);
  }

  // Synchronous-style input methods matching wasm export names so input.js / mouse.js work unchanged.
  x68k_key(code, down) { this.worker.postMessage({ type: 'key', code, down }); }
  x68k_joystick(port, bits) { this.worker.postMessage({ type: 'joystick', port, bits }); }
  x68k_mouse_move(dx, dy) { this.worker.postMessage({ type: 'mouseMove', dx, dy }); }
  x68k_mouse_buttons(bits) { this.worker.postMessage({ type: 'mouseButtons', bits }); }

  setFast(on) { this.worker.postMessage({ type: 'setFast', on: !!on }); }
  setFastLoad(on) { this.worker.postMessage({ type: 'setFastLoad', on: !!on }); }
  setAudio(on) { this.worker.postMessage({ type: 'setAudio', on: !!on }); }
  setPaused(on) { this.worker.postMessage({ type: 'setPaused', on: !!on }); }
  setInputBusy(busy) { this.worker.postMessage({ type: 'setInputBusy', busy: !!busy }); }
  netRx(frame) { this.worker.postMessage({ type: 'netRx', frame }, [frame.buffer]); }

  diskSupported(bytes) { return this.rpc('diskSupported', { bytes }); }
  hddSupported(len) { return this.rpc('hddSupported', { len }); }
  scsiSupported(len) { return this.rpc('scsiSupported', { len }); }
  blankDisk() { return this.rpc('blankDisk'); }
  start(cfg) { return this.rpc('start', cfg); }
  reset() { return this.rpc('reset'); }
  insertDisk(d, bytes, wait = false) { return this.rpc('insertDisk', { d, bytes, wait }); }
  ejectDisk(d) { return this.rpc('ejectDisk', { d }); }
  exportDisk(d, clear = false) { return this.rpc('exportDisk', { d, clear }); }
  flush() { return this.rpc('flush'); }
  saveState() { return this.rpc('saveState'); }
  loadState(core) { return this.rpc('loadState', { core }); }
  setFont(bytes) { return this.rpc('setFont', { bytes }); }
}
