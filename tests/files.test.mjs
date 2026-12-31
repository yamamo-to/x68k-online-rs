// Archive loading, using archives assembled here.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import zlib from 'node:zlib';
import { CHUNK, splitChanges, joinChanges } from '../web/hdd.js';
import { DISK_EXT, ANY_DISK_EXT, ROM_EXT, isArchive, unpack, gzip, gunzip } from '../web/files.js';

function crc16(b) {
  let c = 0;
  for (const v of b) {
    c ^= v;
    for (let i = 0; i < 8; i++) c = c & 1 ? (c >>> 1) ^ 0xa001 : c >>> 1;
  }
  return c;
}

function lzh(level, method, name, data, packed = data, dir = '') {
  const ext = (type, body) => {
    const b = Buffer.alloc(3 + body.length);
    b.writeUInt16LE(b.length, 0);
    b[2] = type;
    b.set(body, 3);
    return b;
  };
  const end = Buffer.alloc(2);
  let head;
  if (level === 2) {
    const exts = Buffer.concat([ext(1, Buffer.from(name)), ...(dir ? [ext(2, Buffer.from(dir.replaceAll('/', '\xff'), 'latin1'))] : []), end]);
    head = Buffer.alloc(24 + exts.length);
    head.writeUInt16LE(head.length, 0);
    head.writeUInt16LE(crc16(data), 21);
    head[23] = 0x4d;
    exts.copy(head, 24);
  } else {
    head = Buffer.alloc(24 + name.length + (level === 1 ? 3 : 0));
    head[0] = head.length - 2;
    head[21] = name.length;
    head.write(name, 22);
    head.writeUInt16LE(crc16(data), 22 + name.length);
  }
  head.write(method, 2);
  head.writeUInt32LE(packed.length, 7);
  head.writeUInt32LE(data.length, 11);
  head[20] = level;
  return Buffer.concat([head, packed]);
}
const archive = (...entries) => new Uint8Array(Buffer.concat([...entries, Buffer.alloc(1)]));

function bitWriter() {
  const bits = [];
  return {
    put(n, v) { for (let i = n - 1; i >= 0; i--) bits.push((v >>> i) & 1); },
    bytes() {
      const out = Buffer.alloc(Math.ceil(bits.length / 8));
      bits.forEach((b, i) => { out[i >> 3] |= b << (7 - (i & 7)); });
      return out;
    },
  };
}

// A compressed stream of 1 + 3 * copies bytes of 'A': one literal, then
// three-byte copies of the previous byte. Both Huffman tables are explicit.
function lh(copies, width) {
  const w = bitWriter();
  w.put(16, 1 + copies);
  // Small table: symbols 1 (skip) and 3 (length 1), one bit each.
  w.put(5, 4);
  w.put(3, 0); w.put(3, 1); w.put(3, 0); w.put(2, 0); w.put(3, 1);
  // Character table: 'A' and 0x100 (copy three bytes), one bit each.
  w.put(9, 0x101);
  for (let i = 0; i <= 0x100;) {
    if (i === 0x41 || i === 0x100) { w.put(1, 1); i++; continue; }
    const n = Math.min(18, (i < 0x41 ? 0x41 : 0x100) - i);
    w.put(1, 0); w.put(4, n - 3); i += n;
  }
  // Distance table: only distance 0.
  w.put(width, 0); w.put(width, 0);
  w.put(1, 0);
  for (let i = 0; i < copies; i++) w.put(1, 1);
  return w.bytes();
}

function zip(files) {
  const parts = [], central = [];
  let at = 0;
  for (const [name, data] of files) {
    const packed = zlib.deflateRawSync(data), n = Buffer.from(name);
    const local = Buffer.alloc(30), dir = Buffer.alloc(46);
    local.writeUInt32LE(0x04034b50, 0); local.writeUInt16LE(8, 8); local.writeUInt16LE(n.length, 26);
    dir.writeUInt32LE(0x02014b50, 0); dir.writeUInt16LE(8, 10);
    dir.writeUInt32LE(packed.length, 20); dir.writeUInt32LE(data.length, 24);
    dir.writeUInt16LE(n.length, 28); dir.writeUInt32LE(at, 42);
    parts.push(local, n, packed);
    central.push(dir, n);
    at += 30 + n.length + packed.length;
  }
  const c = Buffer.concat(central), end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50, 0); end.writeUInt16LE(files.length, 10);
  end.writeUInt32LE(c.length, 12); end.writeUInt32LE(at, 16);
  return new Uint8Array(Buffer.concat([...parts, c, end]));
}

const plain = (list) => list.map((f) => [f.path, f.bytes && Buffer.from(f.bytes).toString('latin1')]);
const text = Buffer.from('hello');

test('stored LZH entries in every header level', async () => {
  for (const level of [0, 1, 2]) {
    const a = archive(lzh(level, '-lh0-', 'read.txt', text), lzh(level, '-lh0-', 'IPLROM.DAT', text));
    assert.ok(isArchive(a));
    assert.deepEqual(plain(await unpack(a, ROM_EXT)), [['IPLROM.DAT', 'hello']]);
  }
});

test('compressed LZH entries', async () => {
  const data = Buffer.alloc(301, 0x41);
  for (const [method, width] of [['-lh5-', 4], ['-lh6-', 5], ['-lh7-', 5]]) {
    const a = archive(lzh(2, method, 'a.xdf', data, lh(100, width), 'disks/'));
    assert.deepEqual(plain(await unpack(a, DISK_EXT)), [['disks/a.xdf', data.toString()]]);
  }
});

test('damaged and unsupported LZH entries', async () => {
  const bad = archive(lzh(2, '-lh0-', 'a.xdf', text));
  bad[bad.length - 2] ^= 1;
  await assert.rejects(unpack(bad, DISK_EXT));
  await assert.rejects(unpack(bad.subarray(0, bad.length - 3), DISK_EXT));
  assert.deepEqual(plain(await unpack(archive(lzh(0, '-lh1-', 'a.xdf', text)), DISK_EXT)), [['a.xdf', null]]);
});

test('ZIP entries', async () => {
  const a = zip([['data/CGROM_XEiJ.DAT', text], ['__MACOSX/._a.xdf', text], ['a.xdf', text], ['b.txt', text]]);
  assert.ok(isArchive(a));
  assert.deepEqual(plain(await unpack(a, ROM_EXT)), [['data/CGROM_XEiJ.DAT', 'hello']]);
  assert.deepEqual(plain(await unpack(a, DISK_EXT)), [['a.xdf', 'hello']]);
});

test('gzip round trip and size limit', async () => {
  const data = new Uint8Array(10000).fill(7), packed = await gzip(data);
  assert.deepEqual(await gunzip(packed), data);
  await assert.rejects(gunzip(packed, 100));
});

test('hard disk images may be larger than floppies', async () => {
  const big = Buffer.alloc(5 << 20);
  const a = zip([['a.hdf', big], ['b.xdf', big]]);
  const [h, f] = await unpack(a, ANY_DISK_EXT);
  assert.equal(h.bytes.length, big.length);
  assert.equal(f.bytes, null);
});

test('hard disk changes round trip', () => {
  const size = CHUNK * 2 + 256;
  const changes = [[0, new Uint8Array(CHUNK).fill(1)], [2, new Uint8Array(256).fill(2)]];
  assert.deepEqual(splitChanges(joinChanges(changes), size), changes);
  assert.deepEqual(splitChanges(joinChanges(changes).subarray(0, 100), size), []);
});
