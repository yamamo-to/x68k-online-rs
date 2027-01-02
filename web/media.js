// FDD, SASI HDD, and SCSI disk state, persistence, and mounting.

import { tr } from './i18n.js';
import { store, pref, setPref } from './store.js';
import { HDD_EXT, HDS_EXT, ANY_DISK_EXT, isArchive, unpack, byName, digest } from './files.js';
import { listHdds, loadHdd, importHdd, createHdd, baseOf, changesOf, imageOf, saveHdd, saveHddImage, deleteHdd } from './hdd.js';
import { SASI_10MB, SASI_20MB, SASI_40MB, buildBlankSasiHdd } from './sasi-build.js';
import { buildBlankScsiHdd } from './scsi-build.js';
import { $, closePanel } from './ui.js';

const same = (a, b) => a.length === b.length && a.every((v, i) => v === b[i]);

export const isBlankKey = (key) => /^(blank:|game:.*\/blank\/)/.test(key);
export const blankDisk = (key, r) => ({ key, name: r.name, original: null, bytes: r.bytes, savedAt: r.at ?? 0, blank: true });

/**
 * host: { core, running, game, label, status, notify, refreshSetup, start, read }
 */
export function createMedia(host) {
  let set = [];
  const disks = [null, null];
  let hdds = [];
  const mounted = Array(16).fill(null);
  let scsis = [];
  const mountedScsi = Array(7).fill(null);
  let fastLoad = pref('fast-load', true) !== false;
  let hddDirty = false;
  let flushing = null;

  const hasHdd = () => mounted.some(Boolean) || mountedScsi.some(Boolean);
  const hddSlot = (h) => mounted.indexOf(h);
  const scsiSlot = (h) => mountedScsi.indexOf(h);
  const saveFailed = (err) => host.status(tr('ディスクを保存できませんでした: {0}', err?.message ?? err), true);
  const storeDisk = (d) => store.put('disks', d.key, { name: d.name, bytes: d.bytes, at: d.savedAt, ...(d.blank && { blank: true }) });
  const blankPrefix = () => (host.game() ? `game:${host.game().id}/blank/` : 'blank:');
  const hddPref = (g = host.game()) => (g ? `hdd:game:${g.id}` : 'hdd');
  const scsiPref = (g = host.game()) => (g ? `scsi:game:${g.id}` : 'scsi');
  const isHdd = (f) => HDD_EXT.test(f.name) && !!f.bytes && f.bytes.length >= (1 << 20) && f.bytes.length <= (64 << 20) && (f.bytes.length & 255) === 0;
  const isScsi = (f) => HDS_EXT.test(f.name) && !!f.bytes && f.bytes.length >= (1 << 20) && f.bytes.length <= (900 << 20) && (f.bytes.length & 255) === 0;

  function showDrive(d) {
    host.label(`disk${d}`, disks[d] ? tr('ドライブ {0}: {1}', d, disks[d].name) : tr('ドライブ {0}', d), !!disks[d]);
    $(`eject${d}`).disabled = !disks[d];
    $('open-files').disabled = !host.core();
    host.refreshSetup();
  }

  function showHdd() {
    const items = [
      ...mounted.flatMap((h, i) => h ? [{ id: `HD${i}`, name: h.name }] : []),
      ...mountedScsi.flatMap((h, i) => h ? [{ id: `SC${i}`, name: h.name }] : []),
    ];
    $('hdd').hidden = !items.length;
    if (!items.length) {
      $('hdd').textContent = $('hdd').title = '';
    } else if (items.length === 1) {
      $('hdd').textContent = $('hdd').title = tr('HDD: {0}', `${items[0].id} ${items[0].name}`);
    } else {
      $('hdd').textContent = tr('HDD: {0}', items.map((x) => x.id).join(', '));
      $('hdd').title = items.map((x) => `${x.id}: ${x.name}`).join('\n');
    }
    host.refreshSetup();
  }

  async function supported(bytes) {
    if (!bytes || bytes.length > 4 << 20) return false;
    return host.core().diskSupported(bytes);
  }

  /** Expands archives and orders the disks inside. */
  async function expand(files, want = ANY_DISK_EXT) {
    const out = [];
    for (const f of files) {
      if (isArchive(f.bytes)) {
        const inner = (await unpack(f.bytes, want)).sort(byName);
        if (!inner.length) {
          // HUMAN302.LZH holds loose files; the disk image is in HUMN302I.LZH.
          if (/^human302\.lzh$/i.test(f.name)) throw new Error(tr('HUMAN302.LZH にはディスクイメージが入っていません。HUMN302I.LZH を選んでください'));
          throw new Error(tr('{0} にディスクが入っていません', f.name));
        }
        out.push(...inner);
      } else out.push(f);
    }
    return out;
  }

  async function makeDisk({ name, bytes }, prefix) {
    const key = prefix ? `${prefix}/${name}` : `file:${await digest(bytes)}`;
    const known = set.find((d) => d.key === key);
    if (known) return known;
    const disk = { key, name, original: bytes, bytes, savedAt: 0 };
    const saved = await store.get('disks', key).catch(() => null);
    if (saved && await supported(saved.bytes)) Object.assign(disk, { bytes: saved.bytes, savedAt: saved.at });
    return disk;
  }

  function persist(disk, bytes) {
    if (same(disk.bytes, bytes)) return Promise.resolve();
    disk.bytes = bytes;
    const clean = disk.original && same(disk.original, bytes);
    disk.savedAt = clean ? 0 : Date.now();
    const op = clean ? store.del('disks', disk.key) : storeDisk(disk);
    return op.catch(saveFailed);
  }

  async function loadBlanks() {
    const prefix = blankPrefix();
    const keys = (await store.keys('disks').catch(() => [])).filter((k) => k.startsWith(prefix));
    const found = await Promise.all(keys.map(async (k) => [k, await store.get('disks', k).catch(() => null)]));
    if (prefix !== blankPrefix()) return;
    const fresh = [];
    for (const [k, r] of found) {
      if (r && !set.some((d) => d.key === k) && await supported(r.bytes)) fresh.push(blankDisk(k, r));
    }
    set.push(...fresh.sort(byName));
  }

  async function createBlank() {
    await loadBlanks();
    let n = 1;
    while (set.some((d) => d.name === `userdisk${n}.xdf`)) n++;
    const bytes = await host.core().blankDisk();
    const disk = blankDisk(`${blankPrefix()}${Date.now().toString(36)}`, { name: `userdisk${n}.xdf`, bytes });
    set.push(disk);
    await storeDisk(disk).catch(saveFailed);
    const free = !disks[1] ? 1 : !disks[0] ? 0 : -1;
    if (free >= 0) {
      await insert(free, disk);
      closePanel();
      host.notify(tr('{0} を作ってドライブ {1} に入れました', disk.name, free));
    } else {
      openDisks(tr('{0} を作りました。入れるドライブを選んでください。', disk.name));
    }
  }

  async function deleteBlank(disk) {
    const at = disks.indexOf(disk);
    if (at >= 0) await eject(at);
    await flushDisks();
    set = set.filter((d) => d !== disk);
    await store.del('disks', disk.key).catch(saveFailed);
    openDisks();
  }

  async function rememberedHdd(g, fallback = null) {
    const saved = pref(hddPref(g), null);
    if (saved === null) return fallback ? [fallback] : [];
    const keys = String(saved).split(',').filter(Boolean);
    const loaded = (await Promise.all(keys.map(async (key) => {
      const h = hdds.find((e) => e.key === key);
      return h ? loadHdd(h).catch(() => null) : null;
    }))).filter(Boolean);
    if (fallback && loaded.length && !loaded.includes(fallback)) return [fallback, ...loaded];
    return loaded;
  }

  function rememberHdd() {
    setPref(hddPref(), mounted.filter(Boolean).map((h) => h.key).join(','));
    showHdd();
  }

  function hddStartList() {
    return mounted.flatMap((h, slot) => (h ? [{ slot, base: baseOf(h), changes: changesOf(h) }] : []));
  }

  function scsiStartList() {
    return mountedScsi.flatMap((h, id) => (h ? [{ id, base: baseOf(h), changes: changesOf(h) }] : []));
  }

  async function setHddSlot(h, targetSlot, message) {
    const cur = hddSlot(h);
    if (cur === targetSlot) return;
    if (targetSlot >= 0) {
      try { await loadHdd(h); } catch { openDisks(tr('{0} を読み込めませんでした', h.name)); return; }
    }
    await flushDisks();
    if (cur >= 0) mounted[cur] = null;
    if (targetSlot >= 0 && targetSlot < mounted.length) {
      const prev = mounted[targetSlot];
      mounted[targetSlot] = h;
      if (prev && cur >= 0) mounted[cur] = prev;
    }
    rememberHdd();
    showHdd();
    if (host.running()) hddDirty = true;
    openDisks(message ?? (targetSlot >= 0
      ? tr('{0} を HD{1} に設定しました', h.name, targetSlot)
      : tr('{0} を外しました', h.name)));
  }

  async function attachHdd(h, message) {
    if (!h) {
      await flushDisks();
      mounted.fill(null);
      rememberHdd();
      if (host.running()) hddDirty = true;
      openDisks(message);
      return;
    }
    const existing = hddSlot(h);
    if (existing >= 0) { openDisks(message); return; }
    const slot = mounted.indexOf(null);
    if (slot < 0) { openDisks(tr('ハードディスクは 16 台まで接続できます')); return; }
    await setHddSlot(h, slot, message);
  }

  async function detachHdd(h, message) {
    await setHddSlot(h, -1, message);
  }

  async function addHdd(f) {
    const { hdd: h, kept } = await importHdd(hdds, f);
    await kept.catch(saveFailed);
    return h;
  }

  async function newHdd(mb = 40, targetSlot = -1) {
    let n = 1;
    while (hdds.some((e) => e.name === `hdd${n}.hdf`)) n++;
    const size = mb === 10 ? SASI_10MB : mb === 20 ? SASI_20MB : SASI_40MB;
    const bytes = buildBlankSasiHdd(size);
    const { hdd: h, kept } = await importHdd(hdds, { name: `hdd${n}.hdf`, bytes });
    await kept.catch(saveFailed);
    const slot = targetSlot >= 0 && targetSlot < mounted.length ? targetSlot : mounted.indexOf(null);
    if (slot < 0) { openDisks(tr('ハードディスクは 16 台まで接続できます')); return -1; }
    await setHddSlot(h, slot, tr('{0} を HD{1} に追加しました（Human68k フォーマット済み）', h.name, slot));
    return slot;
  }

  async function pickHdd(f, targetSlot = -1) {
    try {
      const all = await expand([{ name: f.name, bytes: await host.read(f) }]);
      const found = all.find(isHdd);
      if (!found) { openDisks(tr('{0} は SASI のハードディスク（.hdf、64MB まで）ではありません', all[0].name)); return -1; }
      const h = await addHdd(found);
      const slot = targetSlot >= 0 && targetSlot < mounted.length ? targetSlot : mounted.indexOf(null);
      if (slot < 0) { openDisks(tr('ハードディスクは 16 台まで接続できます')); return -1; }
      await setHddSlot(h, slot);
      return slot;
    } catch (err) {
      openDisks(err.message);
      return -1;
    }
  }

  async function changeHdd(h, op) {
    await flushDisks();
    await op(h).catch(saveFailed);
    if (op === deleteHdd) {
      hdds = hdds.filter((e) => e !== h);
      if (hddSlot(h) >= 0) { await detachHdd(h); return; }
    } else if (hddSlot(h) >= 0 && host.running()) {
      hddDirty = true;
      openDisks(tr('{0} を元に戻しました', h.name));
      return;
    }
    openDisks();
  }

  async function rememberedScsi(g, fallback = []) {
    const saved = pref(scsiPref(g), null);
    if (saved === null) return fallback;
    const keys = String(saved).split(',').filter(Boolean);
    const loaded = (await Promise.all(keys.map(async (key) => {
      const h = scsis.find((e) => e.key === key);
      return h ? loadHdd(h).catch(() => null) : null;
    }))).filter(Boolean);
    const built = fallback[0];
    if (built && loaded.length && !loaded.includes(built)) return [built, ...loaded];
    return loaded;
  }

  function rememberScsi() {
    setPref(scsiPref(), mountedScsi.filter(Boolean).map((h) => h.key).join(','));
    showHdd();
  }

  async function setScsiSlot(h, targetId, message) {
    const cur = scsiSlot(h);
    if (cur === targetId) return;
    if (targetId >= 0) {
      try { await loadHdd(h); } catch { openDisks(tr('{0} を読み込めませんでした', h.name)); return; }
    }
    await flushDisks();
    if (cur >= 0) mountedScsi[cur] = null;
    if (targetId >= 0 && targetId < mountedScsi.length) {
      const prev = mountedScsi[targetId];
      mountedScsi[targetId] = h;
      if (prev && cur >= 0) mountedScsi[cur] = prev;
    }
    rememberScsi();
    showHdd();
    if (host.running()) hddDirty = true;
    openDisks(message ?? (targetId >= 0
      ? tr('{0} を SC{1} に設定しました', h.name, targetId)
      : tr('{0} を外しました', h.name)));
  }

  async function attachScsi(h, message) {
    if (!h) return;
    if (scsiSlot(h) >= 0) { openDisks(message); return; }
    const id = mountedScsi.indexOf(null);
    if (id < 0) { openDisks(tr('SCSI ディスクは 7 台まで接続できます')); return; }
    await setScsiSlot(h, id, message);
  }

  async function detachScsi(h) {
    await setScsiSlot(h, -1);
  }

  async function addScsi(f) {
    const { hdd: h, kept } = await importHdd(scsis, f);
    await kept.catch(saveFailed);
    return h;
  }

  let cachedScsiDriver = null;
  async function loadScsiDriver() {
    if (cachedScsiDriver) return cachedScsiDriver;
    const drv = await host.scsiDriver?.().catch(() => null);
    if (drv?.length) cachedScsiDriver = drv;
    return cachedScsiDriver;
  }

  async function newScsi(mb = 40, targetId = -1) {
    let n = 1;
    while (scsis.some((e) => e.name === `scsi${n}.hds`)) n++;
    const drv = await loadScsiDriver();
    const bytes = drv ? buildBlankScsiHdd(mb, drv) : new Uint8Array(Math.max(4, Math.min(63, Math.floor(mb))) << 20);
    const { hdd: h, kept } = await importHdd(scsis, { name: `scsi${n}.hds`, bytes });
    await kept.catch(saveFailed);
    const id = targetId >= 0 && targetId < mountedScsi.length ? targetId : mountedScsi.indexOf(null);
    if (id < 0) { openDisks(tr('SCSI ディスクは 7 台まで接続できます')); return -1; }
    const msg = drv
      ? tr('{0} を SC{1} に追加しました（Human68k フォーマット済み）', h.name, id)
      : tr('{0} を接続しました。FORMAT.X で準備してください', h.name);
    await setScsiSlot(h, id, msg);
    return id;
  }

  async function pickScsi(f, targetId = -1) {
    try {
      const all = await expand([{ name: f.name, bytes: await host.read(f) }]);
      const found = all.find(isScsi);
      if (!found) { openDisks(tr('{0} は SCSI ディスク（.hds、900MB まで）ではありません', all[0].name)); return -1; }
      const h = await addScsi(found);
      const id = targetId >= 0 && targetId < mountedScsi.length ? targetId : mountedScsi.indexOf(null);
      if (id < 0) { openDisks(tr('SCSI ディスクは 7 台まで接続できます')); return -1; }
      await setScsiSlot(h, id);
      return id;
    } catch (err) {
      openDisks(err.message);
      return -1;
    }
  }

  async function changeScsi(h, op) {
    await flushDisks();
    await op(h).catch(saveFailed);
    if (op === deleteHdd) {
      scsis = scsis.filter((e) => e !== h);
      if (scsiSlot(h) >= 0) { await detachScsi(h); return; }
    } else if (scsiSlot(h) >= 0 && host.running()) {
      hddDirty = true;
      openDisks(tr('{0} を元に戻しました', h.name));
      return;
    }
    openDisks();
  }

  function flushDisks() {
    if (!host.running() || !host.core()) return Promise.resolve();
    if (flushing) return flushing;
    flushing = (async () => {
      try {
        const dirty = await host.core().flush();
        const ops = [];
        for (const f of dirty.fdds) {
          if (f.bytes && disks[f.d]) ops.push(persist(disks[f.d], f.bytes));
          if (!f.has && disks[f.d]) { disks[f.d] = null; showDrive(f.d); }
        }
        for (const h of dirty.hdds) {
          if (mounted[h.slot]) ops.push(saveHdd(mounted[h.slot], h.changes).catch(saveFailed));
        }
        for (const s of dirty.scsis) {
          if (mountedScsi[s.id]) ops.push(saveHdd(mountedScsi[s.id], s.changes).catch(saveFailed));
        }
        await Promise.all(ops);
      } finally {
        flushing = null;
      }
    })();
    return flushing;
  }

  async function eject(d) {
    await flushDisks();
    if (host.running()) await host.core().ejectDisk(d);
    disks[d] = null;
    showDrive(d);
  }

  async function insert(d, disk) {
    await flushDisks();
    const other = disks.indexOf(disk);
    if (other === d) return;
    let wait = other >= 0;
    if (wait) await eject(other);
    if (host.running()) {
      const { hadDisk } = await host.core().ejectDisk(d);
      wait = hadDisk || wait;
    }
    disks[d] = disk;
    showDrive(d);
    if (host.running()) await host.core().insertDisk(d, disk.bytes, wait);
  }

  function setFastLoad(on) {
    fastLoad = on;
    setPref('fast-load', on);
    host.core()?.setFastLoad(on);
  }

  async function pickDisk(f, drive = 0) {
    try {
      const all = await expand([{ name: f.name, bytes: await host.read(f) }], DISK_EXT);
      const found = [];
      for (const item of all) {
        if (await supported(item.bytes)) found.push(item);
      }
      if (!found.length) {
        openDisks(tr('{0} は対応しているフロッピーイメージではありません', f.name));
        return;
      }
      const prefix = host.game() ? `game:${host.game().id}` : 'local';
      let first = null;
      for (const item of found) {
        const made = await makeDisk(item, prefix);
        if (!set.some((d) => d.key === made.key)) set.push(made);
        const existing = set.find((d) => d.key === made.key) ?? made;
        if (!first) first = existing;
      }
      if (first) await insert(drive, first);
      openDisks(tr('{0} をドライブ {1} に挿入しました', first.name, drive));
    } catch (err) {
      openDisks(err.message);
    }
  }

  const diskHost = () => ({
    ready: () => !!host.core(),
    flushDisks,
    set: () => set,
    disks: () => disks,
    fastLoad: () => fastLoad,
    setFastLoad,
    insert,
    eject,
    pickDisk,
    createBlank,
    deleteBlank,
    wipe: async () => {
      await flushDisks();
      for (const disk of set) {
        if (!disk.original) continue;
        disk.bytes = disk.original;
        disk.savedAt = 0;
        await store.del('disks', disk.key).catch(() => { });
      }
      const own = set.filter((d) => !d.blank);
      if (host.game()) for (const d of [0, 1]) { disks[d] = own[d] ?? null; showDrive(d); }
      closePanel();
      await host.start(true);
      host.notify(tr('セーブを消して起動し直しました'));
    },
    hdds: () => hdds,
    hddSlot,
    hddDirty: () => hddDirty && host.running(),
    setHddSlot,
    pickHdd,
    newHdd,
    changeHdd,
    scsis: () => scsis,
    scsiSlot,
    setScsiSlot,
    pickScsi,
    newScsi,
    changeScsi,
  });

  function openDisks(message) {
    host.openSettings?.(message);
  }

  const fileHost = () => ({
    flushDisks,
    sources: () => {
      const out = [];
      for (const d of [0, 1]) {
        if (disks[d]) out.push({ id: `fdd:${d}`, label: `FDD ${d}: ${disks[d].name}`, bytes: () => disks[d]?.bytes ?? null });
      }
      mounted.forEach((h, slot) => {
        if (h) out.push({ id: `sasi:${slot}`, label: `HD${slot}: ${h.name}`, bytes: () => imageOf(h) });
      });
      mountedScsi.forEach((h, id) => {
        if (h) out.push({ id: `scsi:${id}`, label: `SC${id}: ${h.name}`, bytes: () => imageOf(h) });
      });
      return out;
    },
    hasTransfer: () => !!disks[1]?.transfer,
    transferBytes: () => disks[1]?.bytes ?? null,
    mountTransfer: async (floppy) => {
      let wait = false;
      if (host.running()) {
        const { hadDisk } = await host.core().ejectDisk(1);
        wait = hadDisk;
      }
      disks[1] = { key: 'transfer:1', name: 'transfer.xdf', original: floppy, bytes: floppy, savedAt: 0, transfer: true };
      showDrive(1);
      if (host.running()) await host.core().insertDisk(1, floppy, wait);
    },
    clearTransfer: async () => {
      if (host.running()) await host.core().ejectDisk(1);
      disks[1] = null;
      showDrive(1);
    },
    writeHdd: async (id, nextBytes) => {
      const [kind, idxStr] = id.split(':');
      const idx = Number(idxStr);
      const h = kind === 'sasi' ? mounted[idx] : kind === 'scsi' ? mountedScsi[idx] : null;
      if (!h) throw new Error('not mounted');
      await saveHddImage(h, nextBytes).catch(saveFailed);
      if (host.running()) hddDirty = true;
    },
    hddDirty: () => hddDirty && host.running(),
    applyRestart: async () => {
      hddDirty = false;
      closePanel();
      await host.start(true);
      host.notify(tr('ディスク構成を反映して再起動しました'));
    },
  });

  async function init() {
    showDrive(0);
    await loadBlanks();
    hdds = await listHdds();
    scsis = await listHdds('scsi');
    mounted.fill(null);
    (await rememberedHdd(null)).forEach((h, i) => { if (h && i < mounted.length) mounted[i] = h; });
    mountedScsi.fill(null);
    (await rememberedScsi(null)).forEach((h, i) => { if (h && i < mountedScsi.length) mountedScsi[i] = h; });
    showHdd();
  }

  return {
    disks,
    mounted,
    mountedScsi,
    get set() { return set; },
    set set(v) { set = v; },
    get hdds() { return hdds; },
    set hdds(v) { hdds = v; },
    get scsis() { return scsis; },
    set scsis(v) { scsis = v; },
    fastLoad: () => fastLoad,
    clearPending: () => { hddDirty = false; },
    hasHdd,
    isHdd,
    isScsi,
    showDrive,
    showHdd,
    supported,
    expand,
    makeDisk,
    persist,
    storeDisk,
    saveFailed,
    loadBlanks,
    eject,
    insert,
    flushDisks,
    hddStartList,
    scsiStartList,
    rememberedHdd,
    rememberedScsi,
    rememberHdd,
    rememberScsi,
    addHdd,
    addScsi,
    diskHost,
    openDisks,
    fileHost,
    init,
  };
}
