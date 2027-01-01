// Verifies direct-booting the bundled NetBSD/x68k 10.2 kernel on the WASM emulator.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import zlib from 'node:zlib';
import { unpack, ROM_EXT } from '../web/files.js';

const bundle = new URL('../bundle/', import.meta.url);
const readBundle = (f) => new Uint8Array(fs.readFileSync(new URL(f, bundle)));

test('bundled NetBSD/x68k 10.2 kernel boots to console on the WASM emulator', async (t) => {
  const wasmPath = new URL('../web/x68k.wasm', import.meta.url);
  if (!fs.existsSync(wasmPath)) {
    t.skip('web/x68k.wasm not built');
    return;
  }
  const [ipl] = await unpack(readBundle('sharp/X68BIOSE.LZH'), ROM_EXT);
  const cg = new Uint8Array(zlib.gunzipSync(readBundle('fonts/shinonome.gz')));
  const elf = new Uint8Array(zlib.gunzipSync(readBundle('netbsd/netbsd-INSTALL.gz')));

  const { instance } = await WebAssembly.instantiate(fs.readFileSync(wasmPath), {});
  const x = instance.exports;
  const stage = (b) => {
    const p = x.x68k_alloc(b.length);
    new Uint8Array(x.memory.buffer, p, b.length).set(b);
  };
  stage(ipl.bytes); x.x68k_load_rom(0);
  stage(cg); x.x68k_load_rom(1);
  assert.equal(x.x68k_create(Date.now() / 1000), 0);
  stage(elf);
  assert.equal(x.x68k_boot_kernel(), 1);
  x.x68k_set_audio(0);
  x.x68k_set_render(0);
  for (let i = 0; i < 899; i++) x.x68k_run_frame();
  x.x68k_set_render(1);
  x.x68k_run_frame();

  const w = x.x68k_width(), h = x.x68k_height();
  assert.deepEqual([w, h], [768, 512]);
  const fb = new Uint8Array(x.memory.buffer, x.x68k_framebuffer(), w * h * 4);
  let lit = 0;
  for (let i = 0; i < fb.length; i += 4) {
    if (fb[i] > 128 || fb[i + 1] > 128 || fb[i + 2] > 128) lit++;
  }
  assert.ok(lit > 5000, `expected NetBSD console text, got ${lit} lit pixels`);
});
