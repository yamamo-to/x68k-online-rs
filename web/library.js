// The game list described by media/games.json.

import { tr } from './i18n.js';
import { $, el } from './ui.js';

export let games = [];

// Accepts both relative paths and absolute paths that contain "/disks/".
function resolve(path, base) {
  if (!path) return null;
  const i = path.startsWith('/') ? path.indexOf('/disks/') : -1;
  return new URL(i >= 0 ? path.slice(i + 1) : path, base).href;
}

export async function loadGames() {
  const url = new URL('media/games.json', location.href);
  try {
    const r = await fetch(url);
    if (!r.ok) return games;
    games = ((await r.json()).games ?? []).filter((g) => g.id && g.disk).map((g) => ({
      ...g, id: String(g.id), title: String(g.title || g.id), disk: resolve(g.disk, url), cover: resolve(g.cover, url),
    }));
  } catch {}
  return games;
}

export function showLibrary(savedKeys, launch) {
  const hasSave = (id) => savedKeys.some((k) => k.startsWith(`game:${id}/`));
  $('games').replaceChildren(...games.map((g) => {
    const cover = el('div', { className: 'cover' }, g.title);
    if (g.cover) {
      const img = el('img', { src: g.cover, alt: '', loading: 'lazy' });
      img.onerror = () => img.remove();
      cover.append(img);
    }
    return el('button', { type: 'button', className: 'game', 'data-game': g.id, onclick: () => launch(g) },
      cover,
      el('div', { className: 'info' },
        el('strong', {}, g.title),
        el('span', { className: 'tags' },
          g.genre && el('span', { className: 'tag' }, g.genre),
          hasSave(g.id) && el('span', { className: 'tag saved' }, tr('セーブあり'))),
        g.note && el('span', { className: 'note' }, g.note)));
  }));
  $('library').hidden = false;
}
