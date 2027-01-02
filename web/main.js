import { tr, lang, setLang } from './i18n.js';
import { config } from './config.js';
import { showSetup, libraryFooter } from './setup.js';
import { AudioOut } from './audio.js';
import { openControls } from './controls.js';
import { modeFor, saveMode } from './mouse.js';
import { store, pref, setPref } from './store.js';
import { DISK_EXT, HDD_EXT, HDS_EXT, ROM_EXT, isArchive, unpack, gunzip, byName } from './files.js';
import { games, ipl as listedIpl, ipl30 as listedIpl30, loadGames, showLibrary } from './library.js';
import { openStates } from './states.js';
import { registerBuiltHdd } from './hdd.js';
import { buildSxWindowHdd, buildLinuxHdd, buildXcHdd, buildExeHdd } from './sasi-build.js';
import { buildDoomScsi, patchFloppyAutoexec } from './scsi-build.js';
import { openFileExchange } from './file-panel.js';
import { openSettingsPanel } from './disk-panel.js';
import { PRESETS } from './settings-panel.js';
import { createHud } from './hud.js';
import { createInput } from './input.js';
import { createRoms } from './rom.js';
import { createMedia } from './media.js';
import { createStateHost } from './state-host.js';
import { EmuClient } from './emu-client.js';
import { NetBridge, localMac } from './net.js';
import { $, closePanel, panelOpen } from './ui.js';

const canvas = $('screen');
const ctx = canvas.getContext('2d', { alpha: false });
const read = async (f) => new Uint8Array(await f.arrayBuffer());

let game = null; // Library entry being played.
let gameIpl = null; // Per-game IPL ROM override (e.g. X68030 IPLROM30.DAT).
let kernel = null; // Direct-boot ELF kernel bytes, if any.
let kernelBootdev = 0;

let emu = null, running = false, fast = false, lastPaused = false, lastInputBusy = false, clearing = false;
let last = 0, flushAt = 0, holdUntil = 0, loading = false;
let ledFddUntil = 0, ledHddUntil = 0;
let keyjoy = localStorage.getItem('x68k-rs-keyjoy') === '1';
let hudEnabled = localStorage.getItem('x68k-rs-hud') === '1';
let chassisEnabled = localStorage.getItem('x68k-rs-chassis') === '1';
let aspect = pref('aspect', '4:3');
if (!['4:3', 'native', 'stretch'].includes(aspect)) aspect = '4:3';
let hwCpu = Number(pref('cpu', 0)) || 0;
let hwDirty = false;
let hwClock = Number(pref('clock', 0)) || 0;
let hwRam = Number(pref('ram', 0)) || 0;
let hwIpl = pref('ipl', 'auto');
if (!['auto', 'ipl10', 'ipl30'].includes(hwIpl)) hwIpl = 'auto';
let cachedIpl30 = null;
const net = new NetBridge(config.netWs, (frame) => emu?.netRx(frame));

function status(text, error = false, hold = error) {
  $('status').textContent = text;
  $('status').classList.toggle('error', error);
  holdUntil = hold ? performance.now() + 5000 : 0;
}
const notify = (text) => status(text, false, true);

function label(kind, text, loaded) {
  const l = $('l-' + kind);
  l.classList.toggle('loaded', loaded);
  l.firstChild.textContent = text;
  l.title = text;
}

async function fetchBytes(url) {
  const r = await fetch(url);
  if (!r.ok) throw new Error(tr('{0} を取得できませんでした（{1}）', decodeURIComponent(url.split('/').pop()), r.status));
  return new Uint8Array(await r.arrayBuffer());
}

const paused = () => panelOpen() || !$('library').hidden;

const roms = createRoms({
  label,
  status,
  notify,
  ready,
  refreshSetup,
  openLibrary,
  running: () => running,
  core: () => emu,
  fetchBytes,
});

const media = createMedia({
  core: () => emu,
  running: () => running,
  game: () => game,
  label,
  status,
  notify,
  refreshSetup,
  start,
  openSettings: (message) => openUnifiedSettings(null, message),
  scsiDriver: () => config.media ? fetchBytes(new URL('doom/scsi_driver.bin', new URL(config.media, location.href)).href) : Promise.resolve(null),
  read,
});

const hud = createHud($('hud'), {
  canvas,
  net,
  running: () => running,
  paused,
  fast: () => fast,
});

const input = createInput(canvas, {
  core: () => emu,
  running: () => running,
  paused,
  game: () => game,
  keyjoy: () => keyjoy,
});

