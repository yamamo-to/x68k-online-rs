// First-run guide and the about panel.

import { config } from './config.js';
import { tr, pick } from './i18n.js';
import { $, el, button, confirmButton, note, openPanel } from './ui.js';

const SHARP = 'http://retropc.net/x68000/software/sharp/';
const link = (href, text) => el('a', { href, target: '_blank', rel: 'noopener' }, text);
const code = (t) => el('code', {}, t);

const SOURCES = {
  ipl: () => pick(
    [link(`${SHARP}x68bios/`, 'X68000 LIBRARY'), ' で無償公開されている ', code('X68BIOSE.LZH'), ' をそのまま使えます。'],
    ['Use ', code('X68BIOSE.LZH'), ', released for free at ', link(`${SHARP}x68bios/`, 'X68000 LIBRARY'), ' (Japanese). No need to unpack it.']),
  cgrom: () => pick(
    ['実機から吸い出した ', code('CGROM.DAT'), ' を使います。お持ちでない場合は、', link('https://stdkmd.net/xeij/', 'XEiJ'),
      ' の ZIP をそのまま選ぶと、中の代替フォント ', code('CGROM_XEiJ.DAT'), ' を読み込みます。'],
    ['Use ', code('CGROM.DAT'), ' dumped from a real machine. Otherwise, choose the ', link('https://stdkmd.net/xeij/', 'XEiJ'),
      ' ZIP as downloaded to load its replacement font ', code('CGROM_XEiJ.DAT'), '.']),
  disk: () => pick(
    [link(`${SHARP}human302/`, 'Human68k 3.02'), ' のディスクイメージ版 ', code('HUMN302I.LZH'), ' や、お手持ちのゲームのディスクを選べます。'],
    ['Try ', code('HUMN302I.LZH'), ', the disk image of ', link(`${SHARP}human302/`, 'Human68k 3.02'), ', or a game disk you own.']),
};

function chooser(text, accept, onFiles, props = {}) {
  const input = el('input', { type: 'file', multiple: true, accept, ...props });
  input.onchange = () => {
    const files = [...input.files];
    input.value = '';
    if (files.length) onFiles(files);
  };
  return el('label', { className: 'file' }, text, input);
}

/**
 * host: { roms: { ipl, cgrom }, disk, canStart, accept, open(files), start() }
 * `roms` and `disk` hold the names of what is loaded.
 */
export function showSetup(host) {
  const step = (id, title, loaded, accept) => el('li', { className: loaded ? 'step done' : 'step', 'data-step': id },
    el('div', { className: 'grow' }, el('strong', {}, title),
      loaded ? el('small', { className: 'loaded' }, loaded) : el('p', {}, ...SOURCES[id]())),
    chooser(loaded ? tr('変更') : tr('選ぶ'), accept, host.open, { 'aria-label': title }));
  $('setup-body').replaceChildren(
    el('h2', {}, tr('x68k-online-rs へようこそ')),
    note(tr('Rust と WebAssembly で作った、ブラウザで動く X68000 エミュレータです。ROM とディスクは同梱していないので、お手元のファイルを選んでください。')),
    el('ol', { className: 'steps' },
      step('ipl', tr('IPL ROM（128KB）'), host.roms.ipl, ''),
      step('cgrom', tr('CGROM（フォント、768KB）'), host.roms.cgrom, ''),
      step('disk', tr('ディスク（任意）'), host.disk, host.accept)),
    el('div', { className: 'drop' },
      el('span', {}, tr('ファイルはここへまとめてドロップできます。ZIP と LZH もそのまま開けます。')),
      chooser(tr('まとめて選ぶ'), '', host.open, { id: 'setup-files' })),
    el('div', { className: 'actions' },
      button(tr('起動'), host.start, { id: 'setup-start', className: 'primary', disabled: !host.canStart })),
    note(tr('選んだファイルはこのブラウザの中だけで使われ、どこにも送信されません。ROM は次回のためにブラウザに保存されます。')));
}

