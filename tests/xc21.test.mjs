// Verifies building and compiling HELLO.C on the bundled C Compiler PRO-68K 2.1 (XC) SASI HDD.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import zlib from 'node:zlib';
import { unpack, DISK_EXT, ROM_EXT } from '../web/files.js';
import { buildXcHdd, SASI_20MB } from '../web/sasi-build.js';

const bundle = new URL('../bundle/', import.meta.url);
const readBundle = (f) => new Uint8Array(fs.readFileSync(new URL(f, bundle)));

test('bundled C Compiler PRO-68K 2.1 (XC) HDD boots and compiles HELLO.C on WASM', async (t) => {
  const wasmPath = new URL('../web/x68k.wasm', import.meta.url);
  if (!fs.existsSync(wasmPath)) {
    t.skip('web/x68k.wasm not built');
    return;
  }
  const floppies = [];
  for (const f of ['sharp/XC2101I.LZH', 'sharp/XC2102I.LZH', 'sharp/XC2103I.LZH']) {
    const [d] = await unpack(readBundle(f), DISK_EXT);
    floppies.push(d.bytes);
  }
  const hdf = buildXcHdd(floppies);
  assert.equal(hdf.length, SASI_20MB);

  const [ipl] = await unpack(readBundle('sharp/X68BIOSE.LZH'), ROM_EXT);
  const cg = new Uint8Array(zlib.gunzipSync(readBundle('fonts/shinonome.gz')));
  const { instance } = await WebAssembly.instantiate(fs.readFileSync(wasmPath), {});
  const x = instance.exports;
  const stage = (b) => {
    const p = x.x68k_alloc(b.length);
    new Uint8Array(x.memory.buffer, p, b.length).set(b);
  };
  stage(ipl.bytes); x.x68k_load_rom(0);
  stage(cg); x.x68k_load_rom(1);
  assert.equal(x.x68k_create(Date.now() / 1000), 0);
  stage(hdf);
  assert.equal(x.x68k_attach_hdd(), 1);
  x.x68k_set_audio(0);
  x.x68k_set_render(0);

  const rows = [
    [0x02, '1234567890-'],
    [0x11, 'qwertyuiop'],
    [0x1e, 'asdfghjkl;:'],
    [0x2a, 'zxcvbnm,./'],
    [0x35, ' '],
    [0x1d, '\n'],
  ];
  const type = (s) => {
    for (const ch of s) {
      for (const [b, r] of rows) {
        const idx = r.indexOf(ch);
        if (idx >= 0) {
          x.x68k_key(b + idx, 1); for (let i = 0; i < 3; i++) x.x68k_run_frame();
          x.x68k_key(b + idx, 0); for (let i = 0; i < 3; i++) x.x68k_run_frame();
        }
      }
    }
  };
  for (let i = 0; i < 550; i++) x.x68k_run_frame();
  type('cc hello.c\n');
  for (let i = 0; i < 1000; i++) x.x68k_run_frame();
  type('hello\n');
  for (let i = 0; i < 119; i++) x.x68k_run_frame();
  x.x68k_set_render(1);
  x.x68k_run_frame();

  const w = x.x68k_width(), h = x.x68k_height();
  assert.deepEqual([w, h], [768, 512]);
  const fb = new Uint8Array(x.memory.buffer, x.x68k_framebuffer(), w * h * 4);
  let lit = 0;
  for (let i = 0; i < fb.length; i += 4) {
    if (fb[i] > 128 && fb[i + 1] > 128 && fb[i + 2] > 128) lit++;
  }
  assert.ok(lit > 2000, `expected XC compiler + hello output, got ${lit} lit pixels`);
});