function ready() {
  $('start').disabled = !roms.canStart();
  if (!running) status(roms.canStart() ? tr('起動できます') : tr('IPL ROM と CGROM を選んでください'));
  refreshSetup();
}

function refreshSetup() {
  const show = !!emu && roms.ownRoms() && !running && $('library').hidden && !(config.bundled && roms.canStart());
  $('setup').hidden = !show;
  // The guide and the help panel take ROMs; only the library needs these buttons.
  $('roms').hidden = !(roms.ownRoms() && !$('library').hidden && !(config.bundled && roms.canStart()));
  canvas.hidden = show;
  if (!show) return;
  showSetup({
    roms: roms.setupNames(),
    disk: [...media.disks, ...media.mounted].filter(Boolean).map((d) => d.name).join(', '),
    canStart: roms.canStart(),
    accept: $('disk0').accept,
    open: (files) => openFiles(0, files),
    start: () => start(),
  });
}

// ---- Library & file loading ----

function syncUrl(g) {
  document.title = g ? `${g.title} - x68k-online-rs` : 'x68k-online-rs';
  const url = new URL(location.href);
  for (const k of ['exe', 'fd0', 'fd1', 'preset', 'cpu', 'clock', 'ram', 'ipl', 'mouse']) {
    url.searchParams.delete(k);
  }
  for (let i = 0; i < 8; i++) url.searchParams.delete(`hd${i}`);
  for (let i = 0; i < 7; i++) url.searchParams.delete(`sc${i}`);
  if (g) url.searchParams.set('run', g.id);
  else url.searchParams.delete('run');
  history.replaceState(null, '', url);
}

function setGame(g) {
  game = g;
  syncUrl(g);
  input.mouse.release();
  input.setMouse(modeFor(g));
}

/** Puts local files into drive `d` onward. */
async function openFiles(d, list) {
  if (!emu || !list.length) return;
  try {
    const files = (await Promise.all([...list].map(async (f) => ({ name: f.name, bytes: await read(f) })))).sort(byName);
    const rest = await roms.take(files);
    if (!rest.length) return;
    const all = await media.expand(rest);
    const good = [];
    for (const f of all) {
      if (!HDD_EXT.test(f.name) && !HDS_EXT.test(f.name) && await media.supported(f.bytes)) good.push(f);
    }
    const hard = all.filter(media.isHdd);
    const scsi = all.filter(media.isScsi);
    const bad = all.filter((f) => !good.includes(f) && !media.isHdd(f) && !media.isScsi(f));
    if (good.length || hard.length || scsi.length) {
      await media.flushDisks();
      const fresh = !running || d === 0;
      const added = [];
      for (const f of hard.slice(0, media.mounted.length)) added.push(await media.addHdd(f));
      const addedScsi = [];
      for (const f of scsi.slice(0, media.mountedScsi.length)) addedScsi.push(await media.addScsi(f));
      if (fresh && (game || !running)) {
        for (const i of [0, 1]) await media.eject(i);
        media.set = [];
        const left = !!game;
        setGame(null);
        kernel = null;
        gameIpl = null;
        kernelBootdev = 0;
        if (left) {
          media.hdds = media.hdds.filter((e) => !e.built);
          media.scsis = media.scsis.filter((e) => !e.built);
        }
        if (!added.length && left) { media.mounted.fill(null); media.mounted[0] = await media.rememberedHdd(null); media.showHdd(); }
      }
      if (added.length) {
        media.mounted.fill(null);
        added.forEach((h, i) => { media.mounted[i] = h; });
        media.rememberHdd();
      }
      if (addedScsi.length) {
        media.mountedScsi.fill(null);
        addedScsi.forEach((h, i) => { media.mountedScsi[i] = h; });
        media.rememberScsi();
      }
      const made = [];
      for (const f of good) {
        const disk = await media.makeDisk(f);
        if (!media.set.includes(disk)) media.set.push(disk);
        made.push(disk);
      }
      for (const [i, disk] of made.slice(0, 2 - d).entries()) await media.insert(d + i, disk);
      if (fresh) await media.loadBlanks();
      hideLibrary();
      ready();
      if ((added.length || addedScsi.length) && running) {
        await start(true);
        notify(tr('{0} を接続して再起動しました', [...added, ...addedScsi].map((h) => h.name).join(', ')));
      }
      if (made.some((m) => m.savedAt) || added.some((h) => h.savedAt) || addedScsi.some((h) => h.savedAt)) notify(tr('前回保存したディスクを読み込みました'));
      if (running) canvas.focus();
    }
    if (!bad.length) return true;
    status(tr('{0} は対応していない形式です（XDF・HDM・DIM・D88・HDF・HDS・ZIP・LZH に対応）', bad[0].name), true);
  } catch (err) {
    status(err.message, true);
  }
}

