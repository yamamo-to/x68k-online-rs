import { tr, lang, setLang } from './i18n.js';
import { config } from './config.js';
import { showSetup, openAbout, libraryFooter } from './setup.js';
import { AudioOut } from './audio.js';
import { openControls } from './controls.js';
import { modeFor, saveMode } from './mouse.js';
import { store, pref, setPref } from './store.js';
import { DISK_EXT, HDD_EXT, HDS_EXT, ROM_EXT, isArchive, unpack, gunzip, byName } from './files.js';
import { games, ipl as listedIpl, loadGames, showLibrary } from './library.js';
import { openStates } from './states.js';
import { registerBuiltHdd } from './hdd.js';
import { buildSxWindowHdd, buildLinuxHdd, buildXcHdd } from './sasi-build.js';
import { buildDoomScsi, patchFloppyAutoexec } from './scsi-build.js';
import { openFileExchange } from './file-panel.js';
import { createHud } from './hud.js';
import { createInput } from './input.js';
import { createRoms } from './rom.js';
import { createMedia } from './media.js';
import { createStateHost } from './state-host.js';
import { NetBridge, localMac } from './net.js';
import { $, closePanel, panelOpen } from './ui.js';

const canvas = $('screen');
const ctx = canvas.getContext('2d', { alpha: false });
const read = async (f) => new Uint8Array(await f.arrayBuffer());

let game = null; // Library entry being played.
let gameIpl = null; // Per-game IPL ROM override (e.g. X68030 IPLROM30.DAT).
let kernel = null; // Direct-boot ELF kernel bytes, if any.
let kernelBootdev = 0;

// Milliseconds per display frame spent running ahead while loading.
const HURRY_MS = 10;
let hurrying = false;
let x, running = false, fast = false, last = 0, acc = 0, frames = 0, fpsAt = 0, holdUntil = 0, loading = false, frameMs = 0;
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
  stage,
  core: () => x,
  fetchBytes,
});

const media = createMedia({
  core: () => x,
  stage,
  output,
  running: () => running,
  game: () => game,
  label,
  status,
  notify,
  refreshSetup,
  start,
  read,
});

const hud = createHud($('hud'), {
  core: () => x,
  canvas,
  net,
  running: () => running,
  paused,
  fast: () => fast,
  hurrying: () => hurrying,
  frameMs: () => frameMs,
});

const input = createInput(canvas, {
  core: () => x,
  running: () => running,
  paused,
  game: () => game,
});

function ready() {
  $('start').disabled = !roms.canStart();
  if (!running) status(roms.canStart() ? tr('起動できます') : tr('IPL ROM と CGROM を選んでください'));
  refreshSetup();
}