/** host: { roms, ownRoms, open(files), forget() } */
export function openAbout(host) {
  const doc = (path, text, charset = 'utf-8') => {
    const pre = el('pre', { className: 'doc' });
    const box = el('details', {}, el('summary', {}, text), pre);
    box.ontoggle = async () => {
      if (!box.open || pre.textContent) return;
      try {
        const r = await fetch(new URL(path, new URL(config.docs, location.href)));
        if (!r.ok) throw new Error(r.status);
        pre.textContent = new TextDecoder(charset).decode(await r.arrayBuffer());
      } catch {
        pre.textContent = tr('{0} を読み込めませんでした', path);
      }
    };
    return box;
  };
  const romRow = (name, loaded) => el('div', { className: 'row' }, el('strong', {}, name), el('span', { className: 'grow' }, loaded ?? tr('未設定')));
  openPanel(tr('このアプリについて'),
    note(tr('x68k-online-rs は、px68k をもとに Rust で書き直し、WebAssembly で動く X68000 エミュレータです。')),
    el('h3', {}, 'ROM'),
    romRow('IPL ROM', host.roms.ipl),
    romRow('CGROM', host.roms.cgrom),
    host.ownRoms ? el('div', { className: 'row' },
      chooser(tr('ROM を入れ替える'), '', (f) => host.open(f), { id: 'about-roms' }),
      host.roms.ipl || host.roms.cgrom ? confirmButton(tr('保存した ROM を消す'), tr('消して再読み込みする'), host.forget, { id: 'forget-roms' }) : null) : null,
    el('h3', {}, tr('ファイルの入手先')),
    el('ul', { className: 'plain' },
      el('li', {}, el('strong', {}, 'IPL ROM: '), ...SOURCES.ipl()),
      el('li', {}, el('strong', {}, 'CGROM: '), ...SOURCES.cgrom()),
      el('li', {}, el('strong', {}, `${tr('ディスク')}: `), ...SOURCES.disk())),
    el('h3', {}, tr('操作')),
    el('ul', { className: 'plain' },
      el('li', {}, tr('Alt キーは OPT.1 と OPT.2、End は UNDO、F11 は BREAK、F12 は COPY になります。')),
      el('li', {}, tr('ゲームをキーボードで遊ぶときは「キーをジョイスティックに」を有効にします。')),
      el('li', {}, tr('キー入力が効かないときは、画面をクリックしてください。'))),
    el('h3', {}, tr('ライセンス')),
    note(tr('非商用に限り、無償で利用・改変・再配布できます。無保証です。')),
    note(pick(
      'けんじょ氏の WinX68k（けろぴー）、NONAKA Kimihiro 氏の xkeropi、hissorii 氏の PX68K、libretro/px68k-libretro、cisc 氏の fmgen（Copyright (C) by cisc 1998, 2003）をもとにしています。CPU には Ben Letchford 氏の m68k を使っています。',
      'Based on WinX68k (Keropi) by Kenjo, xkeropi by NONAKA Kimihiro, PX68K by hissorii, libretro/px68k-libretro and fmgen by cisc (Copyright (C) by cisc 1998, 2003). The CPU is emulated by m68k by Ben Letchford.')),
    config.source ? el('p', {}, link(config.source, tr('ソースコード'))) : null,
    doc('LICENSE.txt', tr('利用条件')),
    doc('NOTICE.txt', tr('出典と改変内容')),
    doc('licenses/kero_src.txt', 'WinX68k (c) 2000,01 Kenjo', 'shift_jis'),
    doc('licenses/xkeropi-bsd.txt', 'xkeropi Copyright (c) 2003,2008 NONAKA Kimihiro'),
    doc('licenses/fmgen-readme.txt', 'fmgen Copyright (C) by cisc 1998, 2003', 'euc-jp'),
    doc('licenses/rust-crates.txt', tr('Rust ライブラリのライセンス')),
    note(tr('X68000 はシャープ株式会社の商標または製品名です。このアプリはシャープ株式会社とは関係ありません。')));
}