async function launch(g) {
  if (loading) return;
  if (!roms.canStart()) { status(tr('IPL ROM と CGROM を選んでください'), true); hideLibrary(); return; }
  loading = true;
  openAudio();
  status(tr('{0} を読み込み中…', g.title));
  try {
    let nextIpl = null;
    if (g.ipl) {
      const raw = await fetchBytes(g.ipl);
      const found = isArchive(raw)
        ? (await unpack(raw, ROM_EXT)).find((f) => f.bytes.length === roms.sizes.ipl)
        : (raw.length === roms.sizes.ipl ? { bytes: raw } : null);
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
      return (await media.expand([{ name, bytes: await fetchBytes(d.url) }], DISK_EXT)).map((f) => ({ ...f, from: d }));
    }))).flat();
    if (g.autoexec && files[0]) {
      files[0] = { ...files[0], bytes: patchFloppyAutoexec(files[0].bytes, g.autoexec) };
    }
    for (const f of files) {
      if (!await media.supported(f.bytes)) throw new Error(tr('{0} は対応していない形式です', f.name));
    }
    await media.flushDisks();
    const prefix = `game:${g.id}`;
    const made = await Promise.all(files.map((f) => media.makeDisk(f, prefix)));
    made.forEach((disk, i) => { disk.from = files[i].from; });
    media.hdds = media.hdds.filter((e) => !e.built);
    media.scsis = media.scsis.filter((e) => !e.built);
    const builtHdd = g.hdd?.fromDisks
      ? await registerBuiltHdd(media.hdds, {
        key: `hdd:game:${g.id}`,
        name: g.hdd.name || `${g.id}.hdf`,
        bytes: (g.hdd.builder === 'xc' ? buildXcHdd : buildSxWindowHdd)(files.map((f) => f.bytes)),
      })
      : g.hdd?.fromZip
        ? await (async () => {
          const [baseRaw, zipRaw] = await Promise.all([fetchBytes(g.hdd.baseDisk), fetchBytes(g.hdd.fromZip)]);
          const [base] = await unpack(baseRaw, DISK_EXT);
          const linuxFiles = (await unpack(zipRaw, /\.(x|sys|img)$/i, 16 << 20)).filter((f) => f.bytes);
          return registerBuiltHdd(media.hdds, {
            key: `hdd:game:${g.id}`,
            name: g.hdd.name || `${g.id}.hdf`,
            bytes: buildLinuxHdd(base.bytes, linuxFiles),
          });
        })()
        : g.hdd?.fromExe
          ? await (async () => {
            const [baseRaw, exeRaw] = await Promise.all([fetchBytes(g.hdd.baseDisk), fetchBytes(g.hdd.fromExe)]);
            const [base] = await unpack(baseRaw, DISK_EXT);
            const exeName = g.hdd.exeName || decodeURIComponent(new URL(g.hdd.fromExe).pathname.split('/').pop()).toUpperCase();
            return registerBuiltHdd(media.hdds, {
              key: `hdd:game:${g.id}`,
              name: g.hdd.name || `${g.id}.hdf`,
              bytes: buildExeHdd(base.bytes, exeName, exeRaw),
            });
          })()
          : null;
    const builtScsi = nextScsiBytes
      ? await registerBuiltHdd(media.scsis, {
        key: `scsi:game:${g.id}`,
        name: nextScsiName,
        bytes: nextScsiBytes,
      })
      : null;
    const attached = await media.rememberedHdd(g, builtHdd);
    const attachedScsi = await media.rememberedScsi(g, builtScsi ? [builtScsi] : []);
    media.set = made;
    gameIpl = nextIpl;
    kernel = nextKernel;
    kernelBootdev = Number(g.bootdev ?? 0) >>> 0;
    setGame(g);
    media.mounted.fill(null);
    attached.forEach((h, i) => { if (h && i < media.mounted.length) media.mounted[i] = h; });
    media.mountedScsi.fill(null);
    attachedScsi.forEach((h, i) => { if (h && i < media.mountedScsi.length) media.mountedScsi[i] = h; });
    media.showHdd();
    const bootHdd = !!((g.hdd?.fromDisks || g.hdd?.fromZip || g.hdd?.fromExe) && attached.length);
    for (const d of [0, 1]) { media.disks[d] = bootHdd ? null : (media.set[d] ?? null); media.showDrive(d); }
    await media.loadBlanks();
    hideLibrary();
    await start(true);
    if (media.set.some((m) => m.savedAt) || attached.some((h) => h?.savedAt) || attachedScsi.some((h) => h?.savedAt)) {
      notify(tr('前回保存したディスクを読み込みました'));
    }
  } catch (err) {
    status(err.message, true);
    if (!$('library').hidden) $('library-note').textContent = err.message;
  }
  loading = false;
}

