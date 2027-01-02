// Builds a Human68k SCSI hard disk image (.hds) for X68030 + x68D00M + Freedoom,
// including pre-encoded OKI MSM6258 ADPCM SFX cache so startup takes ~2 seconds.

const SECTOR = 1024;
const PART_START_BLOCK = 0x20; // 0x8000 bytes
const TOTAL_BLOCKS = 0xa800;   // 43,008 blocks = 42 MiB
const PART_BLOCKS = TOTAL_BLOCKS - PART_START_BLOCK; // 42,976
const FATS = 2;
const RESERVED = 1;
const ROOT_ENTRIES = 512;
const ROOT_SECTORS = (ROOT_ENTRIES * 32) / SECTOR; // 16
const SPF = Math.ceil(((PART_BLOCKS + 2) * 2) / SECTOR); // 84

const STEP_TABLE = new Int16Array([
  16, 17, 19, 21, 23, 25, 28, 31, 34, 37,
  41, 45, 50, 55, 60, 66, 73, 80, 88, 97,
  107, 118, 130, 143, 157, 173, 190, 209, 230, 253,
  279, 307, 337, 371, 408, 449, 494, 544, 598, 658,
  724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552,
]);
const INDEX_ADJUST = new Int8Array([-1, -1, -1, -1, 2, 4, 6, 8]);
const VOL_SCALES = [100, 66, 33, 15];

const SFX_NAMES = [
  'none', 'pistol', 'shotgn', 'sgcock', 'dshtgn', 'dbopn', 'dbcls', 'dbload',
  'plasma', 'bfg', 'sawup', 'sawidl', 'sawful', 'sawhit', 'rlaunc', 'rxplod',
  'firsht', 'firxpl', 'pstart', 'pstop', 'doropn', 'dorcls', 'stnmov', 'swtchn',
  'swtchx', 'plpain', 'dmpain', 'popain', 'vipain', 'mnpain', 'pepain', 'slop',
  'itemup', 'wpnup', 'oof', 'telept', 'posit1', 'posit2', 'posit3', 'bgsit1',
  'bgsit2', 'sgtsit', 'cacsit', 'brssit', 'cybsit', 'spisit', 'bspsit', 'kntsit',
  'vilsit', 'mansit', 'pesit', 'sklatk', 'sgtatk', 'skepch', 'vilatk', 'claw',
  'skeswg', 'pldeth', 'pdiehi', 'podth1', 'podth2', 'podth3', 'bgdth1', 'bgdth2',
  'sgtdth', 'cacdth', 'skldth', 'brsdth', 'cybdth', 'spidth', 'bspdth', 'vildth',
  'kntdth', 'pedth', 'skedth', 'posact', 'bgact', 'dmact', 'bspact', 'bspwlk',
  'vilact', 'noway', 'barexp', 'punch', 'hoof', 'metal', 'chgun', 'tink',
  'bdopn', 'bdcls', 'itmbk', 'flame', 'flamst', 'getpow', 'bospit', 'boscub',
  'bossit', 'bospn', 'bosdth', 'manatk', 'mandth', 'sssit', 'ssdth', 'keenpn',
  'keendt', 'skeact', 'skesit', 'skeatk', 'radio',
];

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

function adpcmEncode(pcm, scale) {
  const n = pcm.length;
  const out = new Uint8Array((n + 1) >> 1);
  let predicted = 0, index = 0, outPos = 0;
  for (let i = 0; i < n; i++) {
    const sample = scale === 100 ? pcm[i] : ((pcm[i] * scale) / 100) | 0;
    let diff = sample - predicted;
    let step = STEP_TABLE[index];
    let nibble = 0, delta = 0;
    if (diff < 0) { nibble = 8; diff = -diff; }
    if (diff >= step) { nibble |= 4; diff -= step; delta += step; }
    step >>= 1;
    if (diff >= step) { nibble |= 2; diff -= step; delta += step; }
    step >>= 1;
    if (diff >= step) { nibble |= 1; delta += step; }
    delta += STEP_TABLE[index] >> 3;
    predicted = (nibble & 8) ? (predicted - delta) : (predicted + delta);
    if (predicted > 2047) predicted = 2047;
    else if (predicted < -2048) predicted = -2048;
    index += INDEX_ADJUST[nibble & 7];
    if (index < 0) index = 0;
    else if (index > 48) index = 48;
    if (i & 1) {
      out[outPos++] |= nibble & 0x0f;
    } else {
      out[outPos] = (nibble & 0x0f) << 4;
    }
  }
  return out;
}

