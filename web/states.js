// Save state slots and state files.

import { tr } from './i18n.js';
import { store } from './store.js';
import { gzip, gunzip, download } from './files.js';
import { el, button, confirmButton, note, openPanel, closePanel, when } from './ui.js';

const SLOTS = 5;
const MAGIC = 'X68KST1\n';
const LIMIT = 128 << 20;

// File layout: magic, JSON length, JSON metadata, core state; all gzipped.
async function pack(meta, core) {
  const json = new TextEncoder().encode(JSON.stringify(meta));
  const out = new Uint8Array(12 + json.length + core.length);
  out.set(new TextEncoder().encode(MAGIC));
  new DataView(out.buffer).setUint32(8, json.length, true);
  out.set(json, 12);
  out.set(core, 12 + json.length);
  return gzip(out);
}

async function unpack(file) {
  try {
    const b = await gunzip(file, LIMIT);
    if (new TextDecoder().decode(b.subarray(0, 8)) !== MAGIC) throw 0;
    const end = 12 + new DataView(b.buffer).getUint32(8, true);
    const meta = JSON.parse(new TextDecoder().decode(b.subarray(12, end)));
    return { meta, core: b.subarray(end) };
  } catch {
    throw new Error(tr('x68k-online-rs のステートファイルではありません'));
  }
}

/**
 * host: { group, title, capture() -> { meta, core, thumb }, restore(meta, core), done(message) }
 */
export async function openStates(host) {
  const msg = note(tr('今の状態をまるごと保存します。読み込むと、ディスクの内容も保存した時点に戻ります。'));
  const list = el('div', { className: 'slots' });
  let busy = false;
  const guard = (f) => async (...args) => {
    if (busy) return;
    busy = true;
    try { await f(...args); } catch (err) { msg.textContent = err.message || String(err); msg.classList.add('error'); }
    busy = false;
  };
  const key = (i) => `${host.group}#${i}`;
  const fileName = (t) => `${host.title.replace(/[\\/:*?"<>|]/g, '_')}-${new Date(t - new Date().getTimezoneOffset() * 60000).toISOString().slice(0, 16).replace(/[-:]/g, '').replace('T', '-')}.x68state`;

  const capture = async () => {
    const { meta, core, thumb } = await host.capture();
    const at = Date.now();
    return { at, thumb, data: await pack({ ...meta, at }, core) };
  };
  const restore = async (data) => {
    const { meta, core } = await unpack(data);
    await host.restore(meta, core);
    closePanel();
    host.done(tr('ステートを読み込みました'));
  };

  async function render() {
    const saved = await Promise.all(Array.from({ length: SLOTS }, (_, i) => store.get('states', key(i)).catch(() => null)));
    list.replaceChildren(...saved.map((s, i) => {
      const save = guard(async () => {
        await store.put('states', key(i), await capture());
        msg.classList.remove('error');
        msg.textContent = tr('スロット {0} に保存しました。', i + 1);
        await render();
      });
      return el('div', { className: 'slot', 'data-slot': i + 1 },
        s ? el('img', { src: s.thumb, alt: '' }) : el('div', { className: 'thumb' }),
        el('div', { className: 'grow' }, el('strong', {}, tr('スロット {0}', i + 1)), el('small', {}, s ? when(s.at) : tr('空き'))),
        s ? button(tr('読込'), guard(() => restore(s.data)), { className: 'load' }) : null,
        s ? confirmButton(tr('上書き'), tr('上書きする'), save, { className: 'save' }) : button(tr('保存'), save, { className: 'save' }),
        s ? button(tr('書出'), () => download(s.data, fileName(s.at)), { className: 'export', title: tr('ファイルに書き出す') }) : null,
        s ? confirmButton(tr('削除'), tr('削除する'), guard(async () => { await store.del('states', key(i)); await render(); }), { className: 'delete' }) : null,
      );
    }));
  }

  const input = el('input', { type: 'file', id: 'state-file', accept: '.x68state' });
  input.onchange = guard(async () => {
    const f = input.files[0];
    input.value = '';
    if (f) await restore(new Uint8Array(await f.arrayBuffer()));
  });
  openPanel(tr('ステート'), msg, list, el('div', { className: 'actions' },
    button(tr('今の状態をファイルに書き出す'), guard(async () => { const s = await capture(); download(s.data, fileName(s.at)); }), { id: 'state-export' }),
    el('label', { className: 'file' }, tr('ファイルから読み込む'), input)));
  await render();
}