// ---- Audio ----

let audio = null, audioOn = false, muted = localStorage.getItem('x68k-rs-muted') === '1';

function openAudio() {
  audio.open().catch((err) => status(tr('音声を開始できませんでした: {0}', err.message), true));
}

function syncAudio() {
  const on = running && !fast && !muted && !paused() && audio.active;
  if (on === audioOn) return;
  audioOn = on;
  emu?.setAudio(on);
  if (!on) audio.flush();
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
  emu?.setFast(fast);
  $('fast').setAttribute('aria-pressed', fast);
}

async function resolveIpl() {
  if (hwIpl === 'ipl10') return roms.ipl();
  if (hwIpl === 'ipl30') {
    if (!cachedIpl30) {
      const candidates = [
        listedIpl30,
        new URL(`${config.media}iplrom30.dat`, location.href).href,
        new URL(`${config.media}sharp/X68BIOS3.LZH`, location.href).href,
      ].filter(Boolean);
      for (const u of candidates) {
        try {
          const raw = await fetchBytes(u);
          const [f] = isArchive(raw) ? await unpack(raw, ROM_EXT) : [{ bytes: raw }];
          if (f?.bytes?.length === roms.sizes.ipl) { cachedIpl30 = f.bytes; break; }
        } catch { }
      }
    }
    if (cachedIpl30) return cachedIpl30;
  }
  return gameIpl ?? roms.ipl();
}

// `discard` skips saving when the caller has already saved or replaced the disks.
async function start(discard = false) {
  if (!discard) await media.flushDisks();
  media.clearPending();
  hwDirty = false;
  const now = new Date();
  const mac = kernel && net.configured ? localMac() : null;
  const res = await emu.start({
    ipl: await resolveIpl(),
    cgrom: roms.cgrom(),
    unixTime: Math.floor(now.getTime() / 1000) - now.getTimezoneOffset() * 60,
    cpu: hwCpu || (game?.cpu ?? 0),
    ram: hwRam || (game?.ram ?? 0),
    clock: hwClock || (game?.clock ?? 0),
    fastLoad: media.fastLoad(),
    disks: media.disks.map((d) => d?.bytes ?? null),
    hdds: media.hddStartList(),
    scsis: media.scsiStartList(),
    kernel,
    bootdev: kernelBootdev,
    mac,
  });
  if (!res.ok) {
    status(res.error === 'kernel' ? tr('カーネルを起動できませんでした') : tr('ROM を読み込めませんでした'), true);
    return;
  }
  if (mac) net.start();
  else net.stop();
  input.clear();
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
    $('led-power')?.classList.add('on');
    lastPaused = false;
    emu.setPaused(false);
    refreshSetup();
    canvas.focus();
    last = flushAt = performance.now();
    requestAnimationFrame(tick);
  }
}

function layout() {
  const wrap = $('screen-wrap');
  wrap.classList.toggle('stretch', aspect === 'stretch');
  wrap.style.setProperty('--ratio', aspect === 'native' ? canvas.width / canvas.height : 4 / 3);
}

function updateChassis(now, stats) {
  if (!stats) return;
  const act = stats.diskActivity || 0;
  if (act & 1) ledFddUntil = now + 140;
  if (act & 6) ledHddUntil = now + 140;
  const fddOn = now < ledFddUntil;
  $('led-fdd0')?.classList.toggle('on', fddOn && !!media.disks[0]);
  $('led-fdd1')?.classList.toggle('on', fddOn && !media.disks[0] && !!media.disks[1]);
  $('led-hdd')?.classList.toggle('on', now < ledHddUntil);
  const spec = $('chassis-spec');
  if (spec && stats.cpuKind) {
    spec.textContent = `${stats.cpuKind} · ${stats.clockMhz}MHz · ${stats.ramMb}MB`;
  }
}

function drawFrame(buf, w, h, stats) {
  if (canvas.width !== w || canvas.height !== h) {
    canvas.width = w;
    canvas.height = h;
    layout();
  }
  ctx.putImageData(new ImageData(new Uint8ClampedArray(buf), w, h), 0, 0);
  emu.recycle(buf);
  const now = performance.now();
  updateChassis(now, stats);
  hud.update(now, false, stats);
}

