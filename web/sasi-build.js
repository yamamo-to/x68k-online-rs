// Builds a bootable Human68k SASI hard disk image (.hdf) from FAT12 floppy
// images (such as the bundled SX-Window 3.1 set), using only clean-room
// 68000 bootstrap code so no proprietary binaries are embedded in the app.

const SECTOR = 1024;
const BLOCK = 256;
const PART_START_BLOCK = 33; // Partition 0 starts at 256B block 33 (offset 0x2100).
const SPC = 1; // 1 KB clusters.
const RESERVED = 1;
const FATS = 2;
const ROOT_ENTRIES = 512; // 16 KB (16 sectors).
const ROOT_SECTORS = (ROOT_ENTRIES * 32) / SECTOR;
const MEDIA = 0xf8;

/** Standard X68000 SASI drive geometries (10 MB, 20 MB, 40 MB). */
export const SASI_10MB = 0x09e4c00;
export const SASI_20MB = 0x13c9800;
export const SASI_40MB = 0x2793000;

const u16le = (b, o) => b[o] | (b[o + 1] << 8);
const u32le = (b, o) => (b[o] | (b[o + 1] << 8) | (b[o + 2] << 16) | (b[o + 3] << 24)) >>> 0;
const put16le = (b, o, v) => { b[o] = v & 0xff; b[o + 1] = (v >> 8) & 0xff; };
const put32le = (b, o, v) => {
  b[o] = v & 0xff; b[o + 1] = (v >> 8) & 0xff;
  b[o + 2] = (v >> 16) & 0xff; b[o + 3] = (v >>> 24) & 0xff;
};
const put16be = (b, o, v) => { b[o] = (v >> 8) & 0xff; b[o + 1] = v & 0xff; };
const put32be = (b, o, v) => {
  b[o] = (v >>> 24) & 0xff; b[o + 1] = (v >> 16) & 0xff;
  b[o + 2] = (v >> 8) & 0xff; b[o + 3] = v & 0xff;
};

/** Decodes an entry's 18+3 Human68k name into an uppercase key for merging. */
function entryKey(raw32) {
  let s = '';
  for (let i = 0; i < 11; i++) s += String.fromCharCode(raw32[i]);
  for (let i = 12; i < 22; i++) s += String.fromCharCode(raw32[i]);
  return s.toUpperCase();
}

function asciiName(raw32) {
  let n = '';
  for (let i = 0; i < 8; i++) n += String.fromCharCode(raw32[i]);
  let e = '';
  for (let i = 8; i < 11; i++) e += String.fromCharCode(raw32[i]);
  n = n.trimEnd();
  e = e.trimEnd();
  return e ? `${n}.${e}` : n;
}

/** Reads all files and directories from a 2HD FAT12 floppy image. */
export function readFat12(img) {
  const bps = u16le(img, 11) || 1024;
  const spc = img[13] || 1;
  const res = u16le(img, 14) || 1;
  const nfats = img[16] || 2;
  const roots = u16le(img, 17) || 192;
  const spf = u16le(img, 22) || 2;
  const fatStart = res * bps;
  const rootStart = (res + nfats * spf) * bps;
  const rootSize = roots * 32;
  const dataStart = rootStart + rootSize;
  const clusterSize = spc * bps;

  const nextCluster = (c) => {
    const off = fatStart + ((c * 3) >> 1);
    const val = img[off] | (img[off + 1] << 8);
    return (c & 1) ? (val >> 4) : (val & 0xfff);
  };

  const readChain = (start, limit) => {
    const chunks = [];
    let c = start, total = 0;
    const seen = new Set();
    while (c >= 2 && c < 0xff8 && !seen.has(c)) {
      seen.add(c);
      const off = dataStart + (c - 2) * clusterSize;
      if (off + clusterSize > img.length) break;
      const chunk = img.subarray(off, off + clusterSize);
      chunks.push(chunk);
      total += chunk.length;
      if (limit != null && total >= limit) break;
      c = nextCluster(c);
    }
    const len = limit != null ? Math.min(limit, total) : total;
    const out = new Uint8Array(len);
    let pos = 0;
    for (const ch of chunks) {
      const n = Math.min(ch.length, len - pos);
      out.set(ch.subarray(0, n), pos);
      pos += n;
      if (pos >= len) break;
    }
    return out;
  };

  const readDir = (buf) => {
    const entries = [];
    for (let i = 0; i + 32 <= buf.length; i += 32) {
      const b0 = buf[i];
      if (b0 === 0x00) break;
      if (b0 === 0xe5) continue;
      const attr = buf[i + 11];
      if (attr & 0x08) continue; // volume label
      const raw = buf.slice(i, i + 32);
      const name = asciiName(raw);
      if (name === '.' || name === '..') continue;
      const clus = u16le(raw, 26);
      const size = u32le(raw, 28);
      if (attr & 0x10) {
        entries.push({ dir: true, raw, key: entryKey(raw), name, children: readDir(readChain(clus, null)) });
      } else {
        entries.push({ dir: false, raw, key: entryKey(raw), name, data: readChain(clus, size) });
      }
    }
    return entries;
  };

  return readDir(img.subarray(rootStart, rootStart + rootSize));
}

