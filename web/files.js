// Archive extraction, compression and hashing with built-in browser APIs.

import { tr } from './i18n.js';
import { isLzh, lzhEntries, lzhExtract } from './lzh.js';

export const DISK_EXT = /\.(xdf|hdm|2hd|dim|d88|d68|88d)$/i;
export const HDD_EXT = /\.hdf$/i;
export const HDS_EXT = /\.hds$/i;
export const ANY_DISK_EXT = /\.(xdf|hdm|2hd|dim|d88|d68|88d|hdf|hds)$/i;
export const ROM_EXT = /^(ipl|cg)[\w-]*\.(dat|rom|bin|tmp)$/i;
const MAX_ENTRY = 4 << 20;
const maxEntry = (name) => (HDS_EXT.test(name) ? 900 << 20 : HDD_EXT.test(name) ? 64 << 20 : MAX_ENTRY);

export const isZip = (b) => b[0] === 0x50 && b[1] === 0x4b && b[2] === 3 && b[3] === 4;

async function pipe(bytes, stream, limit = Infinity) {
  const reader = new Blob([bytes]).stream().pipeThrough(stream).getReader();
  const parts = [];
  let len = 0;
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    len += value.length;
    if (len > limit) {
      reader.cancel();
      throw new Error(tr('データが大きすぎます'));
    }
    parts.push(value);
  }
  const out = new Uint8Array(len);
  let at = 0;
  for (const p of parts) { out.set(p, at); at += p.length; }
  return out;
}

export const gzip = (b) => pipe(b, new CompressionStream('gzip'));
export const gunzip = (b, limit) => pipe(b, new DecompressionStream('gzip'), limit);

function decodeName(b, utf8) {
  try {
    return new TextDecoder('utf-8', { fatal: true }).decode(b);
  } catch {
    return new TextDecoder(utf8 ? 'utf-8' : 'shift_jis').decode(b);
  }
}

export const isArchive = (b) => isZip(b) || isLzh(b);

/** Extracts the entries of a ZIP or LZH archive whose names match `want`. */
export async function unpack(bytes, want, limit) {
  if (isZip(bytes)) return unzip(bytes, want, limit);
  const broken = () => new Error(tr('LZH ファイルが壊れています'));
  let entries;
  try { entries = lzhEntries(bytes); } catch { throw broken(); }
  return entries.flatMap((e) => {
    const path = decodeName(e.dir) + decodeName(e.name).replaceAll('\\', '/');
    const name = path.split('/').pop();
    if (!want.test(name)) return [];
    let data = null;
    if (e.size <= maxEntry(name)) {
      try { data = lzhExtract(e); } catch { throw broken(); }
    }
    return [{ name, path, bytes: data }];
  });
}

/** Extracts the entries of a ZIP archive whose names match `want`. */
export async function unzip(bytes, want, limit) {
  const v = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  let end = bytes.length - 22;
  while (end >= 0 && v.getUint32(end, true) !== 0x06054b50) end--;
  if (end < 0) throw new Error(tr('ZIP ファイルが壊れています'));
  const count = v.getUint16(end + 10, true);
  let at = v.getUint32(end + 16, true);
  const files = [];
  for (let i = 0; i < count; i++) {
    if (v.getUint32(at, true) !== 0x02014b50) throw new Error(tr('ZIP ファイルが壊れています'));
    const flags = v.getUint16(at + 8, true), method = v.getUint16(at + 10, true);
    const packed = v.getUint32(at + 20, true), size = v.getUint32(at + 24, true);
    const nameLen = v.getUint16(at + 28, true);
    const local = v.getUint32(at + 42, true);
    const path = decodeName(bytes.subarray(at + 46, at + 46 + nameLen), flags & 0x800);
    at += 46 + nameLen + v.getUint16(at + 30, true) + v.getUint16(at + 32, true);
    const name = path.split('/').pop();
    if (!want.test(name) || name.startsWith('._') || path.startsWith('__MACOSX')) continue;
    const cap = limit ?? maxEntry(name);
    if (size > cap || (method !== 0 && method !== 8) || flags & 1) {
      files.push({ name, path, bytes: null });
      continue;
    }
    const start = local + 30 + v.getUint16(local + 26, true) + v.getUint16(local + 28, true);
    const data = bytes.subarray(start, start + packed);
    const out = method === 0 ? data.slice() : await pipe(data, new DecompressionStream('deflate-raw'), cap);
    files.push({ name, path, bytes: out });
  }
  return files;
}

export const byName = (a, b) => (a.path ?? a.name).localeCompare(b.path ?? b.name, undefined, { numeric: true, sensitivity: 'base' });

/** Identifies a disk by its original contents. */
export async function digest(bytes) {
  if (crypto.subtle) {
    const h = new Uint8Array(await crypto.subtle.digest('SHA-256', bytes));
    return [...h.subarray(0, 16)].map((b) => b.toString(16).padStart(2, '0')).join('');
  }
  // Plain HTTP pages have no SubtleCrypto.
  let a = 0xdeadbeef, b = 0x41c6ce57;
  for (const c of bytes) {
    a = Math.imul(a ^ c, 2654435761);
    b = Math.imul(b ^ c, 1597334677);
  }
  return `${bytes.length}-${(a >>> 0).toString(16)}-${(b >>> 0).toString(16)}`;
}

export function download(bytes, name) {
  const a = document.createElement('a');
  a.href = URL.createObjectURL(new Blob([bytes], { type: 'application/octet-stream' }));
  a.download = name;
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 10000);
}