function tick(t) {
  requestAnimationFrame(tick);
  syncAudio();
  const isPaused = paused();
  if (isPaused !== lastPaused) {
    lastPaused = isPaused;
    emu.setPaused(isPaused);
  }
  if (isPaused) {
    last = flushAt = t;
    hud.hide(t);
    return;
  }
  const dt = Math.min(Math.max((t - last) / 1000, 0), 0.1);
  last = t;
  input.poll(dt);
  input.mouse.frame();
  input.resetTapped();
  const busy = input.isBusy();
  if (busy !== lastInputBusy) {
    lastInputBusy = busy;
    emu.setInputBusy(busy);
  }
  if (t - flushAt >= 1000) {
    if (t >= holdUntil) status('');
    flushAt = t;
    media.flushDisks();
  }
}

// ---- Wiring ----

async function openLibrary() {
  input.releaseAll();
  input.mouse.release();
  await media.flushDisks();
  if (config.home && roms.canStart()) { location.href = config.home; return; }
  syncUrl(null);
  $('library-note').textContent = config.bundled && roms.canStart()
    ? tr('Rust と WebAssembly で作った、ブラウザで動く X68000 エミュレータです。選ぶとすぐに起動します。')
    : roms.canStart()
      ? tr('ゲームを選ぶと起動します。手元のディスクは、ここへドロップするかドライブのボタンから選べます。')
      : tr('遊ぶには、先に上のボタンから IPL ROM と CGROM を選んでください。');
  showLibrary(await store.keys('disks').catch(() => []), launch);
  if (config.bundled) {
    $('library-more').replaceChildren(...libraryFooter({
      accept: $('disk0').accept,
      open: async (files) => { if (await openFiles(0, files) && !running && roms.canStart() && (media.disks[0] || media.hasHdd())) start(); },
    }));
    $('close-library').hidden = !running;
  }
  refreshSetup();
}

function hideLibrary() {
  $('library').hidden = true;
  refreshSetup();
  if (running) {
    syncUrl(game);
    canvas.focus();
  }
}

canvas.addEventListener('keydown', input.press);
canvas.addEventListener('keyup', input.release);
canvas.addEventListener('blur', input.releaseAll);
$('start').onclick = () => start();
$('reset').onclick = async () => {
  if (kernel) { start(); return; }
  input.clear();
  await emu.reset();
  audio.flush();
  canvas.focus();
};
$('fast').onclick = () => { setFast(!fast); syncAudio(); canvas.focus(); };
$('open-library').onclick = () => ($('library').hidden ? openLibrary() : hideLibrary());
$('close-library').onclick = hideLibrary;
$('library').addEventListener('keydown', (e) => { if (e.code === 'Escape' && running) hideLibrary(); });

const panel = (id, open) => { $(id).onclick = () => { input.releaseAll(); open(); }; };
panel('open-states', () => openStates(createStateHost({
  core: () => emu,
  canvas,
  game: () => game,
  media,
  input,
  audio: () => audio,
  notify,
})));
panel('open-files', () => openFileExchange(media.fileHost()));
panel('hdd', () => openUnifiedSettings('hdd'));
function applyChassisMode(on) {
  const sidebar = $('sidebar');
  const sideTop = $('side-top');
  const chassis = $('chassis');
  const dock = $('dock');
  const brand = document.querySelector('h1.brand');
  if (!sidebar || !sideTop || !chassis || !dock || !brand) return;
  document.body.classList.toggle('sidebar-ui', on);
  const btns = chassis.querySelector('.tower-btns');
  const bays = chassis.querySelectorAll('.fdd-bay');
  bays[0].append($('l-disk0'), $('eject0'));
  bays[1].append($('l-disk1'), $('eject1'));
  if (on) {
    btns.append($('start'), $('reset'), $('hdd'));
    sideTop.replaceChildren(brand);
    sideTop.after(dock);
    sidebar.hidden = false;
  } else {
    btns.append($('hdd'));
    dock.querySelector('.dock-title').after(brand, $('start'), $('reset'));
    document.querySelector('footer').before(dock);
    sidebar.hidden = true;
  }
}