/** Merges directory entry lists; subdirectories with the same name are merged recursively. */
function mergeTrees(lists) {
  const map = new Map();
  const order = [];
  for (const list of lists) {
    for (const item of list) {
      const prev = map.get(item.key);
      if (prev && prev.dir && item.dir) {
        prev.children = mergeTrees([prev.children, item.children]);
      } else if (!prev) {
        const copy = item.dir ? { ...item, children: mergeTrees([item.children]) } : { ...item };
        map.set(item.key, copy);
        order.push(copy);
      }
    }
  }
  return order;
}

function replaceText(entries, pathParts, transform) {
  const [head, ...rest] = pathParts;
  for (const e of entries) {
    if (e.name.toUpperCase() !== head.toUpperCase()) continue;
    if (rest.length === 0 && !e.dir) {
      const text = new TextDecoder('latin1').decode(e.data);
      const next = transform(text);
      const bytes = new Uint8Array(next.length);
      for (let i = 0; i < next.length; i++) bytes[i] = next.charCodeAt(i) & 0xff;
      e.data = bytes;
      return;
    }
    if (rest.length > 0 && e.dir) {
      replaceText(e.children, rest, transform);
      return;
    }
  }
}

/** Emits 68000 code with automatic 8-bit relative branch resolution. */
function assemble(items) {
  const bytes = [], labels = new Map(), fixups = [];
  for (const it of items) {
    if (typeof it === 'string') {
      labels.set(it, bytes.length);
    } else if (Array.isArray(it)) {
      if (typeof it[0] === 'number' && typeof it[1] === 'string') {
        bytes.push(it[0], 0);
        fixups.push([bytes.length - 1, bytes.length, it[1]]);
      } else {
        bytes.push(...it);
      }
    }
  }
  for (const [at, pc, target] of fixups) {
    const disp = labels.get(target) - pc;
    if (disp < -128 || disp > 127 || disp === 0) throw new Error(`bad branch to ${target}: ${disp}`);
    bytes[at] = disp & 0xff;
  }
  return bytes;
}

