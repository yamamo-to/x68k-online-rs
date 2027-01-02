// Human68k FAT12 (2HD floppy) and FAT16 (SASI HDF / SCSI HDS) reader &
// transfer floppy builder for exchanging files between the browser and X68000.

const FLOPPY_SIZE = 1261568; // 77 tracks * 2 heads * 8 sectors * 1024 B
const SECTOR = 1024;
const ROOT_ENTRIES = 192;
const SPF_2HD = 2;

const u16le = (b, o) => b[o] | (b[o + 1] << 8);
const u32le = (b, o) => (b[o] | (b[o + 1] << 8) | (b[o + 2] << 16) | (b[o + 3] << 24)) >>> 0;
const u16be = (b, o) => (b[o] << 8) | b[o + 1];
const u32be = (b, o) => ((b[o] << 24) | (b[o + 1] << 16) | (b[o + 2] << 8) | b[o + 3]) >>> 0;
const put16be = (b, o, v) => { b[o] = (v >> 8) & 0xff; b[o + 1] = v & 0xff; };
const put16le = (b, o, v) => { b[o] = v & 0xff; b[o + 1] = (v >> 8) & 0xff; };
const put32le = (b, o, v) => {
  b[o] = v & 0xff; b[o + 1] = (v >> 8) & 0xff;
  b[o + 2] = (v >> 16) & 0xff; b[o + 3] = (v >>> 24) & 0xff;
};

const sjisDec = (() => {
  try { return new TextDecoder('shift_jis'); } catch { return new TextDecoder('latin1'); }
})();

function decodeName(raw32) {
  // Human68k 18+3 filename: bytes 0..8 (space-padded) + bytes 12..22 (NUL-padded) + '.' + bytes 8..11 (space-padded)
  let baseEnd = 8;
  while (baseEnd > 0 && raw32[baseEnd - 1] === 0x20) baseEnd--;
  let ext2End = 0;
  while (ext2End < 10 && raw32[12 + ext2End] !== 0x00 && raw32[12 + ext2End] !== 0x20) ext2End++;
  let extEnd = 3;
  while (extEnd > 0 && raw32[8 + extEnd - 1] === 0x20) extEnd--;

  const stemBytes = new Uint8Array(baseEnd + ext2End);
  stemBytes.set(raw32.subarray(0, baseEnd), 0);
  if (ext2End > 0) stemBytes.set(raw32.subarray(12, 12 + ext2End), baseEnd);
  const stem = sjisDec.decode(stemBytes);
  const ext = extEnd > 0 ? sjisDec.decode(raw32.subarray(8, 8 + extEnd)) : '';
  return ext ? `${stem}.${ext}` : stem;
}

