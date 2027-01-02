// The software catalog described by media/catalog.json (or legacy media/games.json).

import { tr, pick } from './i18n.js';
import { config } from './config.js';
import { $, el } from './ui.js';

export let games = [];
// IPL ROM named by catalog.json, if any.
export let ipl = null;
// Optional X68030 IPL ROM URL discovered from catalog.json.
export let ipl30 = null;

/** Adds getters that return the English text under `en` when there is one. */
export function localized(o, ...keys) {
  for (const k of keys) {
    const ja = o[k] ? String(o[k]) : '', en = o.en?.[k] ? String(o.en[k]) : ja;
    Object.defineProperty(o, k, { get: () => pick(ja, en), enumerable: true });
  }
  return o;
}

// Accepts both relative paths and absolute paths that contain "/disks/".
function resolve(path, base) {
  if (!path) return null;
  const i = path.startsWith('/') ? path.indexOf('/disks/') : -1;
  return new URL(i >= 0 ? path.slice(i + 1) : path, base).href;
}

export async function loadGames() {
  for (const name of ['catalog.json', 'games.json']) {
    const url = new URL(`${config.media}${name}`, location.href);
    try {
      const r = await fetch(url, { cache: 'no-cache' });
      if (!r.ok) continue;
      const data = await r.json();
      ipl = resolve(data.ipl, url);
      ipl30 = resolve(data.ipl30, url);
      const list = data.items ?? data.games ?? [];
      // `disk` is one path, or a list of paths or { file, label }; `kernel` is an ELF kernel path.
      games = list.filter((g) => g.id && (g.disk || g.kernel || g.hdd?.fromZip || g.hdd?.fromExe || g.scsi?.builder)).map((g) => localized({
        ...g, id: String(g.id), title: String(g.title || g.id), cover: resolve(g.cover, url),
        ipl: resolve(g.ipl, url),
        kernel: resolve(g.kernel, url),
        scsi: typeof g.scsi === 'string'
          ? resolve(g.scsi, url)
          : g.scsi
            ? { ...g.scsi, driver: resolve(g.scsi.driver, url), exe: resolve(g.scsi.exe, url), wad: resolve(g.scsi.wad, url) }
            : null,
        hdd: g.hdd ? { ...g.hdd, fromZip: resolve(g.hdd.fromZip, url), fromExe: resolve(g.hdd.fromExe, url), baseDisk: resolve(g.hdd.baseDisk, url) } : null,
        disks: g.disk ? [g.disk].flat().map((d) => localized({ en: d.en, label: d.label, url: resolve(d.file ?? d, url) }, 'label')) : [],
      }, 'title', 'genre', 'note'));
      if (!ipl30) ipl30 = games.find((g) => g.ipl && g.ipl !== ipl)?.ipl ?? null;
      return games;
    } catch {}
  }
  return games;
}

export function showLibrary(savedKeys, launch) {
  const hasSave = (id) => savedKeys.some((k) => k.startsWith(`game:${id}/`) || k === `hdd:game:${id}` || k === `scsi:game:${id}`);
  $('games').classList.toggle('few', games.length <= 2);
  $('games').replaceChildren(...games.map((g) => {
    const cover = el('div', { className: 'cover' }, g.title);
    if (g.cover) {
      const img = el('img', { src: g.cover, alt: '', loading: 'lazy' });
      img.onerror = () => img.remove();
      cover.append(img);
    }
    const launchBtn = el('button', { type: 'button', className: 'game-btn', onclick: () => launch(g) },
      cover,
      el('div', { className: 'info' },
        el('strong', {}, g.title),
        el('span', { className: 'tags' },
          g.genre && el('span', { className: 'tag' }, g.genre),
          hasSave(g.id) && el('span', { className: 'tag saved' }, tr('セーブあり'))),
        g.note && el('span', { className: 'note' }, g.note)));
    const srcLink = g.source ? el('a', {
      className: 'game-src',
      href: g.source,
      target: '_blank',
      rel: 'noopener noreferrer',
    }, `${g.author ? `${g.author} ` : ''}↗`) : null;
    return el('div', { className: 'game', 'data-game': g.id }, launchBtn, srcLink);
  }));
  $('library').hidden = false;
}
