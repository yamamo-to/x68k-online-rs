// Hard disk images kept in browser storage.
// Each image has a record under `<kind>:<id>`, its compressed original under
// `<kind>b:<id>` and its changed chunks under `<kind>c:<id>/<index>`, so that
// saving rewrites only what changed. `kind` is `hdd` for SASI and `scsi` for SCSI.

import { store } from './store.js';
import { gzip, gunzip, digest, byName } from './files.js';

export const CHUNK = 16 << 10;

const kindOf = (key) => key.slice(0, key.indexOf(':'));
const idOf = (key) => key.slice(key.indexOf(':') + 1);
const baseKey = (key) => `${kindOf(key)}b:${idOf(key)}`;
const chunkKey = (key, i) => `${kindOf(key)}c:${idOf(key)}/${i}`;
const chunkLen = (size, i) => Math.min(CHUNK, size - i * CHUNK);

/** Splits records of a 4-byte index and a chunk into [index, bytes]. */
export function splitChanges(b, size) {
  const v = new DataView(b.buffer, b.byteOffset, b.byteLength), out = [];
  for (let at = 0; at + 4 <= b.length;) {
    const i = v.getUint32(at, true), n = chunkLen(size, i);
    if (n <= 0 || at + 4 + n > b.length) break;
    out.push([i, b.slice(at + 4, at + 4 + n)]);
    at += 4 + n;
  }
  return out;
}

export function joinChanges(changes) {
  const out = new Uint8Array(changes.reduce((n, [, c]) => n + 4 + c.length, 0));
  const v = new DataView(out.buffer);
  let at = 0;
  for (const [i, c] of changes) {
    v.setUint32(at, i, true);
    out.set(c, at + 4);
    at += 4 + c.length;
  }
  return out;
}

// An entry is { key, name, size, savedAt, blank, built, base, changes }.
// `base` is the original image (null when blank); it and `changes` are
// loaded on demand. Built images keep their base in memory and store only
// changed chunks in browser storage.
const entry = (key, r) => ({ key, name: r.name, size: r.size, savedAt: r.at ?? 0, blank: !!r.blank, built: !!r.built, baseHash: r.baseHash ?? '', base: null, changes: null });
const record = (h) => ({ name: h.name, size: h.size, at: h.savedAt, blank: h.blank, built: h.built, ...(h.baseHash ? { baseHash: h.baseHash } : {}) });

export async function listHdds(kind = 'hdd') {
  const keys = (await store.keys('disks').catch(() => [])).filter((k) => k.startsWith(`${kind}:`));
  const found = await Promise.all(keys.map(async (k) => {
    const r = await store.get('disks', k).catch(() => null);
    return r && !r.built && entry(k, r);
  }));
  return found.filter(Boolean).sort(byName);
}

export async function loadHdd(h) {
  if (h.changes) return h;
  const base = (h.blank || h.built) ? h.base : await gunzip(await store.get('disks', baseKey(h.key)), h.size);
  const prefix = chunkKey(h.key, '');
  const keys = (await store.keys('disks')).filter((k) => k.startsWith(prefix));
  const changes = new Map();
  await Promise.all(keys.map(async (k) => {
    const i = Number(k.slice(prefix.length)), c = await store.get('disks', k);
    if (c?.length === chunkLen(h.size, i)) changes.set(i, c);
  }));
  Object.assign(h, { base, changes });
  return h;
}

/** Registers an in-memory built image (e.g. assembled from bundled floppies) and loads its saved changes. */
export async function registerBuiltHdd(list, { key, name, bytes }) {
  const baseHash = await digest(bytes);
  const existing = list.find((h) => h.key === key);
  if (existing) {
    if (existing.baseHash && existing.baseHash !== baseHash) await clearChanges(existing, false);
    existing.base = bytes;
    existing.size = bytes.length;
    existing.baseHash = baseHash;
    existing.built = true;
    return loadHdd(existing);
  }
  const saved = await store.get('disks', key).catch(() => null);
  const stale = !!saved && (saved.size !== bytes.length || saved.baseHash !== baseHash);
  const h = entry(key, { name, size: bytes.length, at: stale ? 0 : (saved?.at ?? 0), built: true, baseHash });
  h.base = bytes;
  if (stale) await clearChanges(h, false);
  await loadHdd(h);
  list.push(h);
  list.sort(byName);
  return h;
}