function resampleU8ToS16(wad, start, count, srcRate, dstRate = 15625) {
  if (count < 2) return new Int16Array(0);
  const step = Math.floor((srcRate * 65536) / dstRate);
  const limit = (count - 1) * 65536;
  const outLen = Math.ceil(limit / step);
  const out = new Int16Array(outLen);
  let pos = 0, k = 0;
  while (pos < limit && k < outLen) {
    const pi = Math.floor(pos / 65536);
    const frac = pos - pi * 65536;
    const s0 = (wad[start + pi] - 128) << 4;
    const s1 = (wad[start + pi + 1] - 128) << 4;
    out[k++] = s0 + Math.floor(((s1 - s0) * frac) / 65536);
    pos += step;
  }
  return k === outLen ? out : out.subarray(0, k);
}

/** Pre-encodes all 108 x68D00M SFX lumps from an IWAD into x68D00M's X6FC v4 ADPCM cache. */
export function buildDoomAdpcmCache(wad) {
  const dv = new DataView(wad.buffer, wad.byteOffset, wad.byteLength);
  const nlumps = dv.getUint32(4, true);
  const dirofs = dv.getUint32(8, true);
  const lumps = new Map();
  for (let i = 0; i < nlumps; i++) {
    const off = dirofs + i * 16;
    const pos = dv.getUint32(off, true);
    const sz = dv.getUint32(off + 4, true);
    let name = '';
    for (let j = 0; j < 8; j++) {
      const c = wad[off + 8 + j];
      if (!c) break;
      name += String.fromCharCode(c);
    }
    lumps.set(name.toLowerCase(), { pos, sz });
  }

  const chunks = [];
  let totalBytes = 24;
  const hdr = new Uint8Array(24);
  put32be(hdr, 0, 0x58364643); // "X6FC"
  put32be(hdr, 4, 4);          // version 4
  put32be(hdr, 8, nlumps);
  put32be(hdr, 12, 0);         // is_mercury = 0 (ADPCM)
  put32be(hdr, 16, 0);         // rate_index = 0
  put32be(hdr, 20, SFX_NAMES.length);
  chunks.push(hdr);

  const pistol = lumps.get('dspistol');
  for (let i = 1; i < SFX_NAMES.length; i++) {
    const info = lumps.get(`ds${SFX_NAMES[i]}`) ?? pistol;
    if (!info || info.sz <= 8) {
      const z = new Uint8Array(20);
      chunks.push(z);
      totalBytes += 20;
      continue;
    }
    const srcRate = (wad[info.pos + 2] | (wad[info.pos + 3] << 8)) || 11025;
    let samples = dv.getUint32(info.pos + 4, true);
    if (samples <= 0 || samples > info.sz - 8) samples = info.sz - 8;
    const pcm = resampleU8ToS16(wad, info.pos + 8, samples, srcRate);
    const encoded = VOL_SCALES.map((sc) => adpcmEncode(pcm, sc));
    const lenBuf = new Uint8Array(4);
    put32be(lenBuf, 0, encoded[0].length);
    chunks.push(lenBuf);
    totalBytes += 4;
    for (const enc of encoded) {
      const l = new Uint8Array(4);
      put32be(l, 0, enc.length);
      chunks.push(l, enc);
      totalBytes += 4 + enc.length;
    }
  }

  const out = new Uint8Array(totalBytes);
  let p = 0;
  for (const c of chunks) { out.set(c, p); p += c.length; }
  return out;
}

