// Disks, SASI hard disks, and SCSI disks management panel.

import { tr } from './i18n.js';
import { download } from './files.js';
import { loadHdd, imageOf, revertHdd, deleteHdd } from './hdd.js';
import { el, button, confirmButton, note, openPanel, closePanel, when } from './ui.js';

function slotSelect(count, prefix, current, onchange) {
  const opts = [
    el('option', { value: '-1', selected: current < 0 }, tr('未接続')),
    ...Array.from({ length: count }, (_, s) => el('option', { value: String(s), selected: current === s },
      s === 0 && prefix === 'HD' ? tr('HD0（起動）') : `${prefix}${s}`)),
  ];
  const sel = el('select', { onchange: () => onchange(Number(sel.value)) }, ...opts);
  sel.value = String(current);
  return sel;
}

function hddSection(host, reopen) {
  const input = el('input', { type: 'file', id: 'hdd-file', accept: '.hdf,.HDF,.zip,.ZIP,.lzh,.LZH,.lha,.LHA' });
  input.onchange = () => {
    const f = input.files[0];
    input.value = '';
    if (f) host.pickHdd(f);
  };
  const rows = host.hdds().map((h, i) => {
    const slot = host.hddSlot(h);
    return el('div', { className: 'disk', 'data-hdd': i },
      el('strong', {}, h.name),
      el('small', {}, [`${Math.round(h.size / (1 << 20))}MB`, slot >= 0 ? tr('HD{0} に接続中', slot) : tr('未接続'),
        h.savedAt ? tr('{0} に保存', when(h.savedAt)) : tr('書き込みなし')].join(tr('　／　'))),
      el('div', { className: 'row' },
        slotSelect(8, 'HD', slot, (s) => host.setHddSlot(h, s)),
        button(tr('書き出す'), async () => {
          try { download(imageOf(await loadHdd(h)), h.name); } catch { reopen(tr('{0} を読み込めませんでした', h.name)); }
        }, { title: tr('ディスクイメージをファイルに保存') }),
        !h.blank && h.savedAt ? confirmButton(tr('元に戻す'), tr('書き込みを消す'), () => host.changeHdd(h, revertHdd)) : null,
        !h.built ? confirmButton(tr('削除'), tr('本当に削除する'), () => host.changeHdd(h, deleteHdd)) : null));
  });
  return [
    el('h3', {}, tr('ハードディスク')),
    ...rows,
    el('div', { className: 'actions' },
      el('label', { className: 'file' }, tr('HDF を開く'), input),
      button(tr('空のハードディスクを作る'), (e) => { e.currentTarget.disabled = true; host.newHdd(); }, { id: 'new-hdd' })),
    note(tr('SASI のハードディスク（.hdf）を HD0 から順に接続できます。接続台数は自動で SRAM に反映されるため、再起動すると Human68k / SX-Window が自動的に認識します。')),
    note(tr('「空のハードディスクを作る」は Human68k（FAT16）でフォーマット済みの 20MB イメージを作成します。空きスロット（HD1 など）に入れて再起動するとすぐ使えます。')),
  ];
}

