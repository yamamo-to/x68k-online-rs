// IPL ROM, CGROM, and replacement font management.

import { tr } from './i18n.js';
import { store } from './store.js';
import { DISK_EXT, ANY_DISK_EXT, ROM_EXT, isArchive, unpack, byName } from './files.js';
import { CGROM_SIZE, initFonts, openFonts, currentFont, hasFonts, forgetFont } from './fonts.js';
import { $ } from './ui.js';

export const ROM_SIZES = { ipl: 0x20000, cgrom: CGROM_SIZE };
const ROM_NAMES = { ipl: 'IPL ROM', cgrom: 'CGROM' };

// With several IPL ROMs in one archive, prefer the standard one.
const romRank = (f) => (/^(iplrom|cgrom)\.(dat|rom|bin)$/i.test(f.name) ? 0 : /30/.test(f.name) ? 2 : 1);

/**
 * host: { label, status, notify, ready, refreshSetup, openLibrary, running, stage, core, fetchBytes }
 */
export function createRoms(host) {
  const roms = {};
  const romNames = {};
  let ownRoms = false;
  let savedRoms = false;
  let font = null;

  const canStart = () => !!(roms.ipl && (font || roms.cgrom));
  const romKind = (f) => (f.bytes && Object.keys(ROM_SIZES).find((k) => f.bytes.length === ROM_SIZES[k] && !ANY_DISK_EXT.test(f.name))) || null;

  function showFont() {
    const el = $('open-fonts');
    if (!el) return;
    el.hidden = !hasFonts(!!roms.cgrom);
    el.textContent = tr('フォント: {0}', currentFont().label);
  }

  function accept(kind, bytes, name) {
    if (bytes.length !== ROM_SIZES[kind]) {
      host.status(tr('{0} のサイズが違います（{1} バイト）', ROM_NAMES[kind], bytes.length), true);
      return false;
    }
    roms[kind] = bytes;
    romNames[kind] = name;
    host.label(kind, `${ROM_NAMES[kind]}: ${name}`, true);
    host.ready();
    return true;
  }

  function use(kind, { bytes, name }) {
    if (!accept(kind, bytes, name)) return false;
    store.put('roms', kind, { name, bytes }).catch(() => { });
    savedRoms = true;
    if (kind === 'cgrom') { font = null; forgetFont(); showFont(); host.refreshSetup(); }
    return true;
  }

  /** Takes the ROMs out of a list of files and returns what is left. */
  async function take(files) {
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
    const taken = Object.keys(ROM_SIZES).filter((k) => {
      const f = found.find((r) => romKind(r) === k);
      return f && use(k, f);
    });
    if (taken.length) {
      if (!$('library').hidden) host.openLibrary();
      if (host.running()) host.notify(tr('ROM を入れ替えました。「再起動」で反映されます'));
    }
    return rest;
  }

  async function loadInitial(config, listedIpl, listing) {
    const served = await Promise.all([['ipl', 'iplrom.dat'], ['cgrom', 'cgrom.dat']].map(async ([kind, name]) => {
      const b = config.media && !config.bundled ? await host.fetchBytes(`${config.media}${name}`).catch(() => null) : null;
      if (b?.length === ROM_SIZES[kind]) return accept(kind, b, name);
      const saved = await store.get('roms', kind).catch(() => null);
      if (saved?.bytes?.length === ROM_SIZES[kind]) savedRoms = accept(kind, saved.bytes, saved.name);
      else if (kind === 'ipl' && listedIpl) {
        // A ROM chosen by the user wins over the bundled one.
        const [f] = await host.fetchBytes(listedIpl).then((a) => unpack(a, ROM_EXT)).catch(() => []);
        if (f?.bytes) accept(kind, f.bytes, f.name);
      }
      return false;
    }));
    ownRoms = !served.every(Boolean);
    if (config.media) [font] = await Promise.all([initFonts(!!roms.cgrom), listing]);
    showFont();
    host.ready();
  }

  function openFontsPanel() {
    openFonts(() => roms.cgrom, (b) => {
      font = currentFont().id === 'machine' ? null : b;
      showFont();
      host.ready();
      if (host.running()) {
        host.core().setFont(b);
        host.notify(tr('これから描かれる文字に反映されます'));
      }
    }, host.running());
  }

  async function forgetSaved() {
    await Promise.all(Object.keys(ROM_SIZES).map((k) => store.del('roms', k).catch(() => { })));
  }

  return {
    sizes: ROM_SIZES,
    canStart,
    romKind,
    accept,
    use,
    take,
    loadInitial,
    showFont,
    openFontsPanel,
    hasFonts: () => hasFonts(!!roms.cgrom),
    fontLabel: () => currentFont().label,
    forgetSaved,
    ipl: () => roms.ipl,
    cgrom: () => font ?? roms.cgrom,
    ownRoms: () => ownRoms,
    savedRoms: () => savedRoms,
    setupNames: () => ({ ipl: romNames.ipl, cgrom: font ? currentFont().label : romNames.cgrom }),
    aboutNames: () => ({ ipl: romNames.ipl, cgrom: romNames.cgrom ?? (font ? currentFont().label : null) }),
  };
}