/** Minimal 68000 SASI IPL loaded by the X68000 IPL ROM to $002000. */
function writeSasiIpl(buf) {
  buf[0] = 0x60; buf[1] = 0x1e; // bra.s +0x20
  const sig = 'X68K SASI IPL   ';
  for (let i = 0; i < sig.length; i++) buf[2 + i] = sig.charCodeAt(i);
  const code = assemble([
    // Ensure SRAM SASI drive count ($ED005A) is at least 1 so Human68k mounts HD0.
    [0x4a, 0x39, 0x00, 0xed, 0x00, 0x5a],             // tst.b $ed005a
    [0x66, 'sram_ok'],                                // bne.s sram_ok
    [0x13, 0xfc, 0x00, 0x31, 0x00, 0xe8, 0xe0, 0x0d], // move.b #$31,$e8e00d
    [0x13, 0xfc, 0x00, 0x01, 0x00, 0xed, 0x00, 0x5a], // move.b #1,$ed005a
    [0x42, 0x39, 0x00, 0xe8, 0xe0, 0x0d],             // clr.b $e8e00d
    'sram_ok',
    [0x32, 0x3c, 0x80, 0x00],             // move.w #$8000,d1 (SASI 0)
    [0x74, 0x04],                         // moveq #4,d2
    [0x26, 0x3c, 0x00, 0x00, 0x04, 0x00], // move.l #1024,d3
    [0x43, 0xf8, 0x24, 0x00],             // lea $2400.w,a1
    [0x70, 0x46],                         // moveq #$46,d0 (_B_READ)
    [0x4e, 0x4f],                         // trap #15
    [0x0c, 0xb8, 0x58, 0x36, 0x38, 0x4b, 0x24, 0x00], // cmpi.l #'X68K',$2400.w
    [0x66, 'halt'],                       // bne.s halt
    [0x24, 0x38, 0x24, 0x18],             // move.l $2418.w,d2 (already in 256B blocks)
    [0x02, 0x82, 0x00, 0xff, 0xff, 0xff], // andi.l #$00ffffff,d2
    [0x2a, 0x02],                         // move.l d2,d5
    [0x32, 0x3c, 0x80, 0x00],             // move.w #$8000,d1
    [0x26, 0x3c, 0x00, 0x00, 0x04, 0x00], // move.l #1024,d3
    [0x43, 0xf8, 0x24, 0x00],             // lea $2400.w,a1
    [0x70, 0x46],                         // moveq #$46,d0 (_B_READ)
    [0x4e, 0x4f],                         // trap #15
    [0x24, 0x05],                         // move.l d5,d2
    [0x4e, 0xf8, 0x24, 0x00],             // jmp $2400.w (preserve d4 from IPL ROM)
    'halt',
    [0x60, 0xfe],                         // bra.s halt
  ]);
  buf.set(code, 0x20);
}

/**
 * Minimal 68000 partition boot sector loaded to $002400.
 * Loads contiguous HUMAN.SYS from `humanBlock` (256B blocks), relocates its
 * X-format ("HU") image to $006800, and jumps to its entry point.
 */
function writePartBoot(buf, off, { spc, partSectors, spf, partStartBlock, humanBlock, humanReadBytes }) {
  buf[off + 0] = 0x60; buf[off + 1] = 0x2a; // bra.s +0x2c
  const sig = 'Hudson soft 2.00';
  for (let i = 0; i < sig.length; i++) buf[off + 2 + i] = sig.charCodeAt(i);
  // Big-endian Human68k HDD BPB at +0x12
  put16be(buf, off + 0x12, SECTOR);
  buf[off + 0x14] = spc;
  buf[off + 0x15] = FATS;
  put16be(buf, off + 0x16, RESERVED);
  put16be(buf, off + 0x18, ROOT_ENTRIES);
  put16be(buf, off + 0x1a, partSectors);
  buf[off + 0x1c] = MEDIA;
  buf[off + 0x1d] = spf;
  put32be(buf, off + 0x1e, partStartBlock);
  put32be(buf, off + 0x24, humanBlock);
  put32be(buf, off + 0x28, humanReadBytes);

  const code = assemble([
    [0x32, 0x3c, 0x80, 0x00],             // move.w #$8000,d1 (SASI 0)
    [0x24, 0x38, 0x24, 0x24],             // move.l $2424.w,d2 (humanBlock)
    [0x26, 0x38, 0x24, 0x28],             // move.l $2428.w,d3 (humanReadBytes)
    [0x43, 0xf9, 0x00, 0x02, 0x00, 0x00], // lea $020000,a1
    [0x70, 0x46],                         // moveq #$46,d0 (_B_READ)
    [0x4e, 0x4f],                         // trap #15
    [0x41, 0xf9, 0x00, 0x02, 0x00, 0x00], // lea $020000,a0 (HU header)
    [0x0c, 0x50, 0x48, 0x55],             // cmpi.w #'HU',(a0)
    [0x66, 'halt'],                       // bne.s halt
    [0x2a, 0x28, 0x00, 0x04],             // move.l 4(a0),d5 (base = $6800)
    [0x2c, 0x28, 0x00, 0x08],             // move.l 8(a0),d6 (entry = $6800)
    [0x20, 0x28, 0x00, 0x0c],             // move.l 12(a0),d0 (text)
    [0xd0, 0xa8, 0x00, 0x10],             // add.l 16(a0),d0 (+ data)
    [0x22, 0x28, 0x00, 0x14],             // move.l 20(a0),d1 (bss)
    [0x24, 0x28, 0x00, 0x18],             // move.l 24(a0),d2 (reloc size)
    [0x43, 0xe8, 0x00, 0x40],             // lea 64(a0),a1 (src = text+data)
    [0x24, 0x45],                         // movea.l d5,a2 (dst = base)
    'copy_loop',
    [0x4a, 0x80],                         // tst.l d0
    [0x67, 'bss_loop'],                   // beq.s bss_loop
    [0x14, 0xd9],                         // move.b (a1)+,(a2)+
    [0x53, 0x80],                         // subq.l #1,d0
    [0x66, 'copy_loop'],                  // bne.s copy_loop
    'bss_loop',
    [0x4a, 0x81],                         // tst.l d1
    [0x67, 'boot_human'],                 // beq.s boot_human
    [0x42, 0x1a],                         // clr.b (a2)+
    [0x53, 0x81],                         // subq.l #1,d1
    [0x66, 'bss_loop'],                   // bne.s bss_loop
    'boot_human',
    [0x20, 0x46],                         // movea.l d6,a0
    [0x4e, 0xd0],                         // jmp (a0) (preserve d4 from IPL ROM)
    'halt',
    [0x60, 0xfe],                         // bra.s halt
  ]);
  buf.set(code, off + 0x2c);
}