function refreshSetup() {
  const show = !!x && roms.ownRoms() && !running && $('library').hidden && !(config.bundled && roms.canStart());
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

function setGame(g) {
  game = g;
  document.title = g ? `${g.title} - x68k-online-rs` : 'x68k-online-rs';
  const url = new URL(location.href);
  url.searchParams.delete('game');
  if (g) url.searchParams.set('run', g.id);
  else url.searchParams.delete('run');
  history.replaceState(null, '', url);
  input.mouse.release();
  input.setMouse(modeFor(g));
}

/** Puts local files into drive `d` onward. */
async function openFiles(d, list) {
  if (!x || !list.length) return;
  try {
    const files = (await Promise.all([...list].map(async (f) => ({ name: f.name, bytes: await read(f) })))).sort(byName);
    const rest = await roms.take(files);
    if (!rest.length) return;
    const all = await media.expand(rest);
    const good = all.filter((f) => !HDD_EXT.test(f.name) && !HDS_EXT.test(f.name) && media.supported(f.bytes));
    const hard = all.filter(media.isHdd);
    const scsi = all.filter(media.isScsi);
    const bad = all.filter((f) => !good.includes(f) && !media.isHdd(f) && !media.isScsi(f));
    if (good.length || hard.length || scsi.length) {
      media.flushDisks();
      const fresh = !running || d === 0;
      const added = [];
      for (const f of hard.slice(0, media.mounted.length)) added.push(await media.addHdd(f));
      const addedScsi = [];
      for (const f of scsi.slice(0, media.mountedScsi.length)) addedScsi.push(await media.addScsi(f));
      if (fresh && (game || !running)) {
        for (const i of [0, 1]) media.eject(i);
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
      made.slice(0, 2 - d).forEach((disk, i) => media.insert(d + i, disk));
      if (fresh) await media.loadBlanks();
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
    const bad = files.find((f) => !media.supported(f.bytes));
    if (bad) throw new Error(tr('{0} は対応していない形式です', bad.name));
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
    media.mounted[0] = attached;
    media.mountedScsi.fill(null);
    attachedScsi.forEach((h, i) => { if (h && i < media.mountedScsi.length) media.mountedScsi[i] = h; });
    media.showHdd();
    const bootHdd = !!((g.hdd?.fromDisks || g.hdd?.fromZip) && attached);
    for (const d of [0, 1]) { media.disks[d] = bootHdd ? null : (media.set[d] ?? null); media.showDrive(d); }
    await media.loadBlanks();
    hideLibrary();
    start(true);
    if (media.set.some((m) => m.savedAt) || attached?.savedAt || attachedScsi.some((h) => h?.savedAt)) {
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
  if (!discard) media.flushDisks();
  stage(gameIpl ?? roms.ipl()); x.x68k_load_rom(0);
  stage(roms.cgrom()); x.x68k_load_rom(1);
  const now = new Date();
  if (x.x68k_create(Math.floor(now.getTime() / 1000) - now.getTimezoneOffset() * 60) !== 0) {
    status(tr('ROM を読み込めませんでした'), true);
    return;
  }
  if (game?.cpu === 68030) x.x68k_set_cpu_68030(1);
  if (game?.ram) x.x68k_set_ram_mb(game.ram);
  if (game?.clock) x.x68k_set_clock_mhz(game.clock);
  x.x68k_set_fast_load(media.fastLoad() ? 1 : 0);
  media.disks.forEach((disk, d) => { media.swapWait[d] = 0; if (disk) media.mount(d); });
  media.mountHdd();
  media.mountScsi();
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
  media.tickSwap();
  x.x68k_set_render(render ? 1 : 0);
  x.x68k_run_frame();
  input.mouse.frame();
  frames++;
  hud.onFrame();
}

// Held input keeps the normal pace, so that key repeat is not sped up.
const hurry = () => !!x.x68k_hurrying() && !input.isBusy();

function tick(t) {
  requestAnimationFrame(tick);
  syncAudio();
  if (paused()) { last = fpsAt = t; frames = 0; acc = 0; hud.hide(t); return; }
  const dt = Math.min(Math.max((t - last) / 1000, 0), 0.1);
  acc = Math.min(acc + dt, 0.1);
  last = t;
  input.poll(dt);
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
      media.tickSwap();
      x.x68k_skip_frame();
      input.mouse.frame();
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
  if (ran) { input.resetTapped(); pumpAudio(); net.pump(x, stage, output); draw(); }
  hud.update(t);
  const now = !fast && hurry();
  if (now !== hurrying) {
    hurrying = now;
    frames = 0;
    fpsAt = t;
    hud.update(t, true);
  }
  if (t - fpsAt >= 1000) {
    if (t >= holdUntil) status('');
    frames = 0;
    fpsAt = t;
    media.flushDisks();
  }
}

// ---- Wiring ----

async function openLibrary() {
  input.releaseAll();
  input.mouse.release();
  await media.flushDisks();
  if (config.home && roms.canStart()) { location.href = config.home; return; }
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
  if (running) canvas.focus();
}

canvas.addEventListener('keydown', input.press);
canvas.addEventListener('keyup', input.release);
canvas.addEventListener('blur', input.releaseAll);
$('start').onclick = () => start();
$('reset').onclick = () => { if (kernel) { start(); return; } input.clear(); x.x68k_reset(); x.x68k_audio_clear(); audio.flush(); canvas.focus(); };
$('fast').onclick = () => { setFast(!fast); syncAudio(); canvas.focus(); };
$('open-library').onclick = () => ($('library').hidden ? openLibrary() : hideLibrary());
$('close-library').onclick = hideLibrary;
$('library').addEventListener('keydown', (e) => { if (e.code === 'Escape' && running) hideLibrary(); });

const panel = (id, open) => { $(id).onclick = () => { input.releaseAll(); open(); }; };
panel('open-states', () => openStates(createStateHost({
  core: () => x,
  stage,
  output,
  canvas,
  game: () => game,
  media,
  input,
  audio: () => audio,
  draw,
  notify,
})));
panel('open-disks', () => media.openDisks());
panel('open-files', () => openFileExchange(media.fileHost()));
panel('hdd', () => media.openDisks());
panel('open-keys', () => openControls(input.hint));

const about = () => openAbout({
  roms: roms.aboutNames(),
  ownRoms: roms.ownRoms(),
  savedRoms: roms.savedRoms(),
  open: async (files) => {
    try {
      const list = await Promise.all(files.map(async (f) => ({ name: f.name, bytes: await read(f) })));
      const rest = await roms.take(list);
      about();
      if (rest.length === list.length) status(tr('ROM が見つかりませんでした'), true);
    } catch (err) { status(err.message, true); }
  },
  forget: async () => {
    await media.flushDisks();
    await roms.forgetSaved();
    location.reload();
  },
});
panel('open-about', about);
panel('open-fonts', () => roms.openFontsPanel());

const focusScreen = () => { if (running && !paused()) canvas.focus(); };
$('close-panel').onclick = closePanel;
$('panel').addEventListener('click', (e) => { if (e.target === $('panel')) closePanel(); });
$('panel').addEventListener('close', focusScreen);

$('mouse').onchange = () => {
  input.setMouse($('mouse').value);
  saveMode(game, input.mouse.mode);
  if (running) canvas.focus();
};
input.setMouse(modeFor(null));

$('keyjoy').checked = localStorage.getItem('x68k-rs-keyjoy') === '1';
$('keyjoy').onchange = () => {
  localStorage.setItem('x68k-rs-keyjoy', $('keyjoy').checked ? '1' : '0');
  input.hint();
  if (running) canvas.focus();
};

const hudSaved = localStorage.getItem('x68k-rs-hud') === '1';
$('hud-toggle').checked = hudSaved;
hud.setEnabled(hudSaved);
$('hud-toggle').onchange = () => {
  const on = $('hud-toggle').checked;
  localStorage.setItem('x68k-rs-hud', on ? '1' : '0');
  hud.setEnabled(on);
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
  if (!x) status(tr('読み込み中…'));
  $('lang').textContent = lang === 'ja' ? 'English' : '日本語';
  $('lang').lang = lang === 'ja' ? 'en' : 'ja';
  $('start').textContent = running ? tr('再起動') : tr('起動');
  if (config.bundled) {
    for (const e of [$('open-library'), $('library').querySelector('h2')]) e.textContent = tr('ソフト一覧');
    $('library').setAttribute('aria-label', tr('ソフト一覧'));
  }
  for (const d of [0, 1]) media.showDrive(d);
  media.showHdd();
  roms.showFont();
  showFullscreen();
  input.hint();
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

addEventListener('pagehide', () => media.flushDisks());
document.addEventListener('visibilitychange', () => { if (document.hidden) media.flushDisks(); });

// ---- Boot ----

try {
  ({ instance: { exports: x } } = await WebAssembly.instantiate(await fetchBytes(new URL('./x68k.wasm', import.meta.url).href), {}));
  audio = new AudioOut(x.x68k_sample_rate());
  showSound();
  ready();
  await media.init();
  const listing = config.media ? loadGames() : null;
  if (config.bundled) await listing;
  await roms.loadInitial(config, listedIpl, listing);
  const cli = await fetch('cli.json').then((r) => r.ok ? r.json() : null).catch(() => null);
  if (cli?.files?.length) {
    const files = await Promise.all(cli.files.map(async (f) => new File([await fetchBytes(f.url)], f.name)));
    await openFiles(0, files);
    hideLibrary();
    if (roms.canStart() && (media.disks[0] || media.hasHdd())) start();
  } else if (games.length) {
    $('open-library').hidden = false;
    const params = new URLSearchParams(location.search);
    const wanted = games.find((g) => g.id === (params.get('run') ?? params.get('game')));
    if (wanted && roms.canStart()) await launch(wanted);
    // With a home page, arriving without a game is for opening one's own disks.
    else if (!config.home || !roms.canStart()) await openLibrary();
  } else if (config.media && !config.bundled) {
    const b = await fetchBytes(`${config.media}disk.xdf`).catch(() => null);
    if (b && media.supported(b)) await openFiles(0, [new File([b], 'disk.xdf')]);
  }
} catch (err) {
  status(tr('WebAssembly を読み込めませんでした: {0}', err.message), true);
}