const settingsHost = () => ({
  running: () => running,
  hwDirty: () => hwDirty && running,
  applyRestart: async () => {
    media.clearPending();
    hwDirty = false;
    closePanel();
    await start(true);
    notify(tr('設定を反映して再起動しました'));
  },
  cpu: () => hwCpu,
  setCpu: (v) => { hwCpu = v; setPref('cpu', v); if (running) hwDirty = true; },
  clock: () => hwClock,
  setClock: (v) => { hwClock = v; setPref('clock', v); if (running) hwDirty = true; },
  ram: () => hwRam,
  setRam: (v) => { hwRam = v; setPref('ram', v); if (running) hwDirty = true; },
  ipl: () => hwIpl,
  setIpl: (v) => { hwIpl = v; setPref('ipl', v); if (running) hwDirty = true; },
  hasIpl30: () => !!(listedIpl30 || cachedIpl30 || config.bundled || config.media),
  keyjoy: () => keyjoy,
  setKeyjoy: (on) => {
    keyjoy = on;
    localStorage.setItem('x68k-rs-keyjoy', on ? '1' : '0');
    input.hint();
  },
  mouse: () => input.mouse.mode,
  setMouse: (mode) => {
    input.setMouse(mode);
    saveMode(game, input.mouse.mode);
  },
  openKeys: () => openControls(input.hint),
  chassis: () => chassisEnabled,
  setChassis: (on) => {
    chassisEnabled = on;
    localStorage.setItem('x68k-rs-chassis', on ? '1' : '0');
    applyChassisMode(on);
  },
  aspect: () => aspect,
  setAspect: (mode) => { aspect = mode; setPref('aspect', mode); layout(); },
  lang: () => lang,
  setLang: (l) => {
    setLang(l);
    const url = new URL(location.href);
    if (url.searchParams.has('lang')) { url.searchParams.set('lang', lang); history.replaceState(null, '', url); }
    relabel();
  },
  hasFonts: () => roms.hasFonts(),
  fontLabel: () => roms.fontLabel(),
  openFonts: () => roms.openFontsPanel(),
  gameTitle: () => game?.title ?? null,
  clearGame: async () => {
    if (!game) return;
    clearing = true;
    await store.clearGame(game.id);
    // Reloading with the current ?run=<id> re-fetches and boots this software cleanly.
    location.reload();
  },
  aboutHost: () => ({
    roms: roms.aboutNames(),
    ownRoms: roms.ownRoms(),
    savedRoms: roms.savedRoms(),
    open: async (files) => {
      try {
        const list = await Promise.all(files.map(async (f) => ({ name: f.name, bytes: await read(f) })));
        const rest = await roms.take(list);
        openUnifiedSettings();
        if (rest.length === list.length) status(tr('ROM が見つかりませんでした'), true);
      } catch (err) { status(err.message, true); }
    },
    forget: async () => {
      await media.flushDisks();
      await roms.forgetSaved();
      location.reload();
    },
  }),
});

function openUnifiedSettings(initial = null, message = '') {
  openSettingsPanel(media.diskHost(), settingsHost(), { initial, message });
}

panel('open-settings', () => openUnifiedSettings('machine'));

const focusScreen = () => { if (running && !paused()) canvas.focus(); };
$('close-panel').onclick = closePanel;
$('panel').addEventListener('click', (e) => { if (e.target === $('panel')) closePanel(); });
$('panel').addEventListener('close', focusScreen);

input.setMouse(modeFor(null));
applyChassisMode(chassisEnabled);
$('hud-toggle').checked = hudEnabled;
hud.setEnabled(hudEnabled);
$('hud-toggle').onchange = () => {
  hudEnabled = $('hud-toggle').checked;
  localStorage.setItem('x68k-rs-hud', hudEnabled ? '1' : '0');
  hud.setEnabled(hudEnabled);
  if (running) canvas.focus();
};
layout();
$('fullscreen').hidden = !document.fullscreenEnabled;
$('fullscreen').onclick = () => {
  (document.fullscreenElement ? document.exitFullscreen() : document.documentElement.requestFullscreen()).catch(() => { });
  if (running) canvas.focus();
};
const showFullscreen = () => {
  const fs = !!document.fullscreenElement;
  $('fullscreen').textContent = fs ? tr('全画面を終了') : tr('全画面');
  if (!fs) document.documentElement.classList.remove('fs-dock');
};
document.addEventListener('fullscreenchange', showFullscreen);
let fsDockTimer = 0;
document.addEventListener('pointermove', (e) => {
  if (!document.fullscreenElement || document.pointerLockElement) return;
  const dock = $('dock');
  const nearBottom = e.clientY >= window.innerHeight - 28 || dock.matches(':hover');
  if (nearBottom) {
    clearTimeout(fsDockTimer);
    document.documentElement.classList.add('fs-dock');
  } else if (document.documentElement.classList.contains('fs-dock')) {
    clearTimeout(fsDockTimer);
    fsDockTimer = setTimeout(() => {
      if (!dock.matches(':hover')) document.documentElement.classList.remove('fs-dock');
    }, 900);
  }
});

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