/** Formats a FAT16 Human68k SASI HDD image containing `tree`. */
export function buildSasiImage(tree, size = SASI_20MB, volName = 'SX-WINDOW31') {
  // Human68k uses 1024-byte sectors, so FAT16 with spc=1 covers up to ~64 MB
  // (max 65524 clusters). Keeping spc=1 matches Human68k 3.02's SASI driver.
  const spc = SPC;
  const totalBlocks = Math.floor(size / BLOCK);
  const partBlocks = ((totalBlocks - PART_START_BLOCK) & ~3);
  const partSectors = partBlocks / 4;
  const maxClusters = Math.floor(partSectors / spc);
  const spf = Math.ceil(((maxClusters + 2) * 2) / SECTOR);
  const img = new Uint8Array(size);

  // 1. SASI IPL at 0x0000
  writeSasiIpl(img);

  // 2. X68K partition table at 0x0400 (all counts in 256B blocks)
  const pt = 0x0400;
  for (let i = 0; i < 4; i++) img[pt + i] = 'X68K'.charCodeAt(i);
  put32be(img, pt + 4, totalBlocks);
  put32be(img, pt + 8, PART_START_BLOCK + partBlocks);
  for (let i = 0; i < 8; i++) img[pt + 0x10 + i] = 'Human68k'.charCodeAt(i);
  put32be(img, pt + 0x18, PART_START_BLOCK); // flag 0x00 + 24-bit start block
  put32be(img, pt + 0x1c, partBlocks);

  // 3. FAT16 partition at PART_START_BLOCK * BLOCK
  const partOff = PART_START_BLOCK * BLOCK;
  const fat1Off = partOff + RESERVED * SECTOR;
  const fat2Off = fat1Off + spf * SECTOR;
  const rootOff = fat2Off + spf * SECTOR;
  const dataOff = rootOff + ROOT_SECTORS * SECTOR;
  const clusterSize = spc * SECTOR;

  const setFat = (c, v) => {
    put16be(img, fat1Off + c * 2, v);
    put16be(img, fat2Off + c * 2, v);
  };
  setFat(0, (MEDIA << 8) | 0xff);
  setFat(1, 0xffff);

  let nextClus = 2;
  const allocChain = (bytes) => {
    if (bytes.length === 0) return 0;
    const count = Math.ceil(bytes.length / clusterSize);
    const first = nextClus;
    for (let i = 0; i < count; i++) {
      const c = nextClus++;
      const off = dataOff + (c - 2) * clusterSize;
      const src = bytes.subarray(i * clusterSize, (i + 1) * clusterSize);
      img.set(src, off);
      setFat(c, i + 1 < count ? c + 1 : 0xffff);
    }
    return first;
  };

  // Place HUMAN.SYS first (cluster 2, contiguous), then COMMAND.X, then the rest.
  const prio = (e) => {
    if (e.dir) return 2;
    const n = e.name.toUpperCase();
    if (n === 'HUMAN.SYS') return 0;
    if (n === 'COMMAND.X') return 1;
    return 2;
  };
  const sortedRoot = [...tree].sort((a, b) => prio(a) - prio(b));

  let humanStartClus = 2, humanSize = 0;

  const buildSubdir = (entries, selfClus, parentClus) => {
    // Compute exact number of clusters needed for this directory.
    const totalEntries = entries.length + 2;
    const byteLen = Math.max(clusterSize, Math.ceil((totalEntries * 32) / clusterSize) * clusterSize);
    const buf = new Uint8Array(byteLen);
    buf.fill(0x20, 0, 11); buf[0] = 0x2e; buf[11] = 0x10; put16le(buf, 26, selfClus);
    buf.fill(0x20, 32, 43); buf[32] = 0x2e; buf[33] = 0x2e; buf[43] = 0x10; put16le(buf, 32 + 26, parentClus);

    // Reserve clusters for this directory first so selfClus is contiguous/allocated.
    const clusCount = byteLen / clusterSize;
    const clusList = [selfClus];
    for (let i = 1; i < clusCount; i++) clusList.push(nextClus++);
    for (let i = 0; i < clusList.length; i++) {
      setFat(clusList[i], i + 1 < clusList.length ? clusList[i + 1] : 0xffff);
    }

    let pos = 64;
    for (const item of entries) {
      const raw = item.raw.slice();
      if (item.dir) {
        const subClus = nextClus++;
        buildSubdir(item.children, subClus, selfClus);
        put16le(raw, 26, subClus);
        put32le(raw, 28, 0);
      } else {
        const clus = allocChain(item.data);
        put16le(raw, 26, clus);
        put32le(raw, 28, item.data.length);
      }
      buf.set(raw, pos);
      pos += 32;
    }

    for (let i = 0; i < clusList.length; i++) {
      const off = dataOff + (clusList[i] - 2) * clusterSize;
      img.set(buf.subarray(i * clusterSize, (i + 1) * clusterSize), off);
    }
  };

  // Write root directory (volume label + entries)
  let rootPos = 0;
  const vol = new Uint8Array(32);
  vol.fill(0x20, 0, 11);
  for (let i = 0; i < Math.min(volName.length, 11); i++) vol[i] = volName.charCodeAt(i);
  vol[11] = 0x08;
  img.set(vol, rootOff + rootPos);
  rootPos += 32;

  for (const item of sortedRoot) {
    const raw = item.raw.slice();
    if (item.dir) {
      const subClus = nextClus++;
      buildSubdir(item.children, subClus, 0);
      put16le(raw, 26, subClus);
      put32le(raw, 28, 0);
    } else {
      const clus = allocChain(item.data);
      put16le(raw, 26, clus);
      put32le(raw, 28, item.data.length);
      if (item.name.toUpperCase() === 'HUMAN.SYS') {
        humanStartClus = clus;
        humanSize = item.data.length;
      }
    }
    img.set(raw, rootOff + rootPos);
    rootPos += 32;
  }

  // 4. Partition boot sector at partOff
  const humanByteOff = dataOff + (humanStartClus - 2) * clusterSize;
  const humanBlock = humanByteOff / BLOCK;
  const humanReadBytes = Math.ceil(humanSize / BLOCK) * BLOCK;
  writePartBoot(img, partOff, { spc, partSectors, spf, partStartBlock: PART_START_BLOCK, humanBlock, humanReadBytes });

  return img;
}

