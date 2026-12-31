// Browser storage: IndexedDB for binary data, localStorage for settings.

const STORES = ['roms', 'disks', 'states'];
let db;

function open() {
  db ??= new Promise((resolve, reject) => {
    const req = indexedDB.open('x68k-rs', 1);
    req.onupgradeneeded = () => STORES.forEach((s) => req.result.createObjectStore(s));
    req.onsuccess = () => resolve(req.result);
    req.onerror = () => reject(req.error);
  });
  return db;
}

async function tx(store, mode, f) {
  const t = (await open()).transaction(store, mode);
  const req = f(t.objectStore(store));
  return new Promise((resolve, reject) => {
    t.oncomplete = () => resolve(req.result);
    t.onerror = t.onabort = () => reject(t.error ?? req.error);
  });
}

export const store = {
  get: (s, k) => tx(s, 'readonly', (o) => o.get(k)),
  put: (s, k, v) => tx(s, 'readwrite', (o) => o.put(v, k)),
  del: (s, k) => tx(s, 'readwrite', (o) => o.delete(k)),
  batch: (s, puts, dels) => tx(s, 'readwrite', (o) => {
    for (const k of dels) o.delete(k);
    for (const [k, v] of puts) o.put(v, k);
    return {};
  }),
  keys: (s) => tx(s, 'readonly', (o) => o.getAllKeys()),
};

export function pref(key, fallback) {
  try {
    return JSON.parse(localStorage.getItem('x68k-rs-' + key)) ?? fallback;
  } catch {
    return fallback;
  }
}

export function setPref(key, value) {
  try {
    localStorage.setItem('x68k-rs-' + key, JSON.stringify(value));
  } catch {}
}