function readFatFs(img, { fatStart, rootStart, rootEntries, dataStart, clusterSize, isFat16, bigEndianFat }) {
  const nextCluster = (c) => {
    if (isFat16) {
      const off = fatStart + c * 2;
      if (off + 2 > img.length) return 0xffff;
      return bigEndianFat ? u16be(img, off) : u16le(img, off);
    }
    const off = fatStart + ((c * 3) >> 1);
    if (off + 2 > img.length) return 0xfff;
    const val = img[off] | (img[off + 1] << 8);
    return (c & 1) ? (val >> 4) : (val & 0xfff);
  };
  const eof = isFat16 ? 0xfff8 : 0xff8;

  const readChain = (start, limit) => {
    const chunks = [];
    let c = start, total = 0;
    const seen = new Set();
    while (c >= 2 && c < eof && !seen.has(c)) {
      seen.add(c);
      const off = dataStart + (c - 2) * clusterSize;
      if (off < 0 || off + clusterSize > img.length) break;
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

  let label = '';
  const readDir = (buf, depth = 0) => {
    if (depth > 8) return [];
    const entries = [];
    for (let i = 0; i + 32 <= buf.length; i += 32) {
      const b0 = buf[i];
      if (b0 === 0x00) break;
      if (b0 === 0xe5) continue;
      const attr = buf[i + 11];
      const raw = buf.subarray(i, i + 32);
      if (attr & 0x08) {
        if (depth === 0 && !label) {
          let end = 11;
          while (end > 0 && raw[end - 1] === 0x20) end--;
          label = sjisDec.decode(raw.subarray(0, end));
        }
        continue;
      }
      const name = decodeName(raw);
      if (!name || name === '.' || name === '..') continue;
      const clus = u16le(raw, 26);
      const size = u32le(raw, 28);
      if (attr & 0x10) {
        entries.push({
          dir: true,
          name,
          size: 0,
          children: clus >= 2 ? readDir(readChain(clus, null), depth + 1) : [],
        });
      } else {
        entries.push({
          dir: false,
          name,
          size,
          read: () => (size === 0 || clus < 2 ? new Uint8Array(0) : readChain(clus, size)),
        });
      }
    }
    entries.sort((a, b) => (a.dir !== b.dir ? (a.dir ? -1 : 1) : a.name.localeCompare(b.name, undefined, { numeric: true, sensitivity: 'base' })));
    return entries;
  };

  const tree = readDir(img.subarray(rootStart, rootStart + rootEntries * 32), 0);
  return { label, tree };
}

function inspectHumanPartition(img, partOff, bpbOff) {
  if (partOff + bpbOff + 12 > img.length) return null;
  const bps = u16be(img, partOff + bpbOff);
  const spc = img[partOff + bpbOff + 2];
  const nfats = img[partOff + bpbOff + 3];
  const res = u16be(img, partOff + bpbOff + 4);
  const roots = u16be(img, partOff + bpbOff + 6);
  const tot = u16be(img, partOff + bpbOff + 8);
  const spf = img[partOff + bpbOff + 11];
  if ((bps !== 512 && bps !== 1024) || spc === 0 || spc > 16 || nfats === 0 || nfats > 2 || roots === 0 || spf === 0) {
    return null;
  }
  const fatStart = partOff + res * bps;
  const fatBytes = spf * bps;
  const rootStart = fatStart + nfats * fatBytes;
  const dataStart = rootStart + roots * 32;
  if (dataStart >= img.length) return null;
  const dataClusters = Math.floor((Math.max(tot, 0) - res - nfats * spf - (roots * 32) / bps) / spc);
  const isFat16 = dataClusters >= 4085 || spf >= 16;
  const clusterSize = spc * bps;
  const maxClus = Math.min(
    Math.floor((img.length - dataStart) / clusterSize) + 2,
    Math.floor(fatBytes / 2),
  );
  return {
    fatStart,
    fatBytes,
    nfats,
    rootStart,
    rootEntries: roots,
    dataStart,
    clusterSize,
    maxClus,
    isFat16,
    bigEndianFat: true,
  };
}

function locateHumanPartition(img) {
  if (!img || img.length < 4096) return null;
  if (img.length >= 0x9000 &&
      img[0] === 0x58 && img[1] === 0x36 && img[2] === 0x38 && img[3] === 0x53 &&
      img[0x800] === 0x58 && img[0x801] === 0x36 && img[0x802] === 0x38 && img[0x803] === 0x4b) {
    const blkSize = u16be(img, 8) || 1024;
    const partStart = (u32be(img, 0x818) & 0x00ffffff) * blkSize;
    return inspectHumanPartition(img, partStart, 0x0b) || inspectHumanPartition(img, partStart, 0x12);
  }
  for (const ptOff of [0x400, 0x800]) {
    if (img.length >= ptOff + 0x200 &&
        img[ptOff] === 0x58 && img[ptOff + 1] === 0x36 && img[ptOff + 2] === 0x38 && img[ptOff + 3] === 0x4b) {
      const partStart = (u32be(img, ptOff + 0x18) & 0x00ffffff) * 256;
      const fs = inspectHumanPartition(img, partStart, 0x12) || inspectHumanPartition(img, partStart, 0x0b);
      if (fs) return fs;
    }
  }
  return null;
}

/** Parses a Human68k FAT12 floppy (.xdf) or FAT16 SASI (.hdf) / SCSI (.hds) image. */
export function parseFatImage(img) {
  if (!img || img.length < 4096) return null;

  const hddFs = locateHumanPartition(img);
  if (hddFs) {
    const { label, tree } = readFatFs(img, hddFs);
    return { kind: hddFs.isFat16 ? 'fat16' : 'fat12', label, tree };
  }

  // 3. 2HD FAT12 floppy (.xdf / 1.2MB)
  const bps = u16le(img, 11);
  const spc = img[13];
  const res = u16le(img, 14);
  const nfats = img[16];
  const roots = u16le(img, 17);
  const spf = u16le(img, 22);
  if ((bps === 512 || bps === 1024) && spc >= 1 && spc <= 8 && nfats >= 1 && nfats <= 2 && roots >= 16 && spf >= 1) {
    const fatStart = res * bps;
    const rootStart = (res + nfats * spf) * bps;
    const dataStart = rootStart + roots * 32;
    if (dataStart < img.length) {
      const { label, tree } = readFatFs(img, {
        fatStart,
        rootStart,
        rootEntries: roots,
        dataStart,
        clusterSize: spc * bps,
        isFat16: false,
        bigEndianFat: false,
      });
      return { kind: 'fat12', label, tree };
    }
  }
  return null;
}

/** Sanitizes a host filename into a Human68k 18.3 ASCII directory entry. */
function encodeHumanName(filename) {
  const clean = filename
    .replace(/.*[\\/]/, '')
    .replace(/[^\x21-\x7e]/g, '_')
    .replace(/[\\/:*?"<>|]/g, '_');
  const dot = clean.lastIndexOf('.');
  let stem = (dot > 0 ? clean.slice(0, dot) : clean).replace(/\./g, '_').toUpperCase();
  let ext = (dot > 0 ? clean.slice(dot + 1) : '').toUpperCase();
  if (!stem) stem = 'FILE';
  stem = stem.slice(0, 18);
  ext = ext.slice(0, 3);
  return { stem, ext, display: ext ? `${stem}.${ext}` : stem };
}

/** Maximum payload capacity of a 2HD transfer floppy in bytes (~1.21 MB). */
export const TRANSFER_FLOPPY_CAPACITY = FLOPPY_SIZE - (1 + 2 * SPF_2HD + (ROOT_ENTRIES * 32) / SECTOR) * SECTOR;

/** Builds a 2HD FAT12 floppy (.xdf) containing the given `{ name, bytes }` files. */
export function buildTransferFloppy(files) {
  const img = new Uint8Array(FLOPPY_SIZE);

  // Boot sector (standard X68000 2HD FAT12 BPB)
  img[0] = 0xeb; img[1] = 0xfe; img[2] = 0x90;
  const oem = 'X68K-XFR';
  for (let i = 0; i < oem.length; i++) img[3 + i] = oem.charCodeAt(i);
  put16le(img, 11, SECTOR);
  img[13] = 1; // SPC
  put16le(img, 14, 1); // reserved
  img[16] = 2; // FATs
  put16le(img, 17, ROOT_ENTRIES);
  put16le(img, 19, FLOPPY_SIZE / SECTOR); // 1232 sectors
  img[21] = 0xfe; // 2HD media descriptor
  put16le(img, 22, SPF_2HD);
  put16le(img, 24, 8); // sectors/track
  put16le(img, 26, 2); // heads
  img[510] = 0x55; img[511] = 0xaa;

  const fat1Off = SECTOR;
  const fat2Off = fat1Off + SPF_2HD * SECTOR;
  const rootOff = fat2Off + SPF_2HD * SECTOR;
  const dataOff = rootOff + ROOT_ENTRIES * 32;
  const maxClus = Math.floor((FLOPPY_SIZE - dataOff) / SECTOR) + 2;

  const setFat12 = (c, v) => {
    for (const base of [fat1Off, fat2Off]) {
      const off = base + ((c * 3) >> 1);
      if (c & 1) {
        img[off] = (img[off] & 0x0f) | ((v & 0x0f) << 4);
        img[off + 1] = (v >> 4) & 0xff;
      } else {
        img[off] = v & 0xff;
        img[off + 1] = (img[off + 1] & 0xf0) | ((v >> 8) & 0x0f);
      }
    }
  };
  setFat12(0, 0xffe);
  setFat12(1, 0xfff);

  // Volume label
  img.fill(0x20, rootOff, rootOff + 11);
  const vol = 'TRANSFER';
  for (let i = 0; i < vol.length; i++) img[rootOff + i] = vol.charCodeAt(i);
  img[rootOff + 11] = 0x08;

  // Deduplicate by encoded name (last wins)
  const unique = new Map();
  for (const f of files) {
    const enc = encodeHumanName(f.name);
    unique.set(enc.display, { ...enc, bytes: f.bytes });
  }

  let rootIdx = 1;
  let nextClus = 2;
  const now = new Date();
  const dosDate = (((Math.max(1980, now.getFullYear()) - 1980) & 0x7f) << 9) | (((now.getMonth() + 1) & 0x0f) << 5) | (now.getDate() & 0x1f);
  const dosTime = ((now.getHours() & 0x1f) << 11) | ((now.getMinutes() & 0x3f) << 5) | ((now.getSeconds() >> 1) & 0x1f);

  for (const item of unique.values()) {
    if (rootIdx >= ROOT_ENTRIES) throw new Error('too many files');
    const need = item.bytes.length === 0 ? 0 : Math.ceil(item.bytes.length / SECTOR);
    if (nextClus + need > maxClus) throw new Error('floppy full');
    const startClus = need === 0 ? 0 : nextClus;
    for (let i = 0; i < need; i++) {
      const c = nextClus++;
      const off = dataOff + (c - 2) * SECTOR;
      img.set(item.bytes.subarray(i * SECTOR, Math.min(item.bytes.length, (i + 1) * SECTOR)), off);
      setFat12(c, i + 1 < need ? c + 1 : 0xfff);
    }
    const o = rootOff + rootIdx * 32;
    img.fill(0x20, o, o + 11);
    for (let i = 0; i < Math.min(8, item.stem.length); i++) img[o + i] = item.stem.charCodeAt(i);
    for (let i = 8; i < item.stem.length; i++) img[o + 12 + (i - 8)] = item.stem.charCodeAt(i);
    for (let i = 0; i < item.ext.length; i++) img[o + 8 + i] = item.ext.charCodeAt(i);
    img[o + 11] = 0x20;
    put16le(img, o + 22, dosTime);
    put16le(img, o + 24, dosDate);
    put16le(img, o + 26, startClus);
    put32le(img, o + 28, item.bytes.length);
    rootIdx++;
  }

  return img;
}

/**
 * Writes `{ name, bytes }` files into the root directory of a Human68k FAT16
 * SASI (.hdf) or SCSI (.hds) image, returning a new updated Uint8Array.
 * Existing files with the same 18.3 name are cleanly overwritten.
 */
export function writeFilesToFat16Image(srcImg, files) {
  const fs = locateHumanPartition(srcImg);
  if (!fs || !fs.isFat16) throw new Error('not fat16');

  const img = srcImg.slice();
  const { fatStart, fatBytes, nfats, rootStart, rootEntries, dataStart, clusterSize, maxClus, bigEndianFat } = fs;
  const getFat = (c) => {
    const off = fatStart + c * 2;
    return bigEndianFat ? u16be(img, off) : u16le(img, off);
  };
  const setFat = (c, v) => {
    for (let f = 0; f < nfats; f++) {
      const off = fatStart + f * fatBytes + c * 2;
      if (bigEndianFat) put16be(img, off, v);
      else put16le(img, off, v);
    }
  };
  const freeChain = (start) => {
    let c = start;
    const seen = new Set();
    while (c >= 2 && c < 0xfff8 && !seen.has(c)) {
      seen.add(c);
      const next = getFat(c);
      setFat(c, 0);
      c = next;
    }
  };

  const now = new Date();
  const dosDate = (((Math.max(1980, now.getFullYear()) - 1980) & 0x7f) << 9) | (((now.getMonth() + 1) & 0x0f) << 5) | (now.getDate() & 0x1f);
  const dosTime = ((now.getHours() & 0x1f) << 11) | ((now.getMinutes() & 0x3f) << 5) | ((now.getSeconds() >> 1) & 0x1f);

  let searchStart = 2;
  const allocClusters = (count) => {
    const out = [];
    for (let c = searchStart; c < maxClus && out.length < count; c++) {
      if (getFat(c) === 0) out.push(c);
    }
    if (out.length < count) {
      for (let c = 2; c < searchStart && out.length < count; c++) {
        if (getFat(c) === 0) out.push(c);
      }
    }
    if (out.length < count) throw new Error('disk full');
    searchStart = out[out.length - 1] + 1;
    if (searchStart >= maxClus) searchStart = 2;
    return out;
  };

  for (const f of files) {
    const enc = encodeHumanName(f.name);
    let slotIdx = -1;
    let firstFree = -1;
    for (let i = 0; i < rootEntries; i++) {
      const o = rootStart + i * 32;
      const b0 = img[o];
      if (b0 === 0x00) {
        if (firstFree < 0) firstFree = i;
        break;
      }
      if (b0 === 0xe5) {
        if (firstFree < 0) firstFree = i;
        continue;
      }
      const attr = img[o + 11];
      if (attr & 0x18) continue; // skip volume label and directories
      if (decodeName(img.subarray(o, o + 32)).toUpperCase() === enc.display) {
        slotIdx = i;
        freeChain(u16le(img, o + 26));
        break;
      }
    }
    if (slotIdx < 0) slotIdx = firstFree;
    if (slotIdx < 0) throw new Error('too many files');

    const need = f.bytes.length === 0 ? 0 : Math.ceil(f.bytes.length / clusterSize);
    const clusList = need > 0 ? allocClusters(need) : [];
    for (let i = 0; i < clusList.length; i++) {
      const c = clusList[i];
      const off = dataStart + (c - 2) * clusterSize;
      img.fill(0, off, off + clusterSize);
      img.set(f.bytes.subarray(i * clusterSize, Math.min(f.bytes.length, (i + 1) * clusterSize)), off);
      setFat(c, i + 1 < clusList.length ? clusList[i + 1] : 0xffff);
    }

    const o = rootStart + slotIdx * 32;
    img.fill(0, o, o + 32);
    img.fill(0x20, o, o + 11);
    for (let i = 0; i < Math.min(8, enc.stem.length); i++) img[o + i] = enc.stem.charCodeAt(i);
    for (let i = 8; i < enc.stem.length; i++) img[o + 12 + (i - 8)] = enc.stem.charCodeAt(i);
    for (let i = 0; i < enc.ext.length; i++) img[o + 8 + i] = enc.ext.charCodeAt(i);
    img[o + 11] = 0x20;
    put16le(img, o + 22, dosTime);
    put16le(img, o + 24, dosDate);
    put16le(img, o + 26, clusList[0] ?? 0);
    put32le(img, o + 28, f.bytes.length);
  }

  return img;
}