/** Builds a bootable SX-Window 3.1 SASI HDD image from its floppy images. */
export function buildSxWindowHdd(floppies, size = SASI_20MB) {
  const tree = mergeTrees(floppies.map(readFat12));
  // Point ASK68K dictionary to A:\X68K.DIC (the HDD itself when booted from HD0).
  replaceText(tree, ['CONFIG.SYS'], (t) => t.replace(/\/DB:\\X68K\.DIC/gi, '/DA:\\X68K.DIC'));
  // Add A:\ｼｬｰﾍﾟﾝ and A:\ｼｬｰﾍﾟﾝ\EXCOM to SX-Window's search path.
  replaceText(tree, ['SHELL', 'SXWIN.ENV'], (t) =>
    t.replace(/path=[^\r\n]*/i, 'path=A:\\;A:\\SHELL;A:\\SYS;A:\\\xbc\xac\xb0\xcd\xdf\xdd;A:\\\xbc\xac\xb0\xcd\xdf\xdd\\EXCOM;B:\\;B:\\SHELL'));
  // Pre-populate SHELL\SYSDTOP.SX so the A: (HDD) icon is visible and cleanly
  // aligned alongside B: and C: on first boot without manual desktop cleanup.
  const shell = tree.find((e) => e.dir && e.name.toUpperCase() === 'SHELL');
  if (shell) {
    const sysdtop = buildSxWinSysdtop();
    const entry = makeFatEntry('SYSDTOP.SX', sysdtop);
    const idx = shell.children.findIndex((e) => e.name.toUpperCase() === 'SYSDTOP.SX');
    if (idx >= 0) shell.children[idx] = entry;
    else shell.children.push(entry);
  }
  return buildSasiImage(tree, size);
}

