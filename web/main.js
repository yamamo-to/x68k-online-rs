import { tr, lang, setLang } from './i18n.js';
import { config } from './config.js';
import { showSetup, openAbout, libraryFooter } from './setup.js';
import { AudioOut } from './audio.js';
import { translate, SHIFT, keyLabel } from './keymap.js';
import { ACTIONS, bindings, keyAction, pads, padBits, padHeld, normalize } from './joystick.js';
import { openControls } from './controls.js';
import { Mouse, modeFor, saveMode } from './mouse.js';
import { store, pref, setPref } from './store.js';
import { DISK_EXT, HDD_EXT, HDS_EXT, ANY_DISK_EXT, ROM_EXT, isArchive, unpack, gunzip, byName, digest, download } from './files.js';
import { CGROM_SIZE, initFonts, openFonts, currentFont, hasFonts, forgetFont } from './fonts.js';
import { games, ipl as listedIpl, loadGames, showLibrary } from './library.js';
import { openStates } from './states.js';
import { listHdds, loadHdd, importHdd, createHdd, registerBuiltHdd, baseOf, changesOf, imageOf, saveHdd, revertHdd, deleteHdd } from './hdd.js';
import { buildSxWindowHdd, buildLinuxHdd, buildXcHdd } from './sasi-build.js';
import { buildDoomScsi, patchFloppyAutoexec } from './scsi-build.js';
import { parseFatImage, buildTransferFloppy } from './fat.js';
import { NetBridge, localMac } from './net.js';
import { $, el, button, confirmButton, note, openPanel, closePanel, panelOpen, when } from './ui.js';

const canvas = $('screen');
const ctx = canvas.getContext('2d', { alpha: false });
const roms = {};
const sizes = { ipl: 0x20000, cgrom: CGROM_SIZE };
const names = { ipl: 'IPL ROM', cgrom: 'CGROM' };
const romNames = {};
let ownRoms = false; // ROMs come from the user rather than the server.
let savedRoms = false; // Whether the user supplied a ROM.
let font = null; // Replacement CGROM, or null for the base one.

// Disks known in this session: { key, name, original, bytes, savedAt }.
// Disks created here have `blank` set and no original.
let set = [];
let game = null; // Library entry being played.
let gameIpl = null; // Per-game IPL ROM override (e.g. X68030 IPLROM30.DAT).
let kernel = null; // Direct-boot ELF kernel bytes, if any.
let kernelBootdev = 0;
const disks = [null, null];
// Hard disks kept in the browser, and the one attached.
let hdds = [], mounted = Array(16).fill(null);
let scsis = [], mountedScsi = Array(7).fill(null);
const hasHdd = () => mounted.some(Boolean) || mountedScsi.some(Boolean);
const hddSlot = (h) => mounted.indexOf(h);
// Frames left before a swapped disk goes in, so software notices the eject.
const swapWait = [0, 0];
const SWAP_FRAMES = 30;
// Milliseconds per display frame spent running ahead while loading.
const HURRY_MS = 10;
let fastLoad = pref('fast-load', true) !== false;
let hurrying = false, inputHeld = false;
const ENTER = 0x1d;
let x, running = false, fast = false, last = 0, acc = 0, frames = 0, fpsAt = 0, holdUntil = 0, loading = false, frameMs = 0;
let hudOn = false, hudAt = 0, hudFrames = 0, hudFps = 0, hudLedMask = 0;
const ledUntil = [0, 0, 0]; // [FDD, SASI, SCSI]
const net = new NetBridge(config.netWs);

function status(text, error = false, hold = error) {
  $('status').textContent = text;
  $('status').classList.toggle('error', error);
  holdUntil = hold ? performance.now() + 5000 : 0;
}
const notify = (text) => status(text, false, true);

function stage(bytes) {
  const ptr = x.x68k_alloc(bytes.length);
  new Uint8Array(x.memory.buffer, ptr, bytes.length).set(bytes);
}
const output = (n) => new Uint8Array(x.memory.buffer, x.x68k_output(), n).slice();

function label(kind, text, loaded) {
  const l = $('l-' + kind);
  l.classList.toggle('loaded', loaded);
  l.firstChild.textContent = text;
  l.title = text;
}

const canStart = () => !!(roms.ipl && (font || roms.cgrom));

function ready() {
  $('start').disabled = !canStart();
  if (!running) status(canStart() ? tr('起動できます') : tr('IPL ROM と CGROM を選んでください'));
  refreshSetup();
}

function refreshSetup() {
  const show = !!x && ownRoms && !running && $('library').hidden && !(config.bundled && canStart());
  $('setup').hidden = !show;
  // The guide and the help panel take ROMs; only the library needs these buttons.
  $('roms').hidden = !(ownRoms && !$('library').hidden && !(config.bundled && canStart()));
  canvas.hidden = show;
  if (!show) return;
  showSetup({
    roms: { ipl: romNames.ipl, cgrom: font ? currentFont().label : romNames.cgrom },
    disk: [...disks, ...mounted].filter(Boolean).map((d) => d.name).join(', '),
    canStart: canStart(), accept: $('disk0').accept,
    open: (files) => openFiles(0, files), start: () => start(),
  });
}

function acceptRom(kind, bytes, name) {
  if (bytes.length !== sizes[kind]) {
    status(tr('{0} のサイズが違います（{1} バイト）', names[kind], bytes.length), true);
    return false;
  }
  roms[kind] = bytes;
  romNames[kind] = name;
  label(kind, `${names[kind]}: ${name}`, true);
  ready();
  return true;
}

const romKind = (f) => (f.bytes && Object.keys(sizes).find((k) => f.bytes.length === sizes[k] && !ANY_DISK_EXT.test(f.name))) || null;

// With several IPL ROMs in one archive, prefer the standard one.
const romRank = (f) => (/^(iplrom|cgrom)\.(dat|rom|bin)$/i.test(f.name) ? 0 : /30/.test(f.name) ? 2 : 1);

function useRom(kind, { bytes, name }) {
  if (!acceptRom(kind, bytes, name)) return false;
  store.put('roms', kind, { name, bytes }).catch(() => { });
  savedRoms = true;
  if (kind === 'cgrom') { font = null; forgetFont(); showFont(); refreshSetup(); }
  return true;
}

/** Takes the ROMs out of a list of files and returns what is left. */
async function takeRoms(files) {
  const rest = [], found = [];
  for (const f of files) {
    if (isArchive(f.bytes)) {
      const inner = (await unpack(f.bytes, ROM_EXT)).filter(romKind);
      if (!inner.length) { rest.push(f); continue; }
      found.push(...inner);
      // An archive that bundles ROMs with assorted disks is treated as a ROM set.
      const others = await unpack(f.bytes, DISK_EXT);
      if (others.length && others.length <= 2) rest.push(...others);
    } else if (romKind(f)) found.push(f);
    else rest.push(f);
  }
  found.sort((a, b) => romRank(a) - romRank(b) || byName(a, b));
  const taken = Object.keys(sizes).filter((k) => {
    const f = found.find((r) => romKind(r) === k);
    return f && useRom(k, f);
  });
  if (taken.length) {
    if (!$('library').hidden) openLibrary();
    if (running) notify(tr('ROM を入れ替えました。「再起動」で反映されます'));
  }
  return rest;
}

// ---- Disks ----

function showDrive(d) {
  label(`disk${d}`, disks[d] ? tr('ドライブ {0}: {1}', d, disks[d].name) : tr('ドライブ {0}', d), !!disks[d]);
  $(`eject${d}`).disabled = !disks[d];
  $('open-disks').disabled = !x;
  $('open-files').disabled = !x;
  refreshSetup();
}