for (const kind of Object.keys(roms.sizes)) {
  $(kind).onchange = async (e) => {
    const f = e.target.files[0];
    e.target.value = '';
    if (!f) return;
    const file = { name: f.name, bytes: await read(f) };
    if (isArchive(file.bytes) || (roms.romKind(file) && roms.romKind(file) !== kind)) { await openFiles(0, [f]); return; }
    if (roms.use(kind, file) && !$('library').hidden) openLibrary();
  };
}

function relabel() {
  if (!emu) status(tr('読み込み中…'));
  $('start').textContent = running ? tr('再起動') : tr('起動');
  const libTitle = config.bundled ? tr('ソフト一覧') : tr('ゲーム一覧');
  $('open-library').title = libTitle;
  $('open-library').setAttribute('aria-label', libTitle);
  if (config.source) {
    $('library-github').href = config.source;
    $('library-github').hidden = false;
  }
  if (config.bundled) {
    $('library').querySelector('h2').textContent = libTitle;
    $('library').setAttribute('aria-label', libTitle);
  }
  for (const d of [0, 1]) media.showDrive(d);
  media.showHdd();
  roms.showFont();
  showFullscreen();
  input.hint();
  if (emu) ready();
  if (running) holdUntil = 0;
  if (running) status('');
  if (!$('library').hidden) openLibrary();
}
relabel();

for (const d of [0, 1]) {
  $(`disk${d}`).onchange = (e) => {
    const chosen = [...e.target.files];
    e.target.value = '';
    openFiles(d, chosen);
  };
  $(`eject${d}`).onclick = () => { media.eject(d); if (running) canvas.focus(); };
}

const hasFiles = (e) => e.dataTransfer?.types.includes('Files');
addEventListener('dragover', (e) => { if (hasFiles(e)) { e.preventDefault(); document.body.classList.add('dragging'); } });
addEventListener('dragleave', (e) => { if (!e.relatedTarget) document.body.classList.remove('dragging'); });
addEventListener('drop', async (e) => {
  if (!hasFiles(e)) return;
  e.preventDefault();
  document.body.classList.remove('dragging');
  if (panelOpen()) return;
  const before = media.disks[0];
  const beforeHdd = [...media.mounted, ...media.mountedScsi].map((h) => h?.key ?? '').join();
  const could = roms.canStart();
  await openFiles(0, e.dataTransfer.files);
  if (!running && roms.canStart() && (media.disks[0] || media.hasHdd()) && (media.disks[0] !== before || [...media.mounted, ...media.mountedScsi].map((h) => h?.key ?? '').join() !== beforeHdd || !could)) start();
});

addEventListener('pagehide', () => { if (!clearing) media.flushDisks(); });
document.addEventListener('visibilitychange', () => { if (document.hidden && !clearing) media.flushDisks(); });

function safeUrl(raw) {
  if (!raw) return null;
  try {
    const u = new URL(raw, location.href);
    return (u.protocol === 'http:' || u.protocol === 'https:') ? u.href : null;
  } catch { return null; }
}

function applyUrlMachineParams(params) {
  const presetId = params.get('preset');
  if (presetId) {
    const p = PRESETS.find((x) => x.id === presetId.toLowerCase());
    if (p) { hwCpu = p.cpu; hwClock = p.clock; hwRam = p.ram; hwIpl = p.ipl; }
  }
  const cpu = Number(params.get('cpu'));
  if ([68000, 68030, 68040].includes(cpu)) hwCpu = cpu;
  const clock = Number(params.get('clock'));
  if ([10, 16, 25, 50].includes(clock)) hwClock = clock;
  const ram = Number(params.get('ram'));
  if ([2, 4, 6, 8, 12, 28, 44].includes(ram)) hwRam = ram;
  const ipl = params.get('ipl');
  if (ipl && ['auto', 'ipl10', 'ipl30'].includes(ipl.toLowerCase())) hwIpl = ipl.toLowerCase();
  const mouse = params.get('mouse');
  if (mouse && ['off', 'on', 'pad'].includes(mouse.toLowerCase())) input.setMouse(mouse.toLowerCase());
}

function hasUrlMediaParams(params) {
  if (params.has('exe') || params.has('fd0') || params.has('fd1')) return true;
  for (let i = 0; i < 8; i++) if (params.has(`hd${i}`)) return true;
  for (let i = 0; i < 7; i++) if (params.has(`sc${i}`)) return true;
  return false;
}

