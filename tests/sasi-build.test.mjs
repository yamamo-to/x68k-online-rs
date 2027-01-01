// Checks building a bootable SASI HDF image from the bundled SX-Window 3.1 disks.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import zlib from 'node:zlib';
import { unpack, DISK_EXT, ROM_EXT } from '../web/files.js';
import { buildSxWindowHdd, SASI_20MB } from '../web/sasi-build.js';

const bundle = new URL('../bundle/', import.meta.url);
const readBundle = (f) => new Uint8Array(fs.readFileSync(new URL(f, bundle)));
const sxDisks = ['sharp/SXWN311I.LZH', 'sharp/SXWN312I.LZH', 'sharp/SXWN313I.LZH', 'sharp/SXWN315I.LZH', 'sharp/SXWN316I.LZH'];

async function loadSxFloppies() {
  const out = [];
  for (const f of sxDisks) {
    const [disk] = await unpack(readBundle(f), DISK_EXT);
    out.push(disk.bytes);
  }
  return out;
}

test('builds a valid 20 MB Human68k SASI HDF from SX-Window 3.1 disks', async () => {
  const hdd = buildSxWindowHdd(await loadSxFloppies());
  assert.equal(hdd.length, SASI_20MB);
  assert.equal(hdd[0], 0x60);
  // X68K partition table at 0x0400 (256B block units).
  assert.equal(Buffer.from(hdd.subarray(0x400, 0x404)).toString('ascii'), 'X68K');
  assert.equal(Buffer.from(hdd.subarray(0x410, 0x418)).toString('ascii'), 'Human68k');
  const dv = new DataView(hdd.buffer, hdd.byteOffset, hdd.byteLength);
  const startBlock = dv.getUint32(0x418) & 0xffffff;
  const partOff = startBlock * 256;
  assert.equal(hdd[partOff], 0x60);
  // Big-endian Human68k BPB at +0x12.
  assert.equal(dv.getUint16(partOff + 0x12), 1024);
  assert.equal(hdd[partOff + 0x14], 1);
  assert.equal(hdd[partOff + 0x15], 2);
  assert.equal(hdd[partOff + 0x1c], 0xf8);
  const spf = hdd[partOff + 0x1d];
  assert.ok(spf >= 20);
  // Big-endian FAT16 header.
  const fat1 = partOff + 1024;
  assert.deepEqual([...hdd.subarray(fat1, fat1 + 4)], [0xf8, 0xff, 0xff, 0xff]);
  // Root directory includes HUMAN.SYS, COMMAND.X, CONFIG.SYS, dictionary, and apps.
  const rootOff = fat1 + 2 * spf * 1024;
  const names = [];
  for (let i = 0; i < 512; i++) {
    const e = hdd.subarray(rootOff + i * 32, rootOff + (i + 1) * 32);
    if (e[0] === 0) break;
    names.push(Buffer.from(e.subarray(0, 11)).toString('latin1'));
  }
  for (const want of ['HUMAN   SYS', 'COMMAND X  ', 'CONFIG  SYS', 'X68K    DIC', 'SHELL      ', 'FONT       ']) {
    assert.ok(names.includes(want), `missing ${want}`);
  }
  // CONFIG.SYS points ASK68K to A:\X68K.DIC.
  const cfgIdx = names.indexOf('CONFIG  SYS');
  const cfgEntry = hdd.subarray(rootOff + cfgIdx * 32, rootOff + (cfgIdx + 1) * 32);
  const cfgClus = cfgEntry[26] | (cfgEntry[27] << 8);
  const cfgSize = cfgEntry[28] | (cfgEntry[29] << 8) | (cfgEntry[30] << 16) | (cfgEntry[31] << 24);
  const dataOff = rootOff + 512 * 32;
  const cfgText = Buffer.from(hdd.subarray(dataOff + (cfgClus - 2) * 1024, dataOff + (cfgClus - 2) * 1024 + cfgSize)).toString('latin1');
  assert.match(cfgText, /\/DA:\\X68K\.DIC/);
});

test('built SX-Window HDF boots to the GUI desktop on the WASM emulator', async (t) => {
  const wasmPath = new URL('../web/x68k.wasm', import.meta.url);
  if (!fs.existsSync(wasmPath)) {
    t.skip('web/x68k.wasm not built');
    return;
  }
  const [ipl] = await unpack(readBundle('sharp/X68BIOSE.LZH'), ROM_EXT);
  const cg = new Uint8Array(zlib.gunzipSync(readBundle('fonts/shinonome.gz')));
  const hdd = buildSxWindowHdd(await loadSxFloppies());

  const { instance } = await WebAssembly.instantiate(fs.readFileSync(wasmPath), {});
  const x = instance.exports;
  const stage = (b) => {
    const p = x.x68k_alloc(b.length);
    new Uint8Array(x.memory.buffer, p, b.length).set(b);
  };
  stage(ipl.bytes); x.x68k_load_rom(0);
  stage(cg); x.x68k_load_rom(1);
  x.x68k_create(Date.now());
  stage(hdd);
  assert.equal(x.x68k_attach_hdd_slot(0), 1);
  x.x68k_reset();
  x.x68k_set_fast_load(1);
  x.x68k_set_audio(0);
  x.x68k_set_render(0);
  for (let i = 0; i < 899; i++) x.x68k_run_frame();
  x.x68k_set_render(1);
  x.x68k_run_frame();

  const w = x.x68k_width(), h = x.x68k_height();
  assert.deepEqual([w, h], [768, 512]);
  const fb = new Uint8Array(x.memory.buffer, x.x68k_framebuffer(), w * h * 4);
  const colors = new Set();
  for (let i = 0; i < fb.length; i += 4) {
    colors.add((fb[i] << 16) | (fb[i + 1] << 8) | fb[i + 2]);
    if (colors.size >= 5) break;
  }
  assert.ok(colors.size >= 5, `expected SX-Window GUI colors, got ${colors.size}`);
});