/** Builds a 42 MiB Human68k SCSI (.hds) image containing DOOM.X, DOOM.WAD, and DOOM_ADP.CAC. */
export function buildDoomScsi(driverBytes, doomExe, doomWad) {
  const img = new Uint8Array(TOTAL_BLOCKS * SECTOR);

  // 1. Sector 0 (0x0000): X68SCSI1 header
  const sig = 'X68SCSI1';
  for (let i = 0; i < sig.length; i++) img[i] = sig.charCodeAt(i);
  put16be(img, 8, SECTOR);
  put32be(img, 10, TOTAL_BLOCKS);

  // 2. Sector 2 (0x0800): X68K partition table
  const pt = 0x0800;
  img[pt] = 0x58; img[pt + 1] = 0x36; img[pt + 2] = 0x38; img[pt + 3] = 0x4b; // "X68K"
  put32be(img, pt + 4, TOTAL_BLOCKS);
  put32be(img, pt + 8, TOTAL_BLOCKS);
  const p0 = pt + 16;
  const pname = 'Human68k';
  for (let i = 0; i < pname.length; i++) img[p0 + i] = pname.charCodeAt(i);
  put32be(img, p0 + 8, PART_START_BLOCK);
  put32be(img, p0 + 12, PART_BLOCKS);

  // 3. Sector 3 (0x0c00): Human68k SCSI disk driver
  img.set(driverBytes, 0x0c00);

  // 4. Partition 0 at 0x8000: Human68k big-endian BPB at +0x0b
  const partOff = PART_START_BLOCK * SECTOR;
  img[partOff] = 0x60; img[partOff + 1] = 0x1e;
  const oem = 'Hudson so';
  for (let i = 0; i < oem.length; i++) img[partOff + 2 + i] = oem.charCodeAt(i);
  put16be(img, partOff + 0x0b, SECTOR);
  img[partOff + 0x0d] = 1; // SPC = 1
  img[partOff + 0x0e] = FATS;
  put16be(img, partOff + 0x0f, RESERVED);
  put16be(img, partOff + 0x11, ROOT_ENTRIES);
  put16be(img, partOff + 0x13, PART_BLOCKS);
  img[partOff + 0x15] = 0xf8; // media
  img[partOff + 0x16] = SPF;

  // 5. FAT1 + FAT2 (big-endian FAT16)
  const fat1Off = partOff + RESERVED * SECTOR;
  const fat2Off = fat1Off + SPF * SECTOR;
  const rootOff = fat1Off + FATS * SPF * SECTOR;
  const dataOff = rootOff + ROOT_SECTORS * SECTOR;

  const setFat = (c, v) => {
    put16be(img, fat1Off + c * 2, v);
    put16be(img, fat2Off + c * 2, v);
  };
  setFat(0, 0xf8ff);
  setFat(1, 0xffff);

  let nextClus = 2;
  let rootPos = 0;

  const addFile = (name8, ext3, data) => {
    const startClus = nextClus;
    const clusters = Math.max(1, Math.ceil(data.length / SECTOR));
    for (let i = 0; i < clusters; i++) {
      const c = nextClus++;
      const off = dataOff + (c - 2) * SECTOR;
      const slice = data.subarray(i * SECTOR, Math.min(data.length, (i + 1) * SECTOR));
      img.set(slice, off);
      setFat(c, i + 1 < clusters ? c + 1 : 0xffff);
    }
    const ent = rootOff + rootPos;
    img.fill(0x20, ent, ent + 11);
    for (let i = 0; i < Math.min(8, name8.length); i++) img[ent + i] = name8.charCodeAt(i);
    for (let i = 0; i < Math.min(3, ext3.length); i++) img[ent + 8 + i] = ext3.charCodeAt(i);
    img[ent + 11] = 0x20;
    img[ent + 24] = 0x21;
    put16le(img, ent + 26, startClus);
    put32le(img, ent + 28, data.length);
    rootPos += 32;
  };

  // Volume label
  const vol = rootOff + rootPos;
  img.fill(0x20, vol, vol + 11);
  const vname = 'FREEDOOM030';
  for (let i = 0; i < vname.length; i++) img[vol + i] = vname.charCodeAt(i);
  img[vol + 11] = 0x08;
  rootPos += 32;

  const adpcmCache = buildDoomAdpcmCache(doomWad);
  addFile('DOOM', 'X', doomExe);
  addFile('DOOM', 'WAD', doomWad);
  addFile('DOOM_ADP', 'CAC', adpcmCache);

  return img;
}

/**
 * Builds a Human68k FAT16-formatted empty SCSI hard disk image (.hds).
 * Uses 1024-byte sectors (X68SCSI1 + X68K partition table + big-endian FAT16 BPB),
 * supporting up to ~63 MB in a single partition (default 40 MB).
 */