async function launchFromUrl(params) {
  applyUrlMachineParams(params);
  media.mounted.fill(null);
  media.mountedScsi.fill(null);
  media.set = [];
  for (const d of [0, 1]) { media.disks[d] = null; media.showDrive(d); }
  setGame(null);
  kernel = null;
  gameIpl = null;

  const exeUrl = safeUrl(params.get('exe'));
  if (exeUrl) {
    const humanGame = games.find((g) => g.id === 'human68k');
    const baseUrl = humanGame?.disks?.[0]?.url ?? (config.media ? new URL('sharp/HUMN302I.LZH', new URL(config.media, location.href)).href : null);
    if (!baseUrl) throw new Error('Human68k base disk not available');
    const [baseRaw, exeRaw] = await Promise.all([fetchBytes(baseUrl), fetchBytes(exeUrl)]);
    const [base] = await unpack(baseRaw, DISK_EXT);
    const rawName = decodeURIComponent(new URL(exeUrl).pathname.split('/').pop() || 'APP.X');
    const exeName = /\.x$/i.test(rawName) ? rawName.toUpperCase() : 'APP.X';
    const h = await registerBuiltHdd(media.hdds, {
      key: `hdd:url:${exeUrl}`,
      name: `${exeName.replace(/\.X$/i, '').toLowerCase()}.hdf`,
      bytes: buildExeHdd(base.bytes, exeName, exeRaw),
    });
    media.mounted[0] = h;
  }

  for (const d of [0, 1]) {
    const u = safeUrl(params.get(`fd${d}`));
    if (!u) continue;
    const name = decodeURIComponent(new URL(u).pathname.split('/').pop() || `fd${d}.xdf`);
    const expanded = await media.expand([{ name, bytes: await fetchBytes(u) }], DISK_EXT);
    const found = expanded.find((f) => f.bytes);
    if (found && await media.supported(found.bytes)) {
      const disk = await media.makeDisk(found, 'url');
      media.set.push(disk);
      media.disks[d] = disk;
      media.showDrive(d);
    }
  }

  for (let slot = 0; slot < 8; slot++) {
    const u = safeUrl(params.get(`hd${slot}`));
    if (!u) continue;
    const name = decodeURIComponent(new URL(u).pathname.split('/').pop() || `hd${slot}.hdf`);
    const expanded = await media.expand([{ name, bytes: await fetchBytes(u) }], HDD_EXT);
    const found = expanded.find(media.isHdd);
    if (found) media.mounted[slot] = await media.addHdd(found);
  }

  for (let id = 0; id < 7; id++) {
    const u = safeUrl(params.get(`sc${id}`));
    if (!u) continue;
    const name = decodeURIComponent(new URL(u).pathname.split('/').pop() || `sc${id}.hds`);
    const expanded = await media.expand([{ name, bytes: await fetchBytes(u) }], HDS_EXT);
    const found = expanded.find(media.isScsi);
    if (found) media.mountedScsi[id] = await media.addScsi(found);
  }

  media.showHdd();
  hideLibrary();
  await start(true);
}

// ---- Boot ----

try {
  emu = new EmuClient({
    onFrame: drawFrame,
    onStats: (stats) => hud.update(performance.now(), false, stats),
    onAudio: (samples) => { if (audioOn) audio?.push(samples); },
    onNetTx: (frame) => net.sendTx(frame),
  });
  await emu.init();
  audio = new AudioOut(emu.sampleRate);
  showSound();
  ready();
  await media.init();
  const listing = config.media ? loadGames() : null;
  if (config.bundled) await listing;
  await roms.loadInitial(config, listedIpl, listing);
  const cli = await fetch('cli.json').then((r) => r.ok ? r.json() : null).catch(() => null);
  const params = new URLSearchParams(location.search);
  if (cli?.files?.length) {
    const files = await Promise.all(cli.files.map(async (f) => new File([await fetchBytes(f.url)], f.name)));
    await openFiles(0, files);
    hideLibrary();
    if (roms.canStart() && (media.disks[0] || media.hasHdd())) start();
  } else if (hasUrlMediaParams(params) && roms.canStart()) {
    if (games.length) $('open-library').disabled = false;
    await launchFromUrl(params);
  } else if (games.length) {
    $('open-library').disabled = false;
    applyUrlMachineParams(params);
    const wanted = games.find((g) => g.id === params.get('run'));
    if (wanted && roms.canStart()) await launch(wanted);
    // With a home page, arriving without a game is for opening one's own disks.
    else if (!config.home || !roms.canStart()) await openLibrary();
  } else if (config.media && !config.bundled) {
    const b = await fetchBytes(`${config.media}disk.xdf`).catch(() => null);
    if (b && await media.supported(b)) await openFiles(0, [new File([b], 'disk.xdf')]);
  }
} catch (err) {
  status(tr('WebAssembly を読み込めませんでした: {0}', err.message), true);
}
