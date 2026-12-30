// Plays interleaved stereo i16 chunks sent from the main thread.
const TARGET = 0.07; // seconds of audio kept in reserve
const LIMIT = 0.25;

class Player extends AudioWorkletProcessor {
  constructor({ processorOptions: { rate } }) {
    super();
    this.rate = rate;
    this.size = Math.ceil(rate);
    this.buf = [new Float32Array(this.size), new Float32Array(this.size)];
    this.step = rate / sampleRate;
    this.port.onmessage = ({ data }) => (data === 'clear' ? this.clear() : this.push(data));
    this.clear();
  }

  clear() {
    this.read = this.write = this.count = 0;
    this.frac = 0;
    this.fill = TARGET * this.rate;
    this.playing = false;
  }

  push(data) {
    const n = data.length >> 1;
    if (this.count + n > LIMIT * this.rate) {
      const drop = Math.min(this.count, Math.ceil(this.count + n - TARGET * this.rate));
      this.read = (this.read + drop) % this.size;
      this.count -= drop;
      this.fill = TARGET * this.rate;
    }
    for (let i = 0; i < n && this.count < this.size; i++) {
      this.buf[0][this.write] = data[2 * i] / 32768;
      this.buf[1][this.write] = data[2 * i + 1] / 32768;
      this.write = (this.write + 1) % this.size;
      this.count++;
    }
  }

  process(_, outputs) {
    const [l, r] = outputs[0];
    const target = TARGET * this.rate;
    if (!this.playing && this.count >= target) this.playing = true;
    if (this.playing) {
      // Nudge the speed to absorb drift between the display and audio clocks.
      this.fill += (this.count - this.fill) * 0.01;
      const step = this.step * (1 + Math.max(-0.005, Math.min(0.005, ((this.fill - target) / target) * 0.01)));
      const [bl, br] = this.buf;
      for (let i = 0; i < l.length; i++) {
        if (this.count < 2) {
          this.playing = false;
          break;
        }
        const a = this.read, b = (a + 1) % this.size;
        l[i] = bl[a] + (bl[b] - bl[a]) * this.frac;
        r[i] = br[a] + (br[b] - br[a]) * this.frac;
        this.frac += step;
        while (this.frac >= 1 && this.count > 0) {
          this.frac -= 1;
          this.read = (this.read + 1) % this.size;
          this.count--;
        }
      }
    }
    return true;
  }
}

registerProcessor('x68k-player', Player);