/** Adds an image, or returns the one already kept. */
export async function importHdd(list, { name, bytes }) {
  const key = `${kindOfName(name)}:${await digest(bytes)}`;
  const known = list.find((h) => h.key === key);
  if (known) return { hdd: await loadHdd(known), kept: Promise.resolve() };
  const h = entry(key, { name, size: bytes.length });
  Object.assign(h, { base: bytes, changes: new Map() });
  return add(list, h, [[baseKey(key), await gzip(bytes)]]);
}

const kindOfName = (name) => (/\.hds$/i.test(name) ? 'scsi' : 'hdd');

export function createHdd(list, size, ext = 'hdf') {
  const stem = ext === 'hds' ? 'scsi' : 'hdd';
  let n = 1;
  while (list.some((h) => h.name === `${stem}${n}.${ext}`)) n++;
  const h = entry(`${stem === 'scsi' ? 'scsi' : 'hdd'}:new-${Date.now().toString(36)}`, { name: `${stem}${n}.${ext}`, size, blank: true });
  h.changes = new Map();
  return add(list, h, []);
}

/** Lists a new image. `kept` settles once it is stored. */
function add(list, h, puts) {
  list.push(h);
  list.sort(byName);
  return { hdd: h, kept: store.batch('disks', [...puts, [h.key, record(h)]], []) };
}

export const baseOf = (h) => h.base ?? new Uint8Array(h.size);
export const changesOf = (h) => joinChanges([...h.changes]);

export function imageOf(h) {
  const out = h.base ? h.base.slice() : new Uint8Array(h.size);
  for (const [i, c] of h.changes) out.set(c, i * CHUNK);
  return out;
}

function unchanged(h, i, c) {
  const at = i * CHUNK;
  if (!h.base) return c.every((v) => v === 0);
  for (let k = 0; k < c.length; k++) if (c[k] !== h.base[at + k]) return false;
  return true;
}

/** Records chunks written by the machine. */
export function saveHdd(h, bytes) {
  const puts = [], dels = [];
  for (const [i, c] of splitChanges(bytes, h.size)) {
    if (unchanged(h, i, c)) {
      if (h.changes.delete(i)) dels.push(chunkKey(h.key, i));
    } else {
      h.changes.set(i, c);
      puts.push([chunkKey(h.key, i), c]);
    }
  }
  if (!puts.length && !dels.length) return Promise.resolve();
  h.savedAt = h.changes.size ? Date.now() : 0;
  if (h.built && !h.changes.size) dels.push(h.key);
  else puts.push([h.key, record(h)]);
  return store.batch('disks', puts, dels);
}

/** Persists any 16 KB chunks that differ between `imageOf(h)` and `nextImage`. */
export function saveHddImage(h, nextImage) {
  const prev = imageOf(h);
  const diff = [];
  for (let i = 0; i * CHUNK < h.size; i++) {
    const off = i * CHUNK;
    const end = Math.min(off + CHUNK, h.size);
    let same = true;
    for (let j = off; j < end; j++) if (prev[j] !== nextImage[j]) { same = false; break; }
    if (!same) diff.push([i, nextImage.slice(off, end)]);
  }
  return diff.length ? saveHdd(h, joinChanges(diff)) : Promise.resolve();
}

async function clearChanges(h, drop) {
  const prefix = chunkKey(h.key, '');
  const keys = (await store.keys('disks')).filter((k) => k.startsWith(prefix));
  h.savedAt = 0;
  if (h.changes) h.changes = new Map();
  return (drop || h.built) ? store.batch('disks', [], [...keys, h.key, baseKey(h.key)]) : store.batch('disks', [[h.key, record(h)]], keys);
}

export const revertHdd = (h) => clearChanges(h, false);
export const deleteHdd = (h) => clearChanges(h, true);
