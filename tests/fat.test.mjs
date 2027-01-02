import { test } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import zlib from 'node:zlib';
import { parseFatImage, buildTransferFloppy, writeFilesToFat16Image, TRANSFER_FLOPPY_CAPACITY } from '../web/fat.js';
import { unpack, DISK_EXT } from '../web/files.js';
import { buildSxWindowHdd, buildBlankSasiHdd, SASI_40MB } from '../web/sasi-build.js';
import { buildDoomScsi, buildBlankScsiHdd } from '../web/scsi-build.js';

const root = new URL('..', import.meta.url);
const read = (p) => new Uint8Array(fs.readFileSync(new URL(p, root)));

test('buildTransferFloppy and parseFatImage round-trip files and Human68k 18.3 names', () => {
  const hello = new TextEncoder().encode('Hello X68000!\r\n');
  const big = new Uint8Array(4096 + 321);
  for (let i = 0; i < big.length; i++) big[i] = (i * 31 + 7) & 0xff;
  const empty = new Uint8Array(0);

  const img = buildTransferFloppy([
    { name: 'readme.txt', bytes: hello },
    { name: 'long_filename_1234.bin', bytes: big },
    { name: 'empty.dat', bytes: empty },
    { name: 'README.TXT', bytes: new TextEncoder().encode('Updated!\r\n') },
  ]);

  assert.equal(img.length, 1261568);
  const parsed = parseFatImage(img);
  assert.ok(parsed);
  assert.equal(parsed.kind, 'fat12');
  assert.equal(parsed.label, 'TRANSFER');
  assert.equal(parsed.tree.length, 3);

  const byName = new Map(parsed.tree.map((e) => [e.name, e]));
  assert.equal(new TextDecoder().decode(byName.get('README.TXT').read()), 'Updated!\r\n');
  assert.deepEqual(byName.get('LONG_FILENAME_1234.BIN').read(), big);
  assert.deepEqual(byName.get('EMPTY.DAT').read(), empty);
});

test('buildTransferFloppy rejects payload exceeding 2HD capacity', () => {
  assert.throws(
    () => buildTransferFloppy([{ name: 'huge.bin', bytes: new Uint8Array(TRANSFER_FLOPPY_CAPACITY + 1024) }]),
    /floppy full/,
  );
});

test('parseFatImage reads Human68k FAT16 SASI HDF with nested directories', async () => {
  const sxDisks = ['bundle/sharp/SXWN311I.LZH', 'bundle/sharp/SXWN312I.LZH', 'bundle/sharp/SXWN313I.LZH', 'bundle/sharp/SXWN315I.LZH', 'bundle/sharp/SXWN316I.LZH'];
  const floppies = [];
  for (const f of sxDisks) {
    const [disk] = await unpack(read(f), DISK_EXT);
    floppies.push(disk.bytes);
  }
  const hdf = buildSxWindowHdd(floppies);

  const parsed = parseFatImage(hdf);
  assert.ok(parsed);
  assert.equal(parsed.kind, 'fat16');
  const shell = parsed.tree.find((e) => e.dir && e.name === 'SHELL');
  assert.ok(shell, 'SHELL directory present');
  const desktop = shell.children.find((e) => !e.dir && e.name === 'SYSDTOP.SX');
  assert.ok(desktop, 'SHELL/SYSDTOP.SX present');
  assert.ok(desktop.size > 0);
  assert.equal(desktop.read().length, desktop.size);

  const configEntry = parsed.tree.find((e) => !e.dir && e.name === 'CONFIG.SYS');
  assert.ok(configEntry);
  assert.match(new TextDecoder('latin1').decode(configEntry.read()), /X68K\.DIC/);
});

test('parseFatImage reads Freedoom SCSI HDS (X68SCSI1) image', () => {
  const driver = read('bundle/doom/scsi_driver.bin');
  const exe = read('bundle/doom/doom.x');
  const wad = new Uint8Array(zlib.gunzipSync(read('bundle/doom/freedoom1.wad.gz')));
  const hds = buildDoomScsi(driver, exe, wad);

  const parsed = parseFatImage(hds);
  assert.ok(parsed);
  assert.equal(parsed.kind, 'fat16');
  const names = new Set(parsed.tree.map((e) => e.name));
  assert.ok(names.has('DOOM.X'));
  assert.ok(names.has('DOOM.WAD'));
  assert.ok(names.has('DOOM_ADP.CAC'));
  const doomEntry = parsed.tree.find((e) => e.name === 'DOOM.X');
  assert.deepEqual(doomEntry.read(), exe);
});

test('parseFatImage returns null for non-FAT buffers', () => {
  assert.equal(parseFatImage(new Uint8Array(1024)), null);
  assert.equal(parseFatImage(new Uint8Array(65536)), null);
});

test('writeFilesToFat16Image writes and overwrites files in a Human68k FAT16 SASI HDF', () => {
  const blank = buildBlankSasiHdd(SASI_40MB);
  const payload1 = new TextEncoder().encode('First version\r\n');
  const payload2 = new Uint8Array(3000);
  for (let i = 0; i < payload2.length; i++) payload2[i] = (i * 17 + 3) & 0xff;

  const after1 = writeFilesToFat16Image(blank, [
    { name: 'hello.txt', bytes: payload1 },
    { name: 'data_file_1234.bin', bytes: payload2 },
  ]);
  const p1 = parseFatImage(after1);
  assert.equal(p1.kind, 'fat16');
  const by1 = new Map(p1.tree.map((e) => [e.name, e]));
  assert.deepEqual(by1.get('HELLO.TXT').read(), payload1);
  assert.deepEqual(by1.get('DATA_FILE_1234.BIN').read(), payload2);

  // Overwrite HELLO.TXT cleanly without leaving duplicate entries.
  const updated = new TextEncoder().encode('Second version updated!\r\n');
  const after2 = writeFilesToFat16Image(after1, [{ name: 'HELLO.TXT', bytes: updated }]);
  const p2 = parseFatImage(after2);
  assert.equal(p2.tree.length, 2);
  const by2 = new Map(p2.tree.map((e) => [e.name, e]));
  assert.deepEqual(by2.get('HELLO.TXT').read(), updated);
  assert.deepEqual(by2.get('DATA_FILE_1234.BIN').read(), payload2);
});

test('buildBlankScsiHdd builds pre-formatted Human68k FAT16 SCSI HDS in 20/40/60 MB', () => {
  const driver = read('bundle/doom/scsi_driver.bin');
  const hds = buildBlankScsiHdd(60, driver);
  assert.equal(hds.length, 60 * 1024 * 1024);
  const payload = new TextEncoder().encode('Hello SCSI 60MB\r\n');
  const written = writeFilesToFat16Image(hds, [{ name: 'TEST.TXT', bytes: payload }]);
  const parsed = parseFatImage(written);
  assert.equal(parsed.kind, 'fat16');
  const entry = parsed.tree.find((e) => e.name === 'TEST.TXT');
  assert.ok(entry);
  assert.deepEqual(entry.read(), payload);
});