export function buildBlankScsiHdd(mb = 40, driverBytes = null, volName = 'USER-SCSI') {
  const clampedMb = Math.max(4, Math.min(63, Math.floor(mb)));
  const totalBlocks = clampedMb * 1024; // 1024-byte sectors
  const partBlocks = totalBlocks - PART_START_BLOCK;
  const spf = Math.ceil(((partBlocks + 2) * 2) / SECTOR);
  const img = new Uint8Array(totalBlocks * SECTOR);

  // 1. Sector 0 (0x0000): X68SCSI1 header
  const sig = 'X68SCSI1';
  for (let i = 0; i < sig.length; i++) img[i] = sig.charCodeAt(i);
  put16be(img, 8, SECTOR);
  put32be(img, 10, totalBlocks);

  // 2. Sector 2 (0x0800): X68K partition table
  const pt = 0x0800;
  img[pt] = 0x58; img[pt + 1] = 0x36; img[pt + 2] = 0x38; img[pt + 3] = 0x4b; // "X68K"
  put32be(img, pt + 4, totalBlocks);
  put32be(img, pt + 8, totalBlocks);
  const p0 = pt + 16;
  const pname = 'Human68k';
  for (let i = 0; i < pname.length; i++) img[p0 + i] = pname.charCodeAt(i);
  put32be(img, p0 + 8, PART_START_BLOCK);
  put32be(img, p0 + 12, partBlocks);

  // 3. Sector 3 (0x0c00): Human68k SCSI block driver (if available)
  if (driverBytes?.length) img.set(driverBytes, 0x0c00);

  // 4. Partition 0 at 0x8000: Human68k big-endian BPB at +0x0b
  const partOff = PART_START_BLOCK * SECTOR;
  img[partOff] = 0x60; img[partOff + 1] = 0x1e;
  const oem = 'Hudson so';
  for (let i = 0; i < oem.length; i++) img[partOff + 2 + i] = oem.charCodeAt(i);
  put16be(img, partOff + 0x0b, SECTOR);
  img[partOff + 0x0d] = 1; // SPC = 1
  img[partOff + 0x0e] = FATS;
  put16be(img, partOff + 0x0f, RESERVED);
  put16be(img, partOff + 0x11, ROOT_ENTRIES);
  put16be(img, partOff + 0x13, partBlocks);
  img[partOff + 0x15] = 0xf8; // media
  img[partOff + 0x16] = spf;

  // 4. FAT1 + FAT2 (big-endian FAT16)
  const fat1Off = partOff + RESERVED * SECTOR;
  const fat2Off = fat1Off + spf * SECTOR;
  const rootOff = fat1Off + FATS * spf * SECTOR;
  put16be(img, fat1Off, 0xf8ff);
  put16be(img, fat1Off + 2, 0xffff);
  put16be(img, fat2Off, 0xf8ff);
  put16be(img, fat2Off + 2, 0xffff);

  // 5. Volume label
  img.fill(0x20, rootOff, rootOff + 11);
  for (let i = 0; i < Math.min(11, volName.length); i++) img[rootOff + i] = volName.charCodeAt(i);
  img[rootOff + 11] = 0x08;

  return img;
}

/** Replaces AUTOEXEC.BAT on a 2HD FAT12 Human68k floppy image (must fit in 1 sector <= 1024 B). */
export function patchFloppyAutoexec(xdf, text) {
  const img = xdf.slice();
  const bps = img[11] | (img[12] << 8) || 1024;
  const spc = img[13] || 1;
  const res = img[14] | (img[15] << 8) || 1;
  const nfats = img[16] || 2;
  const roots = img[17] | (img[18] << 8) || 192;
  const spf = img[22] | (img[23] << 8) || 2;
  const rootStart = (res + nfats * spf) * bps;
  const dataStart = rootStart + roots * 32;
  const bytes = new TextEncoder().encode(text);
  for (let i = 0; i < roots * 32; i += 32) {
    const o = rootStart + i;
    if (img[o] === 0x00) break;
    let name = '';
    for (let j = 0; j < 11; j++) name += String.fromCharCode(img[o + j]);
    if (name.toUpperCase() === 'AUTOEXECBAT') {
      const clus = img[o + 26] | (img[o + 27] << 8);
      const dataOff = dataStart + (clus - 2) * spc * bps;
      img.fill(0, dataOff, dataOff + spc * bps);
      img.set(bytes.subarray(0, spc * bps), dataOff);
      put32le(img, o + 28, Math.min(bytes.length, spc * bps));
      break;
    }
  }
  return img;
}