function scsiSection(host, reopen) {
  const input = el('input', { type: 'file', id: 'scsi-file', accept: '.hds,.HDS,.zip,.ZIP,.lzh,.LZH,.lha,.LHA' });
  input.onchange = () => {
    const f = input.files[0];
    input.value = '';
    if (f) host.pickScsi(f);
  };
  const rows = host.scsis().map((h, i) => {
    const slot = host.scsiSlot(h);
    return el('div', { className: 'disk', 'data-scsi': i },
      el('strong', {}, h.name),
      el('small', {}, [`${Math.round(h.size / (1 << 20))}MB`, slot >= 0 ? tr('SC{0} に接続中', slot) : tr('未接続'),
        h.savedAt ? tr('{0} に保存', when(h.savedAt)) : tr('書き込みなし')].join(tr('　／　'))),
      el('div', { className: 'row' },
        slotSelect(7, 'SC', slot, (s) => host.setScsiSlot(h, s)),
        button(tr('書き出す'), async () => {
          try { download(imageOf(await loadHdd(h)), h.name); } catch { reopen(tr('{0} を読み込めませんでした', h.name)); }
        }, { title: tr('ディスクイメージをファイルに保存') }),
        !h.blank && h.savedAt ? confirmButton(tr('元に戻す'), tr('書き込みを消す'), () => host.changeScsi(h, revertHdd)) : null,
        !h.built ? confirmButton(tr('削除'), tr('本当に削除する'), () => host.changeScsi(h, deleteHdd)) : null));
  });
  return [
    el('h3', {}, tr('SCSI ディスク')),
    ...rows,
    el('div', { className: 'actions' },
      el('label', { className: 'file' }, tr('HDS を開く'), input),
      button(tr('空の SCSI ディスクを作る'), (e) => { e.currentTarget.disabled = true; host.newScsi(); }, { id: 'new-scsi' })),
    note(tr('SCSI ディスク（.hds）を SC0〜SC6 に接続できます。変更後は「変更を反映して再起動」を押してください。')),
    note(tr('空の SCSI ディスクは 40MB です。Human68k で FORMAT.X を実行し、「ＳＣＳＩ装置」の「装置初期化」をしてから「領域確保」をしてください。')),
  ];
}

export function openDisksPanel(host, message) {
  const reopen = (msg) => openDisksPanel(host, msg);
  host.flushDisks();
  const set = host.set();
  const disks = host.disks();
  const rows = set.map((disk, i) => {
    const at = disks.indexOf(disk);
    return el('div', { className: 'disk', 'data-disk': i },
      el('strong', {}, disk.from?.label ? `${disk.from.label} (${disk.name})` : disk.name),
      el('small', {}, [at >= 0 ? tr('ドライブ {0} に挿入中', at) : tr('未挿入'), disk.savedAt ? tr('{0} に保存', when(disk.savedAt)) : tr('書き込みなし')].join(tr('　／　'))),
      el('div', { className: 'row' },
        ...[0, 1].map((d) => button(tr('ドライブ {0} へ', d), async () => { await host.insert(d, disk); closePanel(); }, { disabled: at === d })),
        at >= 0 ? button(tr('取り出す'), async () => { await host.eject(at); reopen(); }) : null,
        button(tr('書き出す'), () => download(disk.bytes, disk.name), { title: tr('ディスクイメージをファイルに保存') }),
        disk.blank ? confirmButton(tr('削除'), tr('本当に削除する'), () => host.deleteBlank(disk)) : null));
  });
  const wipe = confirmButton(tr('最初からやり直す'), tr('セーブを消して起動し直す'), () => host.wipe(), {
    id: 'wipe',
    disabled: !set.some((d) => d.savedAt && d.original),
  });
  const restartBanner = host.hddDirty() ? el('div', { className: 'row' },
    el('span', { className: 'note done grow' }, tr('ハードディスクの構成が変更されています。')),
    button(tr('変更を反映して再起動'), () => host.applyRestart(), { className: 'primary', id: 'apply-hdd-restart' })) : null;
  openPanel(tr('ディスク'),
    restartBanner,
    message && el('p', { className: 'note done', role: 'status' }, message),
    note(tr('ゲームがディスクに書き込んだ内容は、このブラウザに自動で保存されます。元のファイルは変わりません。')),
    ...rows,
    el('label', { className: 'toggle option' },
      el('input', { type: 'checkbox', id: 'fast-load', checked: host.fastLoad(), onchange: (e) => host.setFastLoad(e.target.checked) }),
      tr('読み込みを自動で速くする')),
    note(tr('ディスクの転送を速め、音が鳴っていない読み込み中は早送りします。うまく動かないソフトではオフにしてください。')),
    el('div', { className: 'actions' },
      button(tr('空のディスクを作る'), (e) => { e.currentTarget.disabled = true; host.createBlank(); }, { id: 'new-disk' }),
      wipe),
    note(tr('空のディスクはフォーマット済みで、セーブ用のユーザーディスクに使えます。作ったディスクは「最初からやり直す」でも残ります。')),
    ...hddSection(host, reopen),
    ...scsiSection(host, reopen));
}
