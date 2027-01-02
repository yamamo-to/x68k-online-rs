// Verifies direct-booting the bundled NetBSD/x68k 10.2 GENERIC kernel with its X11 SCSI disk.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import zlib from 'node:zlib';
import { unpack, ROM_EXT } from '../web/files.js';

const bundle = new URL('../bundle/', import.meta.url);
const readBundle = (f) => new Uint8Array(fs.readFileSync(new URL(f, bundle)));

test('bundled NetBSD/x68k 10.2 GENERIC kernel mounts its X11 SCSI root on the WASM emulator', async (t) => {
  const wasmPath = new URL('../web/x68k.wasm', import.meta.url);
  if (!fs.existsSync(wasmPath)) {
    t.skip('web/x68k.wasm not built');
    return;
  }
  const [ipl] = await unpack(readBundle('sharp/X68BIOSE.LZH'), ROM_EXT);
  const cg = new Uint8Array(zlib.gunzipSync(readBundle('fonts/shinonome.gz')));
  const elf = new Uint8Array(zlib.gunzipSync(readBundle('netbsd/netbsd-GENERIC.gz')));
  const hds = new Uint8Array(zlib.gunzipSync(readBundle('netbsd/netbsd-x11.hds.gz')));

  const { instance } = await WebAssembly.instantiate(fs.readFileSync(wasmPath), {});
  const x = instance.exports;
  const stage = (b) => {
    const p = x.x68k_alloc(b.length);
    new Uint8Array(x.memory.buffer, p, b.length).set(b);
  };
  stage(ipl.bytes); x.x68k_load_rom(0);
  stage(cg); x.x68k_load_rom(1);
  assert.equal(x.x68k_create(Date.now() / 1000), 0);
  stage(hds);
  assert.equal(x.x68k_attach_scsi_id(0), 1);
  stage(elf);
  assert.equal(x.x68k_boot_kernel(0xa1100204, 0), 1);
  x.x68k_set_audio(0);
  x.x68k_set_render(0);
  let mounted = false;
  for (let i = 0; i < 1000; i++) {
    x.x68k_run_frame();
    if ((i + 1) % 50 === 0 && Buffer.from(x.memory.buffer).includes('root on sd0c')) {
      mounted = true;
      break;
    }
  }
  // Run past root mount into /sbin/init demand-paging to catch MMU fetch faults.
  for (let i = 0; i < 200; i++) x.x68k_run_frame();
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

  // Confirm root on sd0c (ffs) and both floppy drives appeared in kernel dmesg.
  const mem = Buffer.from(x.memory.buffer);
  assert.ok(mounted || mem.includes('root on sd0c'), 'expected root on sd0c in dmesg');
  assert.ok(mem.includes('fd0 at fdc0 drive 0'), 'expected fd0 at fdc0 drive 0 in dmesg');
  assert.ok(mem.includes('fd1 at fdc0 drive 1'), 'expected fd1 at fdc0 drive 1 in dmesg');
  assert.ok(!/Stray interrupt: \d+/.test(mem.toString('latin1')), 'unexpected stray interrupt in dmesg');
});
