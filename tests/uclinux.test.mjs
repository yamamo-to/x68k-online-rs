// Verifies building and booting the bundled uClinux (linux-x68k) SASI HDD on the WASM emulator.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import zlib from 'node:zlib';
import { unpack, DISK_EXT, ROM_EXT } from '../web/files.js';
import { buildLinuxHdd, SASI_20MB } from '../web/sasi-build.js';

const bundle = new URL('../bundle/', import.meta.url);
const readBundle = (f) => new Uint8Array(fs.readFileSync(new URL(f, bundle)));

test('bundled uClinux SASI HDD builds and boots Linux kernel on the WASM emulator', async (t) => {
  const wasmPath = new URL('../web/x68k.wasm', import.meta.url);
  if (!fs.existsSync(wasmPath)) {
    t.skip('web/x68k.wasm not built');
    return;
  }
  const [ipl] = await unpack(readBundle('sharp/X68BIOSE.LZH'), ROM_EXT);
  const [humn] = await unpack(readBundle('sharp/HUMN302I.LZH'), DISK_EXT);
  const linuxFiles = (await unpack(readBundle('linux/linux-x68k-20260906.zip'), /\.(x|sys|img)$/i, 16 << 20)).filter((f) => f.bytes);
  assert.equal(linuxFiles.length, 3);
  const hdf = buildLinuxHdd(humn.bytes, linuxFiles);
  assert.equal(hdf.length, SASI_20MB);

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
  x.x68k_set_ram_mb(12);
  x.x68k_set_clock_mhz(16);
  assert.equal(x.x68k_cpu_kind(), 68000);
  assert.equal(x.x68k_clock_mhz(), 16);
  assert.equal(x.x68k_ram_mb(), 12);
  stage(hdf);
  assert.equal(x.x68k_attach_hdd(), 1);
  x.x68k_set_audio(0);
  x.x68k_set_render(0);
  for (let i = 0; i < 1199; i++) x.x68k_run_frame();
  x.x68k_set_render(1);
  x.x68k_run_frame();

  const w = x.x68k_width(), h = x.x68k_height();
  assert.deepEqual([w, h], [768, 512]);
  const fb = new Uint8Array(x.memory.buffer, x.x68k_framebuffer(), w * h * 4);
  let lit = 0;
  for (let i = 0; i < fb.length; i += 4) {
    if (fb[i] > 128 && fb[i + 1] > 128 && fb[i + 2] > 128) lit++;
  }
  assert.ok(lit > 3000, `expected uClinux console text on screen, got ${lit} lit pixels`);
});
