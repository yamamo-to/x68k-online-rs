// WebSocket raw Ethernet bridge for Neptune-X (NE2000 / ne0).
// Active only when config.netWs is set (e.g. private LAN server with TAP bridge).

const MAC_KEY = 'x68k-rs-mac';

export function localMac() {
  const saved = localStorage.getItem(MAC_KEY);
  if (saved && /^([0-9a-f]{2}:){5}[0-9a-f]{2}$/i.test(saved)) {
    return saved.split(':').map((b) => parseInt(b, 16));
  }
  const rnd = new Uint8Array(3);
  crypto.getRandomValues(rnd);
  // Locally administered unicast MAC: 02:68:00:xx:xx:xx
  const mac = [0x02, 0x68, 0x00, rnd[0], rnd[1], rnd[2]];
  localStorage.setItem(MAC_KEY, mac.map((b) => b.toString(16).padStart(2, '0')).join(':'));
  return mac;
}

function wsUrl(path) {
  if (!path) return '';
  if (/^wss?:\/\//i.test(path)) return path;
  const u = new URL(path, location.href);
  u.protocol = u.protocol === 'https:' ? 'wss:' : 'ws:';
  return u.href;
}

export class NetBridge {
  constructor(url, onRx = null) {
    this.url = wsUrl(url);
    this.onRx = onRx;
    this.ws = null;
    this.connected = false;
    this.active = false;
    this.timer = 0;
    this.activityAt = 0;
  }

  get configured() {
    return !!this.url;
  }

  start() {
    if (!this.url) return;
    this.active = true;
    this.connect();
  }

  stop() {
    this.active = false;
    clearTimeout(this.timer);
    this.timer = 0;
    if (this.ws) {
      const ws = this.ws;
      this.ws = null;
      ws.onclose = null;
      ws.close();
    }
    this.connected = false;
  }

  connect() {
    if (!this.active || !this.url || this.ws) return;
    try {
      const ws = new WebSocket(this.url);
      ws.binaryType = 'arraybuffer';
      ws.onopen = () => { this.connected = true; };
      ws.onmessage = (ev) => {
        if (ev.data instanceof ArrayBuffer) {
          const frame = new Uint8Array(ev.data);
          if (frame.length >= 14 && frame.length <= 1536) {
            this.activityAt = performance.now() + 180;
            this.onRx?.(frame);
          }
        }
      };
      ws.onerror = () => {};
      ws.onclose = () => {
        this.ws = null;
        this.connected = false;
        if (this.active) {
          clearTimeout(this.timer);
          this.timer = setTimeout(() => this.connect(), 2500);
        }
      };
      this.ws = ws;
    } catch {
      this.connected = false;
    }
  }

  /** Sends an outbound Ethernet frame from the emulator over the WebSocket. */
  sendTx(frame) {
    if (!this.active || !this.ws || this.ws.readyState !== WebSocket.OPEN) return;
    this.ws.send(frame);
    this.activityAt = performance.now() + 180;
  }
}
