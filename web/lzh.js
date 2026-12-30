// LZH archive extraction (-lh0-, -lh5-, -lh6-, -lh7-), the format in which
// the freely released X68000 system software is distributed.

const METHODS = { '-lh4-': 14, '-lh5-': 14, '-lh6-': 16, '-lh7-': 17 };
const NC = 510, NT = 19;

const ascii = (b, at, n) => String.fromCharCode(...b.subarray(at, at + n));
export const isLzh = (b) => b.length > 22 && /^-l(h[0-7d]|zs|z[45])-$/.test(ascii(b, 2, 5));

const CRC = Uint16Array.from({ length: 256 }, (_, i) => {
  let c = i;
  for (let k = 0; k < 8; k++) c = c & 1 ? (c >>> 1) ^ 0xa001 : c >>> 1;
  return c;
});
function crc16(b) {
  let c = 0;
  for (let i = 0; i < b.length; i++) c = (c >>> 8) ^ CRC[(c ^ b[i]) & 0xff];
  return c;
}

/** Lists the entries of an archive. `name` and `dir` are raw bytes. */
export function lzhEntries(b) {
  const v = new DataView(b.buffer, b.byteOffset, b.byteLength);
  const u16 = (at) => v.getUint16(at, true), u32 = (at) => v.getUint32(at, true);
  const out = [];
  let at = 0;
  while (at + 22 <= b.length && b[at] !== 0) {
    const method = ascii(b, at + 2, 5);
    if (!/^-l..-$/.test(method)) break;
    let packed = u32(at + 7);
    const size = u32(at + 11), level = b[at + 20];
    let name = new Uint8Array(0), dir = new Uint8Array(0), crc, data;
    const extended = (p) => {
      for (let n = u16(p); n; n = u16(p)) {
        if (n < 3) throw new Error('bad header');
        const body = b.subarray(p + 3, p + n);
        if (b[p + 2] === 1) name = body;
        if (b[p + 2] === 2) dir = body.map((c) => (c === 0xff ? 0x2f : c));
        p += n;
      }
      return p + 2;
    };
    if (level <= 1) {
      const len = b[at + 21];
      name = b.subarray(at + 22, at + 22 + len);
      crc = u16(at + 22 + len);
      data = at + 2 + b[at];
      if (level === 1) {
        const end = extended(data - 2);
        packed -= end - data;
        data = end;
      }
    } else if (level === 2) {
      crc = u16(at + 21);
      extended(at + 24);
      data = at + u16(at);
    } else break;
    if (packed < 0 || data + packed > b.length) throw new Error('truncated');
    if (method !== '-lhd-') out.push({ method, name, dir, size, crc, data: b.subarray(data, data + packed) });
    at = data + packed;
  }
  return out;
}

/** Returns the contents of an entry, or null for an unsupported method. */
export function lzhExtract({ method, size, crc, data }) {
  let out;
  if (method === '-lh0-' || method === '-lz4-') out = data.slice(0, size);
  else if (METHODS[method]) out = inflate(data, size, METHODS[method]);
  else return null;
  if (out.length !== size || crc16(out) !== crc) throw new Error('checksum');
  return out;
}

function inflate(src, size, np) {
  let pos = 0, acc = 0, have = 0;
  const fill = () => {
    while (have <= 16) {
      if (pos > src.length + 8) throw new Error('truncated');
      acc = ((acc << 8) | (src[pos++] ?? 0)) & 0xffffff;
      have += 8;
    }
  };
  const bits = (n) => {
    if (!n) return 0;
    fill();
    have -= n;
    return (acc >>> have) & ((1 << n) - 1);
  };

  // Canonical Huffman decoder: codes are assigned by length, then symbol.
  const table = (lens) => {
    const count = new Uint16Array(17), start = new Uint16Array(18), first = new Uint32Array(18);
    for (const l of lens) if (l) count[l]++;
    let code = 0, idx = 0;
    for (let l = 1; l <= 16; l++) {
      first[l] = code;
      start[l] = idx;
      code = (code + count[l]) << 1;
      idx += count[l];
      if (code > 1 << (l + 1)) throw new Error('bad table');
    }
    const next = start.slice(), syms = new Uint16Array(idx);
    lens.forEach((l, s) => { if (l) syms[next[l]++] = s; });
    return () => {
      fill();
      let c = 0;
      for (let l = 1; l <= 16; l++) {
        c = (c << 1) | ((acc >>> --have) & 1);
        const i = c - first[l];
        if (i >= 0 && i < count[l]) return syms[start[l] + i];
      }
      throw new Error('bad code');
    };
  };
  const constant = (s) => () => s;

  const small = (n, width, gap) => {
    const used = bits(width);
    if (!used) return constant(bits(width));
    if (used > n) throw new Error('bad table');
    const lens = new Uint8Array(n);
    for (let i = 0; i < used;) {
      let c = bits(3);
      if (c === 7) while (bits(1)) if (++c > 16) throw new Error('bad table');
      lens[i++] = c;
      if (i === gap) i += bits(2);
    }
    return table(lens);
  };
  const large = (t) => {
    const used = bits(9);
    if (!used) return constant(bits(9));
    if (used > NC) throw new Error('bad table');
    const lens = new Uint8Array(NC);
    for (let i = 0; i < used;) {
      const c = t();
      if (c === 0) i++;
      else if (c === 1) i += bits(4) + 3;
      else if (c === 2) i += bits(9) + 20;
      else lens[i++] = c - 2;
    }
    return table(lens);
  };

  const out = new Uint8Array(size);
  let o = 0, left = 0, chars, dists;
  while (o < size) {
    if (!left) {
      left = bits(16);
      if (!left) throw new Error('empty block');
      chars = large(small(NT, 5, 3));
      dists = small(np, np < 16 ? 4 : 5, -1);
    }
    left--;
    const c = chars();
    if (c < 256) { out[o++] = c; continue; }
    let d = dists();
    if (d > 1) d = (1 << (d - 1)) + bits(d - 1);
    for (let n = c - 253; n > 0 && o < size; n--, o++) out[o] = o > d ? out[o - d - 1] : 0x20;
  }
  return out;
}
