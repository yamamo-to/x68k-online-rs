// FDD, SASI HDD, and SCSI disk state, persistence, and mounting.

import { tr } from './i18n.js';
import { store, pref, setPref } from './store.js';
import { HDD_EXT, HDS_EXT, ANY_DISK_EXT, isArchive, unpack, byName, digest } from './files.js';
import { listHdds, loadHdd, importHdd, createHdd, baseOf, changesOf, imageOf, saveHdd, deleteHdd } from './hdd.js';
import { openDisksPanel } from './disk-panel.js';
import { $, closePanel } from './ui.js';

const SWAP_FRAMES = 30;
const same = (a, b) => a.length === b.length && a.every((v, i) => v === b[i]);

export const isBlankKey = (key) => /^(blank:|game:.*\/blank\/)/.test(key);
export const blankDisk = (key, r) => ({ key, name: r.name, original: null, bytes: r.bytes, savedAt: r.at ?? 0, blank: true });

/**
 * host: { core, stage, output, running, game, label, status, notify, refreshSetup, start, read }
 */
export function createMedia(host) {
  let set = [];
  const disks = [null, null];
  let hdds = [];
  const mounted = Array(16).fill(null);
  let scsis = [];
  const mountedScsi = Array(7).fill(null);
  const swapWait = [0, 0];
  let fastLoad = pref('fast-load', true) !== false;

  const hasHdd = () => mounted.some(Boolean) || mountedScsi.some(Boolean);
  const hddSlot = (h) => mounted.indexOf(h);
  const scsiSlot = (h) => mountedScsi.indexOf(h);
  const saveFailed = (err) => host.status(tr('ディスクを保存できませんでした: {0}', err?.message ?? err), true);
  const storeDisk = (d) => store.put('disks', d.key, { name: d.name, bytes: d.bytes, at: d.savedAt, ...(d.blank && { blank: true }) });
  const blankPrefix = () => (host.game() ? `game:${host.game().id}/blank/` : 'blank:');
  const hddPref = (g = host.game()) => (g ? `hdd:game:${g.id}` : 'hdd');
  const scsiPref = (g = host.game()) => (g ? `scsi:game:${g.id}` : 'scsi');
  const isHdd = (f) => HDD_EXT.test(f.name) && !!f.bytes && !!host.core().x68k_hdd_supported(f.bytes.length);
  const isScsi = (f) => HDS_EXT.test(f.name) && !!f.bytes && !!host.core().x68k_scsi_supported(f.bytes.length);

  function showDrive(d) {
    host.label(`disk${d}`, disks[d] ? tr('ドライブ {0}: {1}', d, disks[d].name) : tr('ドライブ {0}', d), !!disks[d]);
    $(`eject${d}`).disabled = !disks[d];
    $('open-disks').disabled = !host.core();
    $('open-files').disabled = !host.core();
    host.refreshSetup();
  }

  function showHdd() {
    const names = [
      ...mounted.flatMap((h, i) => h ? [`HD${i} ${h.name}`] : []),
      ...mountedScsi.flatMap((h, i) => h ? [`SC${i} ${h.name}`] : []),
    ];
    $('hdd').hidden = !names.length;
    $('hdd').textContent = $('hdd').title = names.length ? tr('HDD: {0}', names.join(', ')) : '';
    host.refreshSetup();
  }

  function supported(bytes) {
    if (!bytes || bytes.length > 4 << 20) return false;
    host.stage(bytes);
    return !!host.core().x68k_disk_supported();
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
    if (saved && supported(saved.bytes)) Object.assign(disk, { bytes: saved.bytes, savedAt: saved.at });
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
    const fresh = found.filter(([k, r]) => r && supported(r.bytes) && !set.some((d) => d.key === k)).map(([k, r]) => blankDisk(k, r));
    set.push(...fresh.sort(byName));
  }

  async function createBlank() {
    await loadBlanks();
    let n = 1;
    while (set.some((d) => d.name === `userdisk${n}.xdf`)) n++;
    const disk = blankDisk(`${blankPrefix()}${Date.now().toString(36)}`, { name: `userdisk${n}.xdf`, bytes: host.output(host.core().x68k_blank_disk()) });
    set.push(disk);
    await storeDisk(disk).catch(saveFailed);
    const free = !disks[1] ? 1 : !disks[0] ? 0 : -1;
    if (free >= 0) {
      insert(free, disk);
      closePanel();
      host.notify(tr('{0} を作ってドライブ {1} に入れました', disk.name, free));
    } else {
      openDisks(tr('{0} を作りました。入れるドライブを選んでください。', disk.name));
    }
  }

  async function deleteBlank(disk) {
    const at = disks.indexOf(disk);
    if (at >= 0) eject(at);
    await flushDisks();
    set = set.filter((d) => d !== disk);
    await store.del('disks', disk.key).catch(saveFailed);
    openDisks();
  }

  async function rememberedHdd(g, fallback = null) {
    const saved = pref(hddPref(g), null);
    if (saved === null) return fallback;
    const h = hdds.find((e) => e.key === saved);
    return h ? loadHdd(h).catch(() => null) : null;
  }

  function rememberHdd() {
    setPref(hddPref(), mounted[0]?.key ?? '');
    showHdd();
  }

  function mountHdd() {
    const x = host.core();
    mounted.forEach((h, slot) => {
      if (!h) return;
      host.stage(baseOf(h));
      x.x68k_attach_hdd_slot(slot);
      host.stage(changesOf(h));
      x.x68k_hdd_apply_slot(slot);
    });
  }

  async function attachHdd(h, message) {
    try {
      if (h) await loadHdd(h);
    } catch {
      openDisks(tr('{0} を読み込めませんでした', h.name));
      return;
    }
    await flushDisks();
    if (h) {
      if (hddSlot(h) < 0) {
        const slot = mounted.indexOf(null);
        if (slot < 0) { openDisks(tr('ハードディスクは 16 台まで接続できます')); return; }
        mounted[slot] = h;
      }
    } else {
      mounted.fill(null);
    }
    rememberHdd();
    if (host.running()) {
      closePanel();
      host.start(true);
      host.notify(message ?? (h ? tr('{0} を接続して再起動しました', h.name) : tr('ハードディスクを外して再起動しました')));
    } else {
      openDisks(message);
    }
  }

  async function detachHdd(h, message) {
    const slot = hddSlot(h);
    if (slot < 0) return;
    await flushDisks();
    mounted[slot] = null;
    rememberHdd();
    if (host.running()) {
      closePanel();
      host.start(true);
      host.notify(message ?? tr('{0} を外して再起動しました', h.name));
    } else {
      openDisks(message);
    }
  }

  async function addHdd(f) {
    const { hdd: h, kept } = await importHdd(hdds, f);
    await kept.catch(saveFailed);
    return h;
  }

  async function newHdd() {
    const { hdd: h, kept } = createHdd(hdds, host.core().x68k_hdd_blank_size());
    await kept.catch(saveFailed);
    await attachHdd(h, tr('{0} を接続しました。FORMAT.X で準備してください', h.name));
  }

  async function pickHdd(f) {
    try {
      const all = await expand([{ name: f.name, bytes: await host.read(f) }]);
      const found = all.find(isHdd);
      if (!found) { openDisks(tr('{0} は SASI のハードディスク（.hdf、64MB まで）ではありません', all[0].name)); return; }
      await attachHdd(await addHdd(found));
    } catch (err) {
      openDisks(err.message);
    }
  }

  async function changeHdd(h, op) {
    await flushDisks();
    await op(h).catch(saveFailed);
    if (op === deleteHdd) {
      hdds = hdds.filter((e) => e !== h);
      if (hddSlot(h) >= 0) { await detachHdd(h); return; }
    } else if (hddSlot(h) >= 0 && host.running()) {
      await attachHdd(h, tr('{0} を元に戻して再起動しました', h.name));
      return;
    }
    openDisks();
  }

  function flushHdd() {
    const x = host.core();
    const ops = [];
    mounted.forEach((h, slot) => {
      if (!h || !x.x68k_hdd_dirty_slot(slot)) return;
      ops.push(saveHdd(h, host.output(x.x68k_hdd_changes_slot(slot))).catch(saveFailed));
      x.x68k_release_output();
    });
    mountedScsi.forEach((h, id) => {
      if (!h || !x.x68k_scsi_dirty(id)) return;
      ops.push(saveHdd(h, host.output(x.x68k_scsi_changes(id))).catch(saveFailed));
      x.x68k_release_output();
    });
    return Promise.all(ops);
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

  function mountScsi() {
    const x = host.core();
    mountedScsi.forEach((h, id) => {
      if (!h) return;
      host.stage(baseOf(h));
      x.x68k_attach_scsi_id(id);
      host.stage(changesOf(h));
      x.x68k_scsi_apply(id);
    });
  }

  async function attachScsi(h, message) {
    try {
      if (h) await loadHdd(h);
    } catch {
      openDisks(tr('{0} を読み込めませんでした', h.name));
      return;
    }
    await flushDisks();
    if (h && scsiSlot(h) < 0) {
      const id = mountedScsi.indexOf(null);
      if (id < 0) { openDisks(tr('SCSI ディスクは 7 台まで接続できます')); return; }
      mountedScsi[id] = h;
    }
    rememberScsi();
    if (host.running()) {
      closePanel();
      host.start(true);
      host.notify(message ?? tr('{0} を接続して再起動しました', h.name));
    } else {
      openDisks(message);
    }
  }

  async function detachScsi(h) {
    const id = scsiSlot(h);
    if (id < 0) return;
    await flushDisks();
    mountedScsi[id] = null;
    rememberScsi();
    if (host.running()) {
      closePanel();
      host.start(true);
      host.notify(tr('{0} を外して再起動しました', h.name));
    } else {
      openDisks();
    }
  }

  async function addScsi(f) {
    const { hdd: h, kept } = await importHdd(scsis, f);
    await kept.catch(saveFailed);
    return h;
  }

  async function newScsi() {
    const { hdd: h, kept } = createHdd(scsis, host.core().x68k_scsi_blank_size(), 'hds');
    await kept.catch(saveFailed);
    await attachScsi(h, tr('{0} を接続しました。FORMAT.X で準備してください', h.name));
  }

  async function pickScsi(f) {
    try {
      const all = await expand([{ name: f.name, bytes: await host.read(f) }]);
      const found = all.find(isScsi);
      if (!found) { openDisks(tr('{0} は SCSI ディスク（.hds、900MB まで）ではありません', all[0].name)); return; }
      await attachScsi(await addScsi(found));
    } catch (err) {
      openDisks(err.message);
    }
  }

  async function changeScsi(h, op) {
    await flushDisks();
    await op(h).catch(saveFailed);
    if (op === deleteHdd) {
      scsis = scsis.filter((e) => e !== h);
      if (scsiSlot(h) >= 0) { await detachScsi(h); return; }
    } else if (scsiSlot(h) >= 0 && host.running()) {
      await attachScsi(h, tr('{0} を元に戻して再起動しました', h.name));
      return;
    }
    openDisks();
  }

  function flushDisks() {
    if (!host.running()) return Promise.resolve();
    const x = host.core();
    const ops = [flushHdd()];
    for (const d of [0, 1]) {
      if (!disks[d] || swapWait[d]) continue;
      const dirty = x.x68k_disk_dirty(d);
      if (dirty & 2) ops.push(persist(disks[d], host.output(x.x68k_export_disk(d, 1))));
      if (dirty & 1) ops.push(persist(disks[d], host.output(x.x68k_export_disk(d, 0))));
      // Software can eject a disk by itself.
      if (!x.x68k_has_disk(d)) { disks[d] = null; showDrive(d); }
    }
    return Promise.all(ops);
  }

  function mount(d) {
    const x = host.core();
    swapWait[d] = 0;
    host.stage(disks[d].bytes);
    x.x68k_insert_disk(d);
    x.x68k_export_disk(d, 1);
  }

  function unmount(d) {
    const x = host.core();
    if (host.running() && !swapWait[d] && x.x68k_has_disk(d)) {
      flushDisks();
      x.x68k_eject_disk(d);
      x.x68k_export_disk(d, 1);
      return true;
    }
    return swapWait[d] > 0;
  }

  function eject(d) {
    flushDisks();
    unmount(d);
    disks[d] = null;
    swapWait[d] = 0;
    showDrive(d);
  }

  function insert(d, disk) {
    flushDisks();
    const other = disks.indexOf(disk);
    if (other === d) return;
    let wait = other >= 0;
    if (wait) eject(other);
    wait = unmount(d) || wait;
    disks[d] = disk;
    showDrive(d);
    if (!host.running()) return;
    if (wait) swapWait[d] = SWAP_FRAMES;
    else mount(d);
  }

  function setFastLoad(on) {
    fastLoad = on;
    setPref('fast-load', on);
    host.core()?.x68k_set_fast_load(on ? 1 : 0);
  }

  function openDisks(message) {
    openDisksPanel({
      flushDisks,
      set: () => set,
      disks: () => disks,
      fastLoad: () => fastLoad,
      setFastLoad,
      insert,
      eject,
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
        host.start(true);
        host.notify(tr('セーブを消して起動し直しました'));
      },
      hdds: () => hdds,
      hddSlot,
      attachHdd,
      detachHdd,
      pickHdd,
      newHdd,
      changeHdd,
      scsis: () => scsis,
      scsiSlot,
      attachScsi,
      detachScsi,
      pickScsi,
      newScsi,
      changeScsi,
    }, message);
  }

  function liveDiskBytes(d) {
    if (!disks[d]) return null;
    const x = host.core();
    if (host.running() && !swapWait[d] && x?.x68k_has_disk(d)) {
      return host.output(x.x68k_export_disk(d, 0));
    }
    return disks[d].bytes;
  }

  const fileHost = () => ({
    flushDisks,
    sources: () => {
      const out = [];
      for (const d of [0, 1]) {
        if (disks[d]) out.push({ id: `fdd:${d}`, label: `FDD ${d}: ${disks[d].name}`, bytes: () => liveDiskBytes(d) });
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
    transferBytes: () => liveDiskBytes(1),
    mountTransfer: (floppy) => {
      const hadDisk = unmount(1);
      disks[1] = { key: 'transfer:1', name: 'transfer.xdf', original: floppy, bytes: floppy, savedAt: 0, transfer: true };
      if (host.running()) {
        if (hadDisk) swapWait[1] = SWAP_FRAMES;
        else mount(1);
      }
      showDrive(1);
    },
    clearTransfer: () => {
      unmount(1);
      disks[1] = null;
      showDrive(1);
    },
  });

  async function init() {
    showDrive(0);
    await loadBlanks();
    hdds = await listHdds();
    scsis = await listHdds('scsi');
    mounted[0] = await rememberedHdd(null);
    mountedScsi.fill(null);
    (await rememberedScsi(null)).forEach((h, i) => { if (h && i < mountedScsi.length) mountedScsi[i] = h; });
    showHdd();
  }

  return {
    disks,
    mounted,
    mountedScsi,
    swapWait,
    get set() { return set; },
    set set(v) { set = v; },
    get hdds() { return hdds; },
    set hdds(v) { hdds = v; },
    get scsis() { return scsis; },
    set scsis(v) { scsis = v; },
    fastLoad: () => fastLoad,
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
    mount,
    unmount,
    eject,
    insert,
    flushDisks,
    flushHdd,
    mountHdd,
    mountScsi,
    rememberedHdd,
    rememberedScsi,
    rememberHdd,
    rememberScsi,
    addHdd,
    addScsi,
    tickSwap: () => { for (const d of [0, 1]) if (swapWait[d] && --swapWait[d] === 0) mount(d); },
    openDisks,
    fileHost,
    init,
  };
}
