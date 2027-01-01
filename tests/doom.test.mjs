import { test } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import zlib from 'node:zlib';
import { unpack, DISK_EXT, ROM_EXT } from '../web/files.js';
import { buildDoomScsi, patchFloppyAutoexec } from '../web/scsi-build.js';

const root = new URL('..', import.meta.url);
const read = (p) => new Uint8Array(fs.readFileSync(new URL(p, root)));

test('bundled Freedoom (x68D00M) builds SCSI HDD with ADPCM cache and boots on X68030 WASM', async (t) => {
  const [ipl] = await unpack(read('bundle/sharp/X68BIOS3.LZH'), ROM_EXT);
  const [human] = await unpack(read('bundle/sharp/HUMN302I.LZH'), DISK_EXT);
  const cgrom = new Uint8Array(zlib.gunzipSync(read('bundle/fonts/shinonome.gz')));
  const driver = read('bundle/doom/scsi_driver.bin');
  const exe = read('bundle/doom/doom.x');
  const wad = new Uint8Array(zlib.gunzipSync(read('bundle/doom/freedoom1.wad.gz')));

  const tBuild = performance.now();
  const hds = buildDoomScsi(driver, exe, wad);
  const buildMs = Math.round(performance.now() - tBuild);
  assert.equal(hds.length, 0xa800 * 1024);

  const floppy = patchFloppyAutoexec(human.bytes, 'ECHO OFF\r\nC:\r\nDOOM.X -iwad DOOM.WAD\r\n');

  const wasmPath = new URL('../web/x68k.wasm', import.meta.url);
  if (!fs.existsSync(wasmPath)) {
    t.skip('web/x68k.wasm not built');
    return;
  }
  const { instance } = await WebAssembly.instantiate(new Uint8Array(fs.readFileSync(wasmPath)), {});
  const x = instance.exports;
  const stage = (bytes) => {
    const ptr = x.x68k_alloc(bytes.length);
    new Uint8Array(x.memory.buffer, ptr, bytes.length).set(bytes);
  };

  stage(ipl.bytes); x.x68k_load_rom(0);
  stage(cgrom); x.x68k_load_rom(1);
  assert.equal(x.x68k_create(1700000000), 0);
  x.x68k_set_cpu_68030(1);
  assert.equal(x.x68k_cpu_kind(), 68030);
  assert.equal(x.x68k_clock_mhz(), 25);
  assert.equal(x.x68k_ram_mb(), 12);
  x.x68k_set_fast_load(1);

  stage(floppy); assert.equal(x.x68k_insert_disk(0), 1);
  stage(hds); assert.equal(x.x68k_attach_scsi_id(0), 1);

  // With pre-encoded DOOM_ADP.CAC, Freedoom should reach 512x256 title screen well within 2000 frames.
  let switchedAt = -1;
  for (let f = 0; f < 2000; f++) {
    x.x68k_set_render(f % 10 === 0 ? 1 : 0);
    x.x68k_run_frame();
    if (x.x68k_width() === 512 && x.x68k_height() === 256) {
      switchedAt = f;
      break;
    }
  }
  assert.ok(switchedAt >= 0, `Freedoom did not reach 512x256 title screen within 2000 frames (build=${buildMs}ms)`);
  // Run 120 frames for D_DoomLoop to draw the Freedoom title screen and verify non-black pixels.
  for (let i = 0; i < 120; i++) {
    x.x68k_set_render(i >= 118 ? 1 : 0);
    x.x68k_run_frame();
  }
  const w = x.x68k_width(), h = x.x68k_height();
  const fb = new Uint8Array(x.memory.buffer, x.x68k_framebuffer(), w * h * 4);
  let lit = 0;
  for (let i = 0; i < fb.length; i += 4) {
    if (fb[i] > 20 || fb[i + 1] > 20 || fb[i + 2] > 20) lit++;
  }
  assert.ok(lit > 10000, `Expected Freedoom title graphics, got only ${lit} lit pixels (switchedAt=${switchedAt}, build=${buildMs}ms)`);
});
