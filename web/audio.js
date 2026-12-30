// Browser audio output. Falls back to a ScriptProcessor where AudioWorklet
// is unavailable, such as on plain HTTP pages.

export class AudioOut {
  constructor(rate) {
    this.rate = rate;
    this.volume = 1;
    this.ready = false;
    this.ctx = null;
  }

  /** Must be called from a user gesture. */
  async open() {
    if (this.ctx) return this.ctx.resume();
    const ctx = (this.ctx = new AudioContext({ latencyHint: 'interactive' }));
    ctx.resume().catch(() => {});
    this.gain = ctx.createGain();
    this.gain.connect(ctx.destination);
    this.setVolume(this.volume);
    if (ctx.audioWorklet) {
      await ctx.audioWorklet.addModule(new URL('./audio-worklet.js', import.meta.url));
      const node = new AudioWorkletNode(ctx, 'x68k-player', { numberOfInputs: 0, outputChannelCount: [2], processorOptions: { rate: this.rate } });
      node.connect(this.gain);
      this.send = (data) => node.port.postMessage(data, [data.buffer]);
      this.clear = () => node.port.postMessage('clear');
    } else {
      this.openFallback(ctx);
    }
    this.ready = true;
  }

  openFallback(ctx) {
    const size = this.rate;
    const buf = [new Float32Array(size), new Float32Array(size)];
    let read = 0, write = 0, count = 0, frac = 0, playing = false;
    const node = ctx.createScriptProcessor(2048, 0, 2);
    node.onaudioprocess = (e) => {
      const l = e.outputBuffer.getChannelData(0), r = e.outputBuffer.getChannelData(1);
      l.fill(0); r.fill(0);
      if (count >= this.rate * 0.1) playing = true;
      for (let i = 0; playing && i < l.length; i++) {
        if (count < 2) { playing = false; break; }
        l[i] = buf[0][read]; r[i] = buf[1][read];
        for (frac += this.rate / ctx.sampleRate; frac >= 1 && count > 0; frac--) {
          read = (read + 1) % size; count--;
        }
      }
    };
    node.connect(this.gain);
    this.clear = () => { read = write = count = frac = 0; playing = false; };
    this.send = (data) => {
      if (count + data.length / 2 > this.rate * 0.3) this.clear();
      for (let i = 0; i < data.length && count < size; i += 2) {
        buf[0][write] = data[i] / 32768; buf[1][write] = data[i + 1] / 32768;
        write = (write + 1) % size; count++;
      }
    };
  }

  get active() {
    return this.ready && this.ctx.state === 'running';
  }

  resume() {
    if (this.ctx && this.ctx.state !== 'running') this.ctx.resume().catch(() => {});
  }

  setVolume(v) {
    this.volume = v;
    if (this.gain) this.gain.gain.setTargetAtTime(v * v, this.ctx.currentTime, 0.01);
  }

  push(data) {
    if (this.active) this.send(data);
  }

  flush() {
    if (this.ready) this.clear();
  }
}
