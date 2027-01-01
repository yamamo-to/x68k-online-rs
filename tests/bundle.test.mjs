// Only the checked, freely released files may be bundled.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import crypto from 'node:crypto';
import zlib from 'node:zlib';
import { unpack, DISK_EXT, ROM_EXT } from '../web/files.js';

const dir = new URL('../bundle/', import.meta.url);
const read = (f) => fs.readFileSync(new URL(f, dir));
const json = (f) => JSON.parse(read(f));
const sha = (b) => crypto.createHash('sha256').update(b).digest('hex');
const sums = new Map(read('SHA256SUMS').toString().trim().split('\n').map((l) => [l.slice(66), l.slice(0, 64)]));
const walk = (d) => fs.readdirSync(new URL(d, dir), { withFileTypes: true })
  .filter((e) => e.name !== '.DS_Store').flatMap((e) => (e.isDirectory() ? walk(`${d}${e.name}/`) : [`${d}${e.name}`]));

test('bundle holds exactly the checked files', () => {
  const free = ['README.md', 'SHA256SUMS', 'catalog.json', 'fonts/fonts.json'];
  assert.deepEqual(walk('').filter((f) => !free.includes(f)).sort(), [...sums.keys()].sort());
  for (const [f, sum] of sums) assert.equal(sha(read(f)), sum, f);
});

test('bundled archives are the originals and carry their terms', async () => {
  const terms = sha(read('sharp/license.txt'));
  assert.equal(terms, '6d8e254081388c32d748757327313aa831efd7fc785b24678d770be9efbaf00f');
  const { ipl, games } = json('catalog.json');
  const used = [ipl];
  const open = async (f, want) => {
    assert.ok(sums.has(f), f);
    const b = new Uint8Array(read(f));
    const [doc] = await unpack(b, /\.txt$/);
    assert.equal(sha(doc.bytes), terms, f);
    const [file] = await unpack(b, want);
    return file.bytes;
  };
  assert.equal((await open(ipl, ROM_EXT)).length, 0x20000);
  for (const g of games) {
    assert.ok(sums.has(g.cover) && g.en.note, g.id);
    if (g.ipl) {
      used.push(g.ipl);
      assert.equal((await open(g.ipl, ROM_EXT)).length, 0x20000);
    }
    if (g.kernel) {
      assert.ok(sums.has(g.kernel), g.kernel);
      const elf = zlib.gunzipSync(read(g.kernel));
      assert.deepEqual([...elf.subarray(0, 4)], [0x7f, 0x45, 0x4c, 0x46], g.kernel);
    }
    for (const d of g.disk ? [g.disk].flat() : []) {
      used.push(d.file ?? d);
      if (d.file) assert.ok(d.en.label, d.file);
      assert.equal((await open(d.file ?? d, DISK_EXT)).length, 1261568);
    }
  }
  assert.deepEqual([...new Set(used)].sort(), [...sums.keys()].filter((f) => f.endsWith('.LZH')).sort());
});

test('bundled fonts are complete and licensed', () => {
  const license = read('fonts/LICENSE.txt').toString();
  assert.match(license, /Copyright \(c\).*Keitarou Hiraki/);
  assert.match(license, /SIL OPEN FONT LICENSE Version 1\.1/);
  const { fonts } = json('fonts/fonts.json');
  assert.equal(fonts.length, [...sums.keys()].filter((f) => f.startsWith('fonts/') && f.endsWith('.gz')).length);
  for (const f of fonts) {
    assert.ok(sums.has(`fonts/${f.file}`) && f.en.label && f.en.note, f.id);
    assert.equal(zlib.gunzipSync(read(`fonts/${f.file}`)).length, 0xc0000, f.id);
  }
});

test('bundled NetBSD kernel and X11 root disk are licensed', () => {
  const license = read('netbsd/LICENSE.txt').toString();
  assert.match(license, /The NetBSD Foundation/);
  assert.ok(sums.has('netbsd/LICENSE.txt'));
  assert.ok(sums.has('netbsd/netbsd-GENERIC.gz'));
  assert.ok(sums.has('netbsd/netbsd-x11.hds.gz'));
});

test('bundled uClinux archive is licensed', () => {
  const license = read('linux/LICENSE.txt').toString();
  assert.match(license, /yunkya2\/linux-x68k/);
  assert.match(license, /GPL-2\.0/);
  assert.ok(sums.has('linux/LICENSE.txt'));
  assert.ok(sums.has('linux/linux-x68k-20260906.zip'));
});

test('bundled Freedoom and x68D00M assets are licensed', () => {
  const license = read('doom/LICENSE.txt').toString();
  assert.match(license, /zz964\/x68D00M/);
  assert.match(license, /GPL-2\.0/);
  assert.match(license, /Freedoom/);
  assert.match(read('doom/GPL-2.0.txt').toString(), /GNU GENERAL PUBLIC LICENSE/);
  assert.ok(sums.has('doom/LICENSE.txt'));
  assert.ok(sums.has('doom/GPL-2.0.txt'));
  assert.ok(sums.has('doom/x68D00M-v0.99-src.tar.gz'));
  assert.ok(sums.has('doom/doom.x'));
  assert.ok(sums.has('doom/freedoom1.wad.gz'));
  assert.ok(sums.has('doom/scsi_driver.bin'));
});