/** Builds a clean SX-Window 3.1 SHELL\SYSDTOP.SX with A: (HDD), B:, and C: aligned on the left. */
function buildSxWinSysdtop() {
  const env = 'SCROLL=0,0,0\0path=A:\\SHELL\\;A:\\;A:\\SYS\\;A:\\\xbc\xac\xb0\xcd\xdf\xdd\\;A:\\\xbc\xac\xb0\xcd\xdf\xdd\\EXCOM\\;B:\\;B:\\SHELL\\;\0\0';
  const hdr = [
    0x80, 0x10, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x04, // 4 system icons
    0x00, 0x01, 0x00, 0x00, 0x00, 0x00, // SX logo (0, 0)
    0x00, 0x02, 0x00, 0x00, 0x00, 0x1f, // Monitor (0, 31)
    0x00, 0x03, 0x00, 0x00, 0x00, 0x3e, // Arrows (0, 62)
    0x00, 0xfe, 0x00, 0x00, 0x01, 0x4a, // X68 button (0, 330)
    0x00, 0x00, 0x00, 0x04, // 4 drive/trash icons: A:, B:, C:, @: (trash)
    0x00, 0x04, 0x41, 0x3a, 0x5c, 0x00, 0x00, 0x00, 0x00, 0x66, // A:\ (0, 102)
    0x00, 0x04, 0x42, 0x3a, 0x5c, 0x00, 0x00, 0x00, 0x00, 0xac, // B:\ (0, 172)
    0x00, 0x04, 0x43, 0x3a, 0x5c, 0x00, 0x00, 0x00, 0x00, 0xf2, // C:\ (0, 242)
    0x00, 0x04, 0x40, 0x3a, 0x5c, 0x00, 0x00, 0x00, 0x01, 0xc0, // @:\ (0, 448)
    0x00, 0x00, 0x00, env.length,
  ];
  const out = new Uint8Array(hdr.length + env.length);
  out.set(hdr, 0);
  for (let i = 0; i < env.length; i++) out[hdr.length + i] = env.charCodeAt(i) & 0xff;
  return out;
}