function supported(bytes) {
  if (!bytes || bytes.length > 4 << 20) return false;
  stage(bytes);
  return !!x.x68k_disk_supported();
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

const same = (a, b) => a.length === b.length && a.every((v, i) => v === b[i]);

function persist(disk, bytes) {
  if (same(disk.bytes, bytes)) return Promise.resolve();
  disk.bytes = bytes;
  const clean = disk.original && same(disk.original, bytes);
  disk.savedAt = clean ? 0 : Date.now();
  const op = clean ? store.del('disks', disk.key) : storeDisk(disk);
  return op.catch(saveFailed);
}

const saveFailed = (err) => status(tr('ディスクを保存できませんでした: {0}', err?.message ?? err), true);
const storeDisk = (d) => store.put('disks', d.key, { name: d.name, bytes: d.bytes, at: d.savedAt, ...(d.blank && { blank: true }) });

// Save disks created here belong to a game, or are shared by local files.
const blankPrefix = () => (game ? `game:${game.id}/blank/` : 'blank:');
const isBlankKey = (key) => /^(blank:|game:.*\/blank\/)/.test(key);
const blankDisk = (key, r) => ({ key, name: r.name, original: null, bytes: r.bytes, savedAt: r.at ?? 0, blank: true });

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
  const disk = blankDisk(`${blankPrefix()}${Date.now().toString(36)}`, { name: `userdisk${n}.xdf`, bytes: output(x.x68k_blank_disk()) });
  set.push(disk);
  await storeDisk(disk).catch(saveFailed);
  const free = !disks[1] ? 1 : !disks[0] ? 0 : -1;
  if (free >= 0) {
    insert(free, disk);
    closePanel();
    notify(tr('{0} を作ってドライブ {1} に入れました', disk.name, free));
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

// ---- Hard disks ----

// Each game remembers its own hard disk; local files share one.
const hddPref = (g = game) => (g ? `hdd:game:${g.id}` : 'hdd');
const isHdd = (f) => HDD_EXT.test(f.name) && !!f.bytes && !!x.x68k_hdd_supported(f.bytes.length);

function showHdd() {
  const names = [
    ...mounted.flatMap((h, i) => h ? [`HD${i} ${h.name}`] : []),
    ...mountedScsi.flatMap((h, i) => h ? [`SC${i} ${h.name}`] : []),
  ];
  $('hdd').hidden = !names.length;
  $('hdd').textContent = $('hdd').title = names.length ? tr('HDD: {0}', names.join(', ')) : '';
  refreshSetup();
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
  mounted.forEach((h, slot) => {
    if (!h) return;
    stage(baseOf(h));
    x.x68k_attach_hdd_slot(slot);
    stage(changesOf(h));
    x.x68k_hdd_apply_slot(slot);
  });
}

/** Attaches `h` to a free slot, or detaches `h`. The machine sees it only at boot. */
async function attachHdd(h, message) {
  try {
    if (h) await loadHdd(h);
  } catch (err) {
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
  if (running) {
    closePanel();
    start(true);
    notify(message ?? (h ? tr('{0} を接続して再起動しました', h.name) : tr('ハードディスクを外して再起動しました')));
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
  if (running) {
    closePanel();
    start(true);
    notify(message ?? tr('{0} を外して再起動しました', h.name));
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
  const { hdd: h, kept } = createHdd(hdds, x.x68k_hdd_blank_size());
  await kept.catch(saveFailed);
  await attachHdd(h, tr('{0} を接続しました。FORMAT.X で準備してください', h.name));
}

async function pickHdd(f) {
  try {
    const all = await expand([{ name: f.name, bytes: await read(f) }]);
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
  } else if (hddSlot(h) >= 0 && running) {
    await attachHdd(h, tr('{0} を元に戻して再起動しました', h.name));
    return;
  }
  openDisks();
}

function hddSection() {
  const input = el('input', { type: 'file', id: 'hdd-file', accept: '.hdf,.HDF,.zip,.ZIP,.lzh,.LZH,.lha,.LHA' });
  input.onchange = () => {
    const f = input.files[0];
    input.value = '';
    if (f) pickHdd(f);
  };
  const rows = hdds.map((h, i) => el('div', { className: 'disk', 'data-hdd': i },
    el('strong', {}, h.name),
    el('small', {}, [`${Math.round(h.size / (1 << 20))}MB`, hddSlot(h) >= 0 ? tr('HD{0} に接続中', hddSlot(h)) : tr('未接続'),
    h.savedAt ? tr('{0} に保存', when(h.savedAt)) : tr('書き込みなし')].join(tr('　／　'))),
    el('div', { className: 'row' },
      hddSlot(h) >= 0 ? button(tr('外す'), () => detachHdd(h)) : button(tr('接続'), () => attachHdd(h)),
      button(tr('書き出す'), async () => {
        try { download(imageOf(await loadHdd(h)), h.name); } catch { openDisks(tr('{0} を読み込めませんでした', h.name)); }
      }, { title: tr('ディスクイメージをファイルに保存') }),
      !h.blank && h.savedAt ? confirmButton(tr('元に戻す'), tr('書き込みを消す'), () => changeHdd(h, revertHdd)) : null,
      !h.built ? confirmButton(tr('削除'), tr('本当に削除する'), () => changeHdd(h, deleteHdd)) : null)));
  return [
    el('h3', {}, tr('ハードディスク')),
    ...rows,
    el('div', { className: 'actions' },
      el('label', { className: 'file' }, tr('HDF を開く'), input),
      button(tr('空のハードディスクを作る'), (e) => { e.currentTarget.disabled = true; newHdd(); }, { id: 'new-hdd' })),
    note(tr('SASI のハードディスク（.hdf）を 16 台まで接続できます。HD0 から順に入ります。Human68k が追加のドライブを使うには、SRAM の SASI 台数（SWITCH.X）がその台数以上である必要があります。実行中に接続や取り外しをすると再起動します。フロッピーが入っていなければ、ハードディスクから起動します。')),
    note(tr('空のハードディスクは 40MB です。Human68k で FORMAT.X を実行し、「ハードディスク」の「装置初期化」で 40M を選んでから「領域確保」をしてください。')),
  ];
}

function flushHdd() {
  const ops = [];
  mounted.forEach((h, slot) => {
    if (!h || !x.x68k_hdd_dirty_slot(slot)) return;
    ops.push(saveHdd(h, output(x.x68k_hdd_changes_slot(slot))).catch(saveFailed));
    x.x68k_release_output();
  });
  mountedScsi.forEach((h, id) => {
    if (!h || !x.x68k_scsi_dirty(id)) return;
    ops.push(saveHdd(h, output(x.x68k_scsi_changes(id))).catch(saveFailed));
    x.x68k_release_output();
  });
  return Promise.all(ops);
}

// ---- SCSI disks ----

const scsiPref = (g = game) => (g ? `scsi:game:${g.id}` : 'scsi');
const isScsi = (f) => HDS_EXT.test(f.name) && !!f.bytes && !!x.x68k_scsi_supported(f.bytes.length);
const scsiSlot = (h) => mountedScsi.indexOf(h);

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
  mountedScsi.forEach((h, id) => {
    if (!h) return;
    stage(baseOf(h));
    x.x68k_attach_scsi_id(id);
    stage(changesOf(h));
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
  if (running) {
    closePanel();
    start(true);
    notify(message ?? tr('{0} を接続して再起動しました', h.name));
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
  if (running) {
    closePanel();
    start(true);
    notify(tr('{0} を外して再起動しました', h.name));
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
  const { hdd: h, kept } = createHdd(scsis, x.x68k_scsi_blank_size(), 'hds');
  await kept.catch(saveFailed);
  await attachScsi(h, tr('{0} を接続しました。FORMAT.X で準備してください', h.name));
}

async function pickScsi(f) {
  try {
    const all = await expand([{ name: f.name, bytes: await read(f) }]);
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
  } else if (scsiSlot(h) >= 0 && running) {
    await attachScsi(h, tr('{0} を元に戻して再起動しました', h.name));
    return;
  }
  openDisks();
}

function scsiSection() {
  const input = el('input', { type: 'file', id: 'scsi-file', accept: '.hds,.HDS,.zip,.ZIP,.lzh,.LZH,.lha,.LHA' });
  input.onchange = () => {
    const f = input.files[0];
    input.value = '';
    if (f) pickScsi(f);
  };
  const rows = scsis.map((h, i) => el('div', { className: 'disk', 'data-scsi': i },
    el('strong', {}, h.name),
    el('small', {}, [`${Math.round(h.size / (1 << 20))}MB`, scsiSlot(h) >= 0 ? tr('SC{0} に接続中', scsiSlot(h)) : tr('未接続'),
    h.savedAt ? tr('{0} に保存', when(h.savedAt)) : tr('書き込みなし')].join(tr('　／　'))),
    el('div', { className: 'row' },
      scsiSlot(h) >= 0 ? button(tr('外す'), () => detachScsi(h)) : button(tr('接続'), () => attachScsi(h)),
      button(tr('書き出す'), async () => {
        try { download(imageOf(await loadHdd(h)), h.name); } catch { openDisks(tr('{0} を読み込めませんでした', h.name)); }
      }, { title: tr('ディスクイメージをファイルに保存') }),
      !h.blank && h.savedAt ? confirmButton(tr('元に戻す'), tr('書き込みを消す'), () => changeScsi(h, revertHdd)) : null,
      !h.built ? confirmButton(tr('削除'), tr('本当に削除する'), () => changeScsi(h, deleteHdd)) : null)));
  return [
    el('h3', {}, tr('SCSI ディスク')),
    ...rows,
    el('div', { className: 'actions' },
      el('label', { className: 'file' }, tr('HDS を開く'), input),
      button(tr('空の SCSI ディスクを作る'), (e) => { e.currentTarget.disabled = true; newScsi(); }, { id: 'new-scsi' })),
    note(tr('SCSI ディスク（.hds）を 7 台まで接続できます。ID 0 から順に入ります。Human68k が読むには、ディスク上の SCSI ドライバとパーティションが必要です。実行中に接続や取り外しをすると再起動します。Human68k はフロッピーから起動し、そのあと SCSI ディスクを読みます。')),
    note(tr('空の SCSI ディスクは 40MB です。Human68k で FORMAT.X を実行し、「ＳＣＳＩ装置」の「装置初期化」をしてから「領域確保」をしてください。')),
  ];
}

/** Copies disks written by the machine back to browser storage. */
function flushDisks() {
  if (!running) return Promise.resolve();
  const ops = [flushHdd()];
  for (const d of [0, 1]) {
    if (!disks[d] || swapWait[d]) continue;
    const dirty = x.x68k_disk_dirty(d);
    if (dirty & 2) ops.push(persist(disks[d], output(x.x68k_export_disk(d, 1))));
    if (dirty & 1) ops.push(persist(disks[d], output(x.x68k_export_disk(d, 0))));
    // Software can eject a disk by itself.
    if (!x.x68k_has_disk(d)) { disks[d] = null; showDrive(d); }
  }
  return Promise.all(ops);
}

function mount(d) {
  swapWait[d] = 0;
  stage(disks[d].bytes);
  x.x68k_insert_disk(d);
  x.x68k_export_disk(d, 1);
}

function unmount(d) {
  if (running && !swapWait[d] && x.x68k_has_disk(d)) {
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
  if (!running) return;
  if (wait) swapWait[d] = SWAP_FRAMES;
  else mount(d);
}

function setGame(g) {
  game = g;
  document.title = g ? `${g.title} - x68k-online-rs` : 'x68k-online-rs';
  const url = new URL(location.href);
  url.searchParams.delete('game');
  if (g) url.searchParams.set('run', g.id);
  else url.searchParams.delete('run');
  history.replaceState(null, '', url);
  mouse.release();
  setMouse(modeFor(g));
}

/** Puts local files into drive `d` onward. */
async function openFiles(d, list) {
  if (!x || !list.length) return;
  try {
    const files = (await Promise.all([...list].map(async (f) => ({ name: f.name, bytes: await read(f) })))).sort(byName);
    const rest = await takeRoms(files);
    if (!rest.length) return;
    const all = await expand(rest);
    const good = all.filter((f) => !HDD_EXT.test(f.name) && !HDS_EXT.test(f.name) && supported(f.bytes));
    const hard = all.filter(isHdd);
    const scsi = all.filter(isScsi);
    const bad = all.filter((f) => !good.includes(f) && !isHdd(f) && !isScsi(f));
    if (good.length || hard.length || scsi.length) {
      flushDisks();
      const fresh = !running || d === 0;
      const added = [];
      for (const f of hard.slice(0, mounted.length)) added.push(await addHdd(f));
      const addedScsi = [];
      for (const f of scsi.slice(0, mountedScsi.length)) addedScsi.push(await addScsi(f));
      if (fresh && (game || !running)) {
        for (const i of [0, 1]) eject(i);
        set = [];
        const left = !!game;
        setGame(null);
        kernel = null;
        gameIpl = null;
        kernelBootdev = 0;
        if (left) {
          hdds = hdds.filter((e) => !e.built);
          scsis = scsis.filter((e) => !e.built);
        }
        if (!added.length && left) { mounted.fill(null); mounted[0] = await rememberedHdd(null); showHdd(); }
      }
      if (added.length) {
        mounted.fill(null);
        added.forEach((h, i) => { mounted[i] = h; });
        rememberHdd();
      }
      if (addedScsi.length) {
        mountedScsi.fill(null);
        addedScsi.forEach((h, i) => { mountedScsi[i] = h; });
        rememberScsi();
      }
      const made = [];
      for (const f of good) {
        const disk = await makeDisk(f);
        if (!set.includes(disk)) set.push(disk);
        made.push(disk);
      }
      made.slice(0, 2 - d).forEach((disk, i) => insert(d + i, disk));
      if (fresh) await loadBlanks();
      hideLibrary();
      ready();
      if ((added.length || addedScsi.length) && running) {
        start(true);
        notify(tr('{0} を接続して再起動しました', [...added, ...addedScsi].map((h) => h.name).join(', ')));
      }
      if (made.some((m) => m.savedAt) || added.some((h) => h.savedAt) || addedScsi.some((h) => h.savedAt)) notify(tr('前回保存したディスクを読み込みました'));
      if (running) canvas.focus();
    }
    if (!bad.length) return true;
    if (bad.length) status(tr('{0} は対応していない形式です（XDF・HDM・DIM・D88・HDF・HDS・ZIP・LZH に対応）', bad[0].name), true);
  } catch (err) {
    status(err.message, true);
  }
}

async function fetchBytes(url) {
  const r = await fetch(url);
  if (!r.ok) throw new Error(tr('{0} を取得できませんでした（{1}）', decodeURIComponent(url.split('/').pop()), r.status));
  return new Uint8Array(await r.arrayBuffer());
}

async function launch(g) {
  if (loading) return;
  if (!canStart()) { status(tr('IPL ROM と CGROM を選んでください'), true); hideLibrary(); return; }
  loading = true;
  openAudio();
  status(tr('{0} を読み込み中…', g.title));
  try {
    let nextIpl = null;
    if (g.ipl) {
      const raw = await fetchBytes(g.ipl);
      const found = isArchive(raw)
        ? (await unpack(raw, ROM_EXT)).find((f) => f.bytes.length === sizes.ipl)
        : (raw.length === sizes.ipl ? { bytes: raw } : null);
      if (!found) throw new Error(tr('ROM を読み込めませんでした'));
      nextIpl = found.bytes;
    }
    let nextKernel = null;
    if (g.kernel) {
      const raw = await fetchBytes(g.kernel);
      nextKernel = (raw[0] === 0x1f && raw[1] === 0x8b) ? await gunzip(raw, 12 << 20) : raw;
    }
    let nextScsiBytes = null, nextScsiName = null;
    if (typeof g.scsi === 'string') {
      const raw = await fetchBytes(g.scsi);
      nextScsiBytes = (raw[0] === 0x1f && raw[1] === 0x8b) ? await gunzip(raw, 256 << 20) : raw;
      nextScsiName = decodeURIComponent(new URL(g.scsi).pathname.split('/').pop()).replace(/\.gz$/i, '');
    } else if (g.scsi?.builder === 'doom') {
      const [drv, exe, wadRaw] = await Promise.all([
        fetchBytes(g.scsi.driver),
        fetchBytes(g.scsi.exe),
        fetchBytes(g.scsi.wad),
      ]);
      const wad = (wadRaw[0] === 0x1f && wadRaw[1] === 0x8b) ? await gunzip(wadRaw, 64 << 20) : wadRaw;
      nextScsiBytes = buildDoomScsi(drv, exe, wad);
      nextScsiName = g.scsi.name || `${g.id}.hds`;
    }
    const files = (await Promise.all(g.disks.map(async (d) => {
      const name = decodeURIComponent(new URL(d.url).pathname.split('/').pop());
      return (await expand([{ name, bytes: await fetchBytes(d.url) }], DISK_EXT)).map((f) => ({ ...f, from: d }));
    }))).flat();
    if (g.autoexec && files[0]) {
      files[0] = { ...files[0], bytes: patchFloppyAutoexec(files[0].bytes, g.autoexec) };
    }
    const bad = files.find((f) => !supported(f.bytes));
    if (bad) throw new Error(tr('{0} は対応していない形式です', bad.name));
    await flushDisks();
    const prefix = `game:${g.id}`;
    const made = await Promise.all(files.map((f) => makeDisk(f, prefix)));
    made.forEach((disk, i) => { disk.from = files[i].from; });
    hdds = hdds.filter((e) => !e.built);
    scsis = scsis.filter((e) => !e.built);
    const builtHdd = g.hdd?.fromDisks
      ? await registerBuiltHdd(hdds, {
        key: `hdd:game:${g.id}`,
        name: g.hdd.name || `${g.id}.hdf`,
        bytes: (g.hdd.builder === 'xc' ? buildXcHdd : buildSxWindowHdd)(files.map((f) => f.bytes)),
      })
      : g.hdd?.fromZip
        ? await (async () => {
          const [baseRaw, zipRaw] = await Promise.all([fetchBytes(g.hdd.baseDisk), fetchBytes(g.hdd.fromZip)]);
          const [base] = await unpack(baseRaw, DISK_EXT);
          const linuxFiles = (await unpack(zipRaw, /\.(x|sys|img)$/i, 16 << 20)).filter((f) => f.bytes);
          return registerBuiltHdd(hdds, {
            key: `hdd:game:${g.id}`,
            name: g.hdd.name || `${g.id}.hdf`,
            bytes: buildLinuxHdd(base.bytes, linuxFiles),
          });
        })()
        : null;
    const builtScsi = nextScsiBytes
      ? await registerBuiltHdd(scsis, {
        key: `scsi:game:${g.id}`,
        name: nextScsiName,
        bytes: nextScsiBytes,
      })
      : null;
    const attached = await rememberedHdd(g, builtHdd);
    const attachedScsi = await rememberedScsi(g, builtScsi ? [builtScsi] : []);
    set = made;
    gameIpl = nextIpl;
    kernel = nextKernel;
    kernelBootdev = Number(g.bootdev ?? 0) >>> 0;
    setGame(g);
    mounted.fill(null);
    mounted[0] = attached;
    mountedScsi.fill(null);
    attachedScsi.forEach((h, i) => { if (h && i < mountedScsi.length) mountedScsi[i] = h; });
    showHdd();
    const bootHdd = !!((g.hdd?.fromDisks || g.hdd?.fromZip) && attached);
    for (const d of [0, 1]) { disks[d] = bootHdd ? null : (set[d] ?? null); showDrive(d); }
    await loadBlanks();
    hideLibrary();
    start(true);
    if (set.some((m) => m.savedAt) || attached?.savedAt || attachedScsi.some((h) => h?.savedAt)) {
      notify(tr('前回保存したディスクを読み込みました'));
    }
  } catch (err) {
    status(err.message, true);
    if (!$('library').hidden) $('library-note').textContent = err.message;
  }
  loading = false;
}

function setFastLoad(on) {
  fastLoad = on;
  setPref('fast-load', on);
  x?.x68k_set_fast_load(on ? 1 : 0);
}

function openDisks(message) {
  flushDisks();
  const rows = set.map((disk, i) => {
    const at = disks.indexOf(disk);
    return el('div', { className: 'disk', 'data-disk': i },
      el('strong', {}, disk.from?.label ? `${disk.from.label} (${disk.name})` : disk.name),
      el('small', {}, [at >= 0 ? tr('ドライブ {0} に挿入中', at) : tr('未挿入'), disk.savedAt ? tr('{0} に保存', when(disk.savedAt)) : tr('書き込みなし')].join(tr('　／　'))),
      el('div', { className: 'row' },
        ...[0, 1].map((d) => button(tr('ドライブ {0} へ', d), () => { insert(d, disk); closePanel(); }, { disabled: at === d })),
        at >= 0 ? button(tr('取り出す'), () => { eject(at); openDisks(); }) : null,
        button(tr('書き出す'), () => download(disk.bytes, disk.name), { title: tr('ディスクイメージをファイルに保存') }),
        disk.blank ? confirmButton(tr('削除'), tr('本当に削除する'), () => deleteBlank(disk)) : null));
  });
  const wipe = confirmButton(tr('最初からやり直す'), tr('セーブを消して起動し直す'), async () => {
    await flushDisks();
    for (const disk of set) {
      if (!disk.original) continue;
      disk.bytes = disk.original;
      disk.savedAt = 0;
      await store.del('disks', disk.key).catch(() => { });
    }
    const own = set.filter((d) => !d.blank);
    if (game) for (const d of [0, 1]) { disks[d] = own[d] ?? null; showDrive(d); }
    closePanel();
    start(true);
    notify(tr('セーブを消して起動し直しました'));
  }, { id: 'wipe', disabled: !set.some((d) => d.savedAt && d.original) });
  openPanel(tr('ディスク'),
    message && el('p', { className: 'note done', role: 'status' }, message),
    note(tr('ゲームがディスクに書き込んだ内容は、このブラウザに自動で保存されます。元のファイルは変わりません。')),
    ...rows,
    el('label', { className: 'toggle option' },
      el('input', { type: 'checkbox', id: 'fast-load', checked: fastLoad, onchange: (e) => setFastLoad(e.target.checked) }),
      tr('読み込みを自動で速くする')),
    note(tr('ディスクの転送を速め、音が鳴っていない読み込み中は早送りします。うまく動かないソフトではオフにしてください。')),
    el('div', { className: 'actions' },
      button(tr('空のディスクを作る'), (e) => { e.currentTarget.disabled = true; createBlank(); }, { id: 'new-disk' }),
      wipe),
    note(tr('空のディスクはフォーマット済みで、セーブ用のユーザーディスクに使えます。作ったディスクは「最初からやり直す」でも残ります。')),
    ...hddSection(),
    ...scsiSection());
}

// ---- File exchange (FAT12 / FAT16 browser + Drive 1 transfer floppy) ----

function formatBytes(n) {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  return `${(n / (1024 * 1024)).toFixed(2)} MB`;
}

function liveDiskBytes(d) {
  if (!disks[d]) return null;
  if (running && !swapWait[d] && x?.x68k_has_disk(d)) {
    return output(x.x68k_export_disk(d, 0));
  }
  return disks[d].bytes;
}

async function openFileExchange(selectedId = null, pathParts = [], message = null, isErr = false) {
  await flushDisks();

  const sources = [];
  for (const d of [0, 1]) {
    if (disks[d]) {
      sources.push({
        id: `fdd:${d}`,
        label: `FDD ${d}: ${disks[d].name}`,
        bytes: () => liveDiskBytes(d),
      });
    }
  }
  mounted.forEach((h, slot) => {
    if (h) sources.push({ id: `sasi:${slot}`, label: `HD${slot}: ${h.name}`, bytes: () => imageOf(h) });
  });
  mountedScsi.forEach((h, id) => {
    if (h) sources.push({ id: `scsi:${id}`, label: `SC${id}: ${h.name}`, bytes: () => imageOf(h) });
  });

  const active = sources.find((s) => s.id === selectedId) ?? sources[0] ?? null;

  const sendFiles = async (fileList) => {
    const incoming = await Promise.all([...fileList].map(async (f) => ({
      name: f.name,
      bytes: new Uint8Array(await f.arrayBuffer()),
    })));
    if (!incoming.length) return;
    // Preserve existing files if drive 1 already holds a transfer floppy.
    const merged = [];
    if (disks[1]?.transfer) {
      const existing = parseFatImage(liveDiskBytes(1));
      if (existing) {
        for (const e of existing.tree) {
          if (!e.dir) merged.push({ name: e.name, bytes: e.read() });
        }
      }
    }
    merged.push(...incoming);
    let floppy;
    try {
      floppy = buildTransferFloppy(merged);
    } catch (err) {
      const msg = err.message === 'too many files'
        ? tr('ファイルが多すぎます')
        : tr('フロッピー容量（約 1.2 MB）を超えています');
      openFileExchange(active?.id ?? null, pathParts, msg, true);
      return;
    }
    const hadDisk = unmount(1);
    disks[1] = { key: 'transfer:1', name: 'transfer.xdf', original: floppy, bytes: floppy, savedAt: 0, transfer: true };
    if (running) {
      if (hadDisk) swapWait[1] = SWAP_FRAMES;
      else mount(1);
    }
    showDrive(1);
    openFileExchange('fdd:1', [], tr('ドライブ 1 に {0} 件のファイルを入れました（再起動不要）', incoming.length), false);
  };

  const picker = el('input', { type: 'file', multiple: true });
  picker.onchange = () => { if (picker.files?.length) sendFiles(picker.files); };
  const dropZone = el('div', { className: 'file-drop' },
    el('span', {}, tr('ここにファイルをドロップするか、選んでドライブ 1（交換用フロッピー）に入れます。再起動は不要です。')),
    el('label', { className: 'file' }, tr('ファイルを選ぶ'), picker));
  dropZone.ondragover = (e) => { e.preventDefault(); dropZone.classList.add('over'); };
  dropZone.ondragleave = () => dropZone.classList.remove('over');
  dropZone.ondrop = (e) => {
    e.preventDefault();
    dropZone.classList.remove('over');
    if (e.dataTransfer?.files?.length) sendFiles(e.dataTransfer.files);
  };

  const browseNodes = [];
  if (!sources.length) {
    browseNodes.push(note(tr('接続中のディスクがありません。')));
  } else {
    const sel = el('select', {}, ...sources.map((s) => el('option', { value: s.id, selected: s.id === active.id }, s.label)));
    sel.onchange = () => openFileExchange(sel.value, []);
    const controls = [
      sel,
      button(tr('更新'), () => openFileExchange(active.id, pathParts)),
    ];
    if (disks[1]?.transfer) {
      controls.push(button(tr('ドライブ 1 を空にする'), () => {
        unmount(1);
        disks[1] = null;
        showDrive(1);
        openFileExchange(null, []);
      }));
    }
    browseNodes.push(el('div', { className: 'row' }, ...controls));

    const parsed = parseFatImage(active.bytes());
    if (!parsed) {
      browseNodes.push(note(tr('FAT12 / FAT16 形式ではないため一覧表示できません。')));
    } else {
      let cur = parsed.tree;
      const validPath = [];
      for (const part of pathParts) {
        const sub = cur.find((e) => e.dir && e.name === part);
        if (!sub) break;
        validPath.push(part);
        cur = sub.children;
      }
      const pathBar = el('div', { className: 'row' },
        el('code', { className: 'grow' }, `\\${validPath.join('\\')}`),
        validPath.length > 0 && button(tr('上へ'), () => openFileExchange(active.id, validPath.slice(0, -1))));
      browseNodes.push(pathBar);

      if (!cur.length) {
        browseNodes.push(note(tr('空のフォルダです。')));
      } else {
        const rows = cur.map((e) => el('div', { className: 'file-row' },
          el('span', { className: 'fname', title: e.name }, e.dir ? `[${e.name}]` : e.name),
          el('span', { className: 'fsize' }, e.dir ? 'DIR' : formatBytes(e.size)),
          e.dir
            ? button(tr('開く'), () => openFileExchange(active.id, [...validPath, e.name]))
            : button(tr('ダウンロード'), () => download(e.read(), e.name))));
        browseNodes.push(el('div', { className: 'file-list' }, ...rows));
      }
    }
  }

  openPanel(tr('ファイル'),
    message && note(message, isErr ? 'error' : 'done'),
    el('h3', {}, tr('PC → X68k（ファイルを送る）')),
    dropZone,
    el('h3', {}, tr('X68k → PC（ファイルを取得）')),
    ...browseNodes);
}

// ---- Save states ----

const stateErrors = () => ['', tr('対応していない形式のステートです'), tr('別の IPL ROM で保存されたステートです'), tr('ステートが壊れているか、古い版で保存されています'), tr('保存したときと同じハードディスクを接続してください')];

function stateHost() {
  const first = set.find((d) => !d.blank) ?? set[0] ?? disks[0];
  return {
    group: hasHdd() ? (game ? `game:${game.id}/${[...mounted, ...mountedScsi].filter(Boolean).map((h) => h.key).join('+')}` : [...mounted, ...mountedScsi].filter(Boolean).map((h) => h.key).join('+')) : game ? `game:${game.id}` : first?.key ?? 'none',
    title: game?.title ?? ([...mounted, ...mountedScsi].find(Boolean) ?? first)?.name.replace(/\.[^.]+$/, '') ?? 'x68000',
    done: notify,
    capture() {
      flushDisks();
      for (const d of [0, 1]) if (swapWait[d]) mount(d);
      const t = el('canvas', { width: 192, height: 144 });
      t.getContext('2d').drawImage(canvas, 0, 0, 192, 144);
      return {
        meta: { game: game?.id ?? null, disks: disks.map((k) => k && { key: k.key, name: k.name }), hdds: mounted.map((h) => h && { key: h.key, name: h.name }), scsis: mountedScsi.map((h) => h && { key: h.key, name: h.name }), ...(mounted[0] && { hdd: { key: mounted[0].key, name: mounted[0].name } }) },
        core: output(x.x68k_save_state()),
        thumb: t.toDataURL('image/jpeg', 0.8),
      };
    },
    async restore(meta, core) {
      await flushDisks();
      // Hard disks created here start out identical, so compare their keys.
      const want = meta.hdds ?? Array.from({ length: mounted.length }, (_, i) => i ? null : meta.hdd ?? null);
      for (let i = 0; i < mounted.length; i++) {
        if ((want[i]?.key ?? null) !== (mounted[i]?.key ?? null)) {
          throw new Error(want[i]
            ? tr('先にハードディスク {0} を接続してください', String(want[i].name))
            : tr('このステートを読み込むには、ハードディスクを外してください'));
        }
      }
      const wantScsi = meta.scsis ?? Array(mountedScsi.length).fill(null);
      for (let i = 0; i < mountedScsi.length; i++) {
        if ((wantScsi[i]?.key ?? null) !== (mountedScsi[i]?.key ?? null)) {
          throw new Error(wantScsi[i]
            ? tr('先に SCSI ディスク {0} を接続してください', String(wantScsi[i].name))
            : tr('このステートを読み込むには、SCSI ディスクを外してください'));
        }
      }
      stage(core);
      const r = x.x68k_load_state();
      if (r) throw new Error(stateErrors()[r]);
      clearInput();
      audio.flush();
      const ops = [flushHdd()];
      for (const d of [0, 1]) {
        swapWait[d] = 0;
        disks[d] = null;
        if (x.x68k_has_disk(d)) {
          const bytes = output(x.x68k_export_disk(d, 0));
          const info = meta.disks?.[d] ?? { key: `file:${await digest(bytes)}`, name: `disk${d}.xdf` };
          let disk = set.find((k) => k.key === info.key);
          if (!disk) {
            const saved = await store.get('disks', info.key).catch(() => null);
            const key = String(info.key), name = String(info.name);
            disk = isBlankKey(key)
              ? blankDisk(key, { name, bytes: saved?.bytes ?? bytes, at: saved?.at })
              : { key, name, original: null, bytes: saved?.bytes ?? bytes, savedAt: saved?.at ?? 0 };
            if (disk.blank && !saved) ops.push(storeDisk(disk).catch(saveFailed));
            set.push(disk);
          }
          ops.push(persist(disk, bytes));
          disks[d] = disk;
        }
        showDrive(d);
      }
      draw();
      await Promise.all(ops);
    },
  };
}

// ---- Audio ----

let audio = null, audioOn = false, muted = localStorage.getItem('x68k-rs-muted') === '1';

const paused = () => panelOpen() || !$('library').hidden;

function openAudio() {
  audio.open().catch((err) => status(tr('音声を開始できませんでした: {0}', err.message), true));
}

function syncAudio() {
  const on = running && !fast && !muted && !paused() && audio.active;
  if (on === audioOn) return;
  audioOn = on;
  x.x68k_set_audio(on ? 1 : 0);
  if (!on) audio.flush();
}

function pumpAudio() {
  if (!audioOn) return;
  const n = x.x68k_audio_len();
  if (!n) return;
  audio.push(new Int16Array(x.memory.buffer, x.x68k_audio(), n).slice());
  x.x68k_audio_clear();
}

function showSound() {
  $('mute').setAttribute('aria-pressed', muted);
  $('volume').disabled = muted;
  audio?.setVolume($('volume').value / 100);
  localStorage.setItem('x68k-rs-muted', muted ? '1' : '0');
  localStorage.setItem('x68k-rs-volume', $('volume').value);
}

// ---- Running ----

function setFast(on) {
  fast = on;
  frames = 0;
  fpsAt = performance.now();
  $('fast').setAttribute('aria-pressed', fast);
}

// `discard` skips saving when the caller has already saved or replaced the disks.
function start(discard = false) {
  if (!discard) flushDisks();
  stage(gameIpl ?? roms.ipl); x.x68k_load_rom(0);
  stage(font ?? roms.cgrom); x.x68k_load_rom(1);
  const now = new Date();
  if (x.x68k_create(Math.floor(now.getTime() / 1000) - now.getTimezoneOffset() * 60) !== 0) {
    status(tr('ROM を読み込めませんでした'), true);
    return;
  }
  if (game?.cpu === 68030) x.x68k_set_cpu_68030(1);
  if (game?.ram) x.x68k_set_ram_mb(game.ram);
  if (game?.clock) x.x68k_set_clock_mhz(game.clock);
  x.x68k_set_fast_load(fastLoad ? 1 : 0);
  disks.forEach((disk, d) => { swapWait[d] = 0; if (disk) mount(d); });
  mountHdd();
  mountScsi();
  if (kernel) {
    stage(kernel);
    if (!x.x68k_boot_kernel(kernelBootdev, 0)) {
      status(tr('カーネルを起動できませんでした'), true);
      return;
    }
    if (net.configured && x.x68k_net_set_mac) {
      const [b0, b1, b2, b3, b4, b5] = localMac();
      x.x68k_net_set_mac(b0, b1, b2, b3, b4, b5);
      net.start();
    } else {
      net.stop();
    }
  } else {
    net.stop();
  }
  clearInput();
  setFast(false);
  audioOn = false;
  audio.flush();
  openAudio();
  $('reset').disabled = $('fast').disabled = $('open-states').disabled = false;
  $('start').textContent = tr('再起動');
  status('');
  hideLibrary();
  canvas.focus();
  if (!running) {
    running = true;
    refreshSetup();
    canvas.focus();
    last = fpsAt = performance.now();
    requestAnimationFrame(tick);
  }
}

function layout() {
  const mode = $('aspect').value;
  canvas.classList.toggle('stretch', mode === 'stretch');
  canvas.style.setProperty('--ratio', mode === 'native' ? canvas.width / canvas.height : 4 / 3);
}

function draw() {
  const w = x.x68k_width(), h = x.x68k_height();
  if (canvas.width !== w || canvas.height !== h) { canvas.width = w; canvas.height = h; layout(); }
  const px = new Uint8ClampedArray(x.memory.buffer, x.x68k_framebuffer(), w * h * 4);
  ctx.putImageData(new ImageData(px, w, h), 0, 0);
}

function runFrame(render) {
  for (const d of [0, 1]) if (swapWait[d] && --swapWait[d] === 0) mount(d);
  x.x68k_set_render(render ? 1 : 0);
  x.x68k_run_frame();
  mouse.frame();
  frames++;
  hudFrames++;
}

function updateHud(t = performance.now(), force = false) {
  const hud = $('hud');
  const show = hudOn && running && !paused();
  hud.hidden = !show;
  if (!show) return;
  const act = x.x68k_disk_activity ? x.x68k_disk_activity() : 0;
  for (let i = 0; i < 3; i++) if (act & (1 << i)) ledUntil[i] = t + 180;
  const netBit = net.active ? (net.activityAt > t ? 16 : net.connected ? 32 : 0) : 0;
  const mask = (ledUntil[0] > t ? 1 : 0) | (ledUntil[1] > t ? 2 : 0) | (ledUntil[2] > t ? 4 : 0) | (hurrying ? 8 : 0) | netBit;
  const ledChanged = mask !== hudLedMask;
  const elapsed = t - hudAt;
  if (!force && !ledChanged && elapsed < 400) return;
  hudLedMask = mask;
  if (elapsed >= 200) {
    hudFps = (hudFrames * 1000) / elapsed;
    hudFrames = 0;
    hudAt = t;
  }
  const budgetMs = (x.x68k_frame_seconds() || (1 / 60)) * 1000;
  const pct = `${Math.min(999, Math.round((frameMs / budgetMs) * 100))}%`;
  const cpu = `${x.x68k_cpu_kind()} ${x.x68k_clock_mhz()}MHz${fast ? ' · FF' : ''}`;
  const wasmMb = (x.memory.buffer.byteLength / (1 << 20)).toFixed(0);
  const jsHeap = performance.memory?.usedJSHeapSize
    ? ` · JS ${(performance.memory.usedJSHeapSize / (1 << 20)).toFixed(0)}MB`
    : '';
  const text =
    `FPS  ${hudFps.toFixed(1)} (${frameMs.toFixed(1)} ms/f)\n` +
    `CPU  ${pct} · ${cpu}\n` +
    `MEM  X68k ${x.x68k_ram_mb()}MB · WASM ${wasmMb}MB${jsHeap}\n` +
    `RES  ${canvas.width}×${canvas.height}`;
  hud.replaceChildren(
    text,
    el('div', { className: 'io' },
      el('span', { className: `led fdd${mask & 1 ? ' on' : ''}` }, 'FDD'),
      el('span', { className: `led hdd${mask & 2 ? ' on' : ''}` }, 'SASI'),
      el('span', { className: `led hdd${mask & 4 ? ' on' : ''}` }, 'SCSI'),
      el('span', { className: `led fast${mask & 8 ? ' on' : ''}` }, 'FAST'),
      net.active && el('span', { className: `led net${mask & 16 ? ' on' : mask & 32 ? ' link' : ''}` }, 'NET')),
  );
}

// Held input keeps the normal pace, so that key repeat is not sped up.
const hurry = () => !!x.x68k_hurrying() && !inputHeld && !held.size && !mouse.sent;

function tick(t) {
  requestAnimationFrame(tick);
  syncAudio();
  if (paused()) { last = fpsAt = hudAt = t; frames = hudFrames = 0; acc = 0; $('hud').hidden = true; return; }
  const dt = Math.min(Math.max((t - last) / 1000, 0), 0.1);
  acc = Math.min(acc + dt, 0.1);
  last = t;
  pollInput(dt);
  let ran = false;
  if (fast) {
    const until = performance.now() + 12;
    while (performance.now() < until) runFrame(false);
    runFrame(true);
    acc = 0;
    ran = true;
  } else if (hurry()) {
    // Loading in silence: run ahead.
    const until = performance.now() + HURRY_MS;
    x.x68k_audio_clear();
    do {
      for (const d of [0, 1]) if (swapWait[d] && --swapWait[d] === 0) mount(d);
      x.x68k_skip_frame();
      mouse.frame();
    } while (performance.now() < until && hurry());
    acc = 0;
    ran = true;
  } else {
    const budget = performance.now() + 16;
    for (let step = x.x68k_frame_seconds(); acc >= step; step = x.x68k_frame_seconds()) {
      acc -= step;
      const more = acc >= step && performance.now() + frameMs < budget;
      const t0 = performance.now();
      runFrame(!more);
      frameMs = frameMs ? frameMs * 0.8 + (performance.now() - t0) * 0.2 : performance.now() - t0;
      ran = true;
      if (!more) {
        if (acc >= step) acc = 0;
        break;
      }
    }
  }
  if (ran) { tapped = 0; pumpAudio(); net.pump(x, stage, output); draw(); }
  updateHud(t);
  const now = !fast && hurry();
  if (now !== hurrying) {
    hurrying = now;
    frames = 0;
    fpsAt = t;
    updateHud(t, true);
  }
  if (t - fpsAt >= 1000) {
    if (t >= holdUntil) status('');
    frames = 0;
    fpsAt = t;
    flushDisks();
  }
}

// ---- Input ----

const held = new Map();
const joyHeld = new Set();
let userShift = false, tapped = 0, padStart = false, padCount = 0;

function clearInput() {
  held.clear();
  joyHeld.clear();
  userShift = padStart = false;
  tapped = 0;
  mouse.reset();
}

const mouse = new Mouse(canvas, { core: () => x, active: () => running && !paused(), changed: () => hint() });

function setMouse(mode) {
  releaseAll();
  $('mouse').value = mode;
  mouse.setMode(mode);
  hint();
}

function hint() {
  const parts = [];
  if (game?.note) parts.push(game.note);
  const k = ACTIONS.map((a) => keyLabel(bindings.keys[a.id]));
  if (mouse.locked) parts.push(tr('マウスを操作中です。Esc で解放します'));
  else if (mouse.mode === 'on') {
    parts.push(mouse.free ? tr('画面の上でマウスを操作できます')
      : matchMedia('(pointer: coarse)').matches ? tr('なぞって移動、タップでクリック、2 本指のタップで右クリック')
        : tr('画面をクリックするとマウスを操作できます'));
  }
  if (mouse.mode === 'pad') parts.push(tr('{0} でポインタを移動、{1} で左クリック、{2} で右クリック', k.slice(0, 4).join(' '), k[4], k[5]));
  else if ($('keyjoy').checked) parts.push(tr('{0} で移動、{1} と {2} でボタン', k.slice(0, 4).join(' '), k[4], k[5]));
  if (padCount) parts.push(tr('ゲームパッド {0} 台を接続中', padCount));
  $('hint').textContent = parts.join(tr('　／　')) || tr('ドライブ 0 で 2 つのファイルか ZIP を選ぶと、両方のドライブに入ります。');
}

function pollInput(dt) {
  const list = pads();
  if (list.length !== padCount) { padCount = list.length; hint(); }
  let bits = tapped;
  for (const code of joyHeld) bits |= keyAction(code)?.bit ?? 0;
  bits = normalize(bits | (list[0] ? padBits(list[0]) : 0));
  if (mouse.mode === 'pad') { mouse.drive(bits, list[0]?.axes, dt); bits = 0; }
  inputHeld = !!(bits || (list[1] && padBits(list[1])));
  x.x68k_joystick(0, bits);
  x.x68k_joystick(1, normalize(list[1] ? padBits(list[1]) : 0));
  const down = !!list[0] && padHeld(list[0], 'start');
  if (down !== padStart) { padStart = down; x.x68k_key(ENTER, down ? 1 : 0); }
}

function press(e) {
  if (!running || e.metaKey) return;
  const action = ($('keyjoy').checked || mouse.mode === 'pad') && keyAction(e.code);
  let k;
  if (action) {
    e.preventDefault();
    if (action.bit) {
      if (!e.repeat) tapped |= action.bit;
      joyHeld.add(e.code);
      return;
    }
    k = { code: ENTER };
  } else {
    k = bindings.extra[e.code] ? { code: bindings.extra[e.code] } : translate(e);
  }
  if (!k) return;
  e.preventDefault();
  if (k.code === SHIFT) userShift = true;
  if (k.shift !== undefined && k.shift !== userShift) {
    x.x68k_key(SHIFT, k.shift ? 1 : 0);
    x.x68k_key(k.code, 1);
    x.x68k_key(k.code, 0);
    x.x68k_key(SHIFT, userShift ? 1 : 0);
    return;
  }
  held.set(e.code, k.code);
  x.x68k_key(k.code, 1);
}

function release(e) {
  if (joyHeld.delete(e.code)) { e.preventDefault(); return; }
  const code = held.get(e.code);
  if (code === undefined) return;
  e.preventDefault();
  held.delete(e.code);
  if (code === SHIFT) userShift = false;
  x.x68k_key(code, 0);
}

function releaseAll() {
  for (const code of held.values()) x.x68k_key(code, 0);
  held.clear();
  joyHeld.clear();
  userShift = false;
  mouse.letGo();
}

// ---- Wiring ----

async function openLibrary() {
  releaseAll();
  mouse.release();
  await flushDisks();
  if (config.home && canStart()) { location.href = config.home; return; }
  $('library-note').textContent = config.bundled && canStart()
    ? tr('Rust と WebAssembly で作った、ブラウザで動く X68000 エミュレータです。選ぶとすぐに起動します。')
    : canStart()
      ? tr('ゲームを選ぶと起動します。手元のディスクは、ここへドロップするかドライブのボタンから選べます。')
      : tr('遊ぶには、先に上のボタンから IPL ROM と CGROM を選んでください。');
  showLibrary(await store.keys('disks').catch(() => []), launch);
  if (config.bundled) {
    $('library-more').replaceChildren(...libraryFooter({
      accept: $('disk0').accept,
      open: async (files) => { if (await openFiles(0, files) && !running && canStart() && (disks[0] || hasHdd())) start(); },
    }));
    $('close-library').hidden = !running;
  }
  refreshSetup();
}

function hideLibrary() {
  $('library').hidden = true;
  refreshSetup();
  if (running) canvas.focus();
}

function showFont() {
  $('open-fonts').hidden = !hasFonts(!!roms.cgrom);
  $('open-fonts').textContent = tr('フォント: {0}', currentFont().label);
}

canvas.addEventListener('keydown', press);
canvas.addEventListener('keyup', release);
canvas.addEventListener('blur', releaseAll);
$('start').onclick = () => start();
$('reset').onclick = () => { if (kernel) { start(); return; } clearInput(); x.x68k_reset(); x.x68k_audio_clear(); audio.flush(); canvas.focus(); };
$('fast').onclick = () => { setFast(!fast); syncAudio(); canvas.focus(); };
$('open-library').onclick = () => ($('library').hidden ? openLibrary() : hideLibrary());
$('close-library').onclick = hideLibrary;
$('library').addEventListener('keydown', (e) => { if (e.code === 'Escape' && running) hideLibrary(); });

const panel = (id, open) => { $(id).onclick = () => { releaseAll(); open(); }; };
panel('open-states', () => openStates(stateHost()));
panel('open-disks', openDisks);
panel('open-files', () => openFileExchange());
panel('hdd', openDisks);
panel('open-keys', () => openControls(hint));
const about = () => openAbout({
  roms: { ipl: romNames.ipl, cgrom: romNames.cgrom ?? (font ? currentFont().label : null) }, ownRoms, savedRoms,
  open: async (files) => {
    try {
      const list = await Promise.all(files.map(async (f) => ({ name: f.name, bytes: await read(f) })));
      const rest = await takeRoms(list);
      about();
      if (rest.length === list.length) status(tr('ROM が見つかりませんでした'), true);
    } catch (err) { status(err.message, true); }
  },
  forget: async () => {
    await flushDisks();
    await Promise.all(Object.keys(sizes).map((k) => store.del('roms', k).catch(() => { })));
    location.reload();
  },
});
panel('open-about', about);
panel('open-fonts', () => openFonts(() => roms.cgrom, (b) => {
  font = currentFont().id === 'machine' ? null : b;
  showFont();
  ready();
  if (running) {
    stage(b);
    x.x68k_set_font();
    notify(tr('これから描かれる文字に反映されます'));
  }
}, running));
const focusScreen = () => { if (running && !paused()) canvas.focus(); };
$('close-panel').onclick = closePanel;
$('panel').addEventListener('click', (e) => { if (e.target === $('panel')) closePanel(); });
$('panel').addEventListener('close', focusScreen);

$('mouse').onchange = () => {
  setMouse($('mouse').value);
  saveMode(game, mouse.mode);
  if (running) canvas.focus();
};
setMouse(modeFor(null));

$('keyjoy').checked = localStorage.getItem('x68k-rs-keyjoy') === '1';
$('keyjoy').onchange = () => {
  localStorage.setItem('x68k-rs-keyjoy', $('keyjoy').checked ? '1' : '0');
  hint();
  if (running) canvas.focus();
};

hudOn = localStorage.getItem('x68k-rs-hud') === '1';
$('hud-toggle').checked = hudOn;
$('hud-toggle').onchange = () => {
  hudOn = $('hud-toggle').checked;
  localStorage.setItem('x68k-rs-hud', hudOn ? '1' : '0');
  hudFrames = 0;
  hudAt = performance.now();
  updateHud(hudAt, true);
  if (running) canvas.focus();
};

$('aspect').value = pref('aspect', '4:3');
if (!$('aspect').value) $('aspect').value = '4:3';
$('aspect').onchange = () => { setPref('aspect', $('aspect').value); layout(); if (running) canvas.focus(); };
layout();
$('fullscreen').hidden = !document.fullscreenEnabled;
$('fullscreen').onclick = () => {
  (document.fullscreenElement ? document.exitFullscreen() : document.documentElement.requestFullscreen()).catch(() => { });
  if (running) canvas.focus();
};
const showFullscreen = () => { $('fullscreen').textContent = document.fullscreenElement ? tr('全画面を終了') : tr('全画面'); };
document.addEventListener('fullscreenchange', showFullscreen);

$('volume').value = localStorage.getItem('x68k-rs-volume') ?? 100;
$('mute').onclick = () => {
  muted = !muted;
  showSound();
  if (running) { syncAudio(); canvas.focus(); }
};
$('volume').oninput = showSound;
// Hand the arrow keys back to the machine after dragging the slider.
$('volume').onpointerup = () => { if (running) canvas.focus(); };
for (const type of ['pointerdown', 'keydown']) addEventListener(type, () => audio?.resume(), true);
showSound();

const read = async (f) => new Uint8Array(await f.arrayBuffer());
for (const kind of Object.keys(sizes)) {
  $(kind).onchange = async (e) => {
    const f = e.target.files[0];
    e.target.value = '';
    if (!f) return;
    const file = { name: f.name, bytes: await read(f) };
    if (isArchive(file.bytes) || (romKind(file) && romKind(file) !== kind)) { await openFiles(0, [f]); return; }
    if (useRom(kind, file) && !$('library').hidden) openLibrary();
  };
}

function relabel() {
  if (!x) status(tr('読み込み中…'));
  $('lang').textContent = lang === 'ja' ? 'English' : '日本語';
  $('lang').lang = lang === 'ja' ? 'en' : 'ja';
  $('start').textContent = running ? tr('再起動') : tr('起動');
  if (config.bundled) {
    for (const e of [$('open-library'), $('library').querySelector('h2')]) e.textContent = tr('ソフト一覧');
    $('library').setAttribute('aria-label', tr('ソフト一覧'));
  }
  for (const d of [0, 1]) showDrive(d);
  showHdd();
  showFont();
  showFullscreen();
  hint();
  if (x) ready();
  if (running) holdUntil = 0;
  if (running) status('');
  if (!$('library').hidden) openLibrary();
}
$('lang').onclick = () => {
  setLang(lang === 'ja' ? 'en' : 'ja');
  const url = new URL(location.href);
  if (url.searchParams.has('lang')) { url.searchParams.set('lang', lang); history.replaceState(null, '', url); }
  relabel();
  if (running) canvas.focus();
};
relabel();
for (const d of [0, 1]) {
  $(`disk${d}`).onchange = (e) => {
    const chosen = [...e.target.files];
    e.target.value = '';
    openFiles(d, chosen);
  };
  $(`eject${d}`).onclick = () => { eject(d); if (running) canvas.focus(); };
}

const hasFiles = (e) => e.dataTransfer?.types.includes('Files');
addEventListener('dragover', (e) => { if (hasFiles(e)) { e.preventDefault(); document.body.classList.add('dragging'); } });
addEventListener('dragleave', (e) => { if (!e.relatedTarget) document.body.classList.remove('dragging'); });
addEventListener('drop', async (e) => {
  if (!hasFiles(e)) return;
  e.preventDefault();
  document.body.classList.remove('dragging');
  if (panelOpen()) return;
  const before = disks[0], beforeHdd = [...mounted, ...mountedScsi].map((h) => h?.key ?? '').join(), could = canStart();
  await openFiles(0, e.dataTransfer.files);
  if (!running && canStart() && (disks[0] || hasHdd()) && (disks[0] !== before || [...mounted, ...mountedScsi].map((h) => h?.key ?? '').join() !== beforeHdd || !could)) start();
});

addEventListener('pagehide', flushDisks);
document.addEventListener('visibilitychange', () => { if (document.hidden) flushDisks(); });

try {
  ({ instance: { exports: x } } = await WebAssembly.instantiate(await fetchBytes(new URL('./x68k.wasm', import.meta.url).href), {}));
  audio = new AudioOut(x.x68k_sample_rate());
  showSound();
  ready();
  showDrive(0);
  await loadBlanks();
  hdds = await listHdds();
  scsis = await listHdds('scsi');
  mounted[0] = await rememberedHdd(null);
  mountedScsi = Array.from({ length: 7 }, (_, i) => null);
  (await rememberedScsi(null)).forEach((h, i) => { if (h && i < 7) mountedScsi[i] = h; });
  showHdd();
  const listing = config.media ? loadGames() : null;
  if (config.bundled) await listing;
  const served = await Promise.all([['ipl', 'iplrom.dat'], ['cgrom', 'cgrom.dat']].map(async ([kind, name]) => {
    const b = config.media && !config.bundled ? await fetchBytes(`${config.media}${name}`).catch(() => null) : null;
    if (b?.length === sizes[kind]) return acceptRom(kind, b, name);
    const saved = await store.get('roms', kind).catch(() => null);
    if (saved?.bytes?.length === sizes[kind]) savedRoms = acceptRom(kind, saved.bytes, saved.name);
    else if (kind === 'ipl' && listedIpl) {
      // A ROM chosen by the user wins over the bundled one.
      const [f] = await fetchBytes(listedIpl).then((a) => unpack(a, ROM_EXT)).catch(() => []);
      if (f?.bytes) acceptRom(kind, f.bytes, f.name);
    }
    return false;
  }));
  ownRoms = !served.every(Boolean);
  if (config.media) [font] = await Promise.all([initFonts(!!roms.cgrom), listing]);
  showFont();
  ready();
  const cli = await fetch('cli.json').then((r) => r.ok ? r.json() : null).catch(() => null);
  if (cli?.files?.length) {
    const files = await Promise.all(cli.files.map(async (f) => new File([await fetchBytes(f.url)], f.name)));
    await openFiles(0, files);
    hideLibrary();
    if (canStart() && (disks[0] || hasHdd())) start();
  } else if (games.length) {
    $('open-library').hidden = false;
    const params = new URLSearchParams(location.search);
    const wanted = games.find((g) => g.id === (params.get('run') ?? params.get('game')));
    if (wanted && canStart()) await launch(wanted);
    // With a home page, arriving without a game is for opening one's own disks.
    else if (!config.home || !canStart()) await openLibrary();
  } else if (config.media && !config.bundled) {
    const b = await fetchBytes(`${config.media}disk.xdf`).catch(() => null);
    if (b && supported(b)) await openFiles(0, [new File([b], 'disk.xdf')]);
  }
} catch (err) {
  status(tr('WebAssembly を読み込めませんでした: {0}', err.message), true);
}