function makeFatEntry(filename, data) {
  const raw = new Uint8Array(32);
  raw.fill(0x20, 0, 11);
  const dot = filename.lastIndexOf('.');
  const stem = (dot >= 0 ? filename.slice(0, dot) : filename).toUpperCase();
  const ext = (dot >= 0 ? filename.slice(dot + 1) : '').toUpperCase();
  for (let i = 0; i < Math.min(8, stem.length); i++) raw[i] = stem.charCodeAt(i);
  for (let i = 8; i < Math.min(18, stem.length); i++) raw[12 + (i - 8)] = stem.charCodeAt(i);
  for (let i = 0; i < Math.min(3, ext.length); i++) raw[8 + i] = ext.charCodeAt(i);
  raw[11] = 0x20;
  raw[24] = 0x21;
  new DataView(raw.buffer).setUint32(28, data.length, true);
  return { dir: false, raw, key: filename.toUpperCase(), name: filename.toUpperCase(), data };
}

/** Builds a bootable 20 MB SASI HDF combining Human68k 3.02 and a single .X executable. */
export function buildExeHdd(humanFloppy, exeName, exeBytes, size = SASI_20MB) {
  const tree = readFat12(humanFloppy);
  const put = (name, data) => {
    const entry = makeFatEntry(name, data);
    const idx = tree.findIndex((e) => e.name.toUpperCase() === entry.name);
    if (idx >= 0) tree[idx] = entry;
    else tree.push(entry);
  };
  put(exeName, exeBytes);
  put('CONFIG.SYS', new TextEncoder().encode('FILES=20\r\nBUFFERS=20\r\nLASTDRIVE=Z:\r\nDEVICE=\\SYS\\FLOAT2.X\r\n'));
  put('AUTOEXEC.BAT', new TextEncoder().encode(`ECHO OFF\r\n${exeName}\r\n`));
  return buildSasiImage(tree, size);
}

/** Builds a bootable 20 MB SASI HDF combining Human68k 3.02 and linux-x68k files. */
export function buildLinuxHdd(humanFloppy, linuxFiles, size = SASI_20MB) {
  const tree = readFat12(humanFloppy);
  const put = (name, data) => {
    const entry = makeFatEntry(name, data);
    const idx = tree.findIndex((e) => e.name.toUpperCase() === entry.name);
    if (idx >= 0) tree[idx] = entry;
    else tree.push(entry);
  };
  for (const f of linuxFiles) put(f.name, f.bytes);
  put('CONFIG.SYS', new TextEncoder().encode('FILES=20\r\nBUFFERS=20\r\nLASTDRIVE=Z:\r\n'));
  put('AUTOEXEC.BAT', new TextEncoder().encode('LINUX.X\r\n'));
  return buildSasiImage(tree, size);
}

/** Builds a bootable 20 MB SASI HDF for C Compiler PRO-68K ver2.1 (XC) with a sample HELLO.C. */
export function buildXcHdd(floppies, size = SASI_20MB) {
  const tree = mergeTrees(floppies.map(readFat12));
  replaceText(tree, ['CONFIG.SYS'], (t) => t.replace(/\/DB:\\X68K\.DIC/gi, '/DA:\\X68K.DIC'));
  const put = (name, text) => {
    const entry = makeFatEntry(name, new TextEncoder().encode(text));
    const idx = tree.findIndex((e) => e.name.toUpperCase() === entry.name);
    if (idx >= 0) tree[idx] = entry;
    else tree.push(entry);
  };
  put('AUTOEXEC.BAT', [
    'echo off',
    'path A:\\;A:\\BIN;A:\\SYS;A:\\CC;A:\\BASIC2;A:\\ETC;',
    'set include=A:\\INCLUDE',
    'set lib=A:\\LIB',
    'set cc=A:\\CC',
    'temp=A:',
    'cls',
    'echo C Compiler PRO-68K ver2.1 (XC) / X-BASIC',
    'echo Try: cc hello.c   then   hello',
    'echo  or: basic',
    '',
  ].join('\r\n'));
  put('HELLO.C', [
    '#include <stdio.h>',
    '',
    'int main(void) {',
    '    printf("Hello from X68000 C Compiler PRO-68K (XC)!\\n");',
    '    return 0;',
    '}',
    '',
  ].join('\r\n'));
  return buildSasiImage(tree, size);
}

/** Builds a clean, Human68k FAT16-formatted empty SASI hard disk image (.hdf). */
export function buildBlankSasiHdd(size = SASI_40MB) {
  return buildSasiImage([], size, 'USER-HDD');
}
