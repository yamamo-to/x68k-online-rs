// Unified Hyper-V-style 2-pane Settings panel (Machine, FDD, SASI HDD, SCSI, Input/Display, Data).

import { tr } from './i18n.js';
import { download } from './files.js';
import { loadHdd, imageOf, revertHdd, deleteHdd } from './hdd.js';
import { $, el, button, confirmButton, note, openPanel, when } from './ui.js';
import { machineSummary, renderMachineDetail, renderInputDisplayDetail, renderStorageDetail } from './settings-panel.js';
import { renderAboutDetail, renderLicenseDetail } from './setup.js';

const SASI_SLOTS = 8;
const SCSI_SLOTS = 7;

let selected = null;

function slotLabel(prefix, s) {
  return s === 0 && prefix === 'HD' ? tr('HD0（起動）') : `${prefix}${s}`;
}

function slotSelect(count, prefix, current, onchange, includeUnmounted = true) {
  const opts = [];
  if (includeUnmounted) opts.push(el('option', { value: '-1', selected: current < 0 }, tr('未接続')));
  for (let s = 0; s < count; s++) {
    opts.push(el('option', { value: String(s), selected: current === s }, slotLabel(prefix, s)));
  }
  const sel = el('select', { onchange: () => onchange(Number(sel.value)) }, ...opts);
  sel.value = String(current);
  return sel;
}

function firstFreeSlot(count, usedSet) {
  for (let s = 0; s < count; s++) if (!usedSet.has(s)) return s;
  return 0;
}

function renderFloppyDetail(host, drive, rerender) {
  const disks = host.disks();
  const cur = disks[drive];
  const set = host.set();
  const fileInput = el('input', {
    type: 'file',
    id: `fdd-file-${drive}`,
    accept: '.xdf,.XDF,.dim,.DIM,.d88,.D88,.zip,.ZIP,.lzh,.LZH,.lha,.LHA',
  });
  fileInput.onchange = () => {
    const f = fileInput.files[0];
    fileInput.value = '';
    if (f) host.pickDisk(f, drive);
  };

  const currentCard = cur
    ? el('div', { className: 'hv-card' },
      el('div', { className: 'hv-kv' },
        el('span', { className: 'hv-k' }, tr('挿入中')),
        el('strong', { className: 'hv-v' }, cur.from?.label ? `${cur.from.label} (${cur.name})` : cur.name)),
      el('div', { className: 'hv-kv' },
        el('span', { className: 'hv-k' }, tr('保存状態')),
        el('span', { className: 'hv-v' }, cur.savedAt ? tr('{0} に保存', when(cur.savedAt)) : tr('書き込みなし'))),
      el('div', { className: 'row' },
        button(tr('取り出す'), async () => { await host.eject(drive); rerender(); }),
        button(tr('書き出す'), () => download(cur.bytes, cur.name), { title: tr('ディスクイメージをファイルに保存') }),
        cur.blank ? confirmButton(tr('削除'), tr('本当に削除する'), () => host.deleteBlank(cur)) : null))
    : el('div', { className: 'hv-card hv-empty' }, tr('ディスクは挿入されていません'));

  const listRows = set.map((disk, i) => {
    const at = disks.indexOf(disk);
    const label = disk.from?.label ? `${disk.from.label} (${disk.name})` : disk.name;
    return el('div', { className: 'hv-list-row', 'data-disk': i },
      el('div', { className: 'hv-list-info' },
        el('strong', {}, label),
        el('small', {}, [
          at >= 0 ? tr('FD{0} に挿入中', at) : tr('未挿入'),
          disk.savedAt ? tr('{0} に保存', when(disk.savedAt)) : tr('書き込みなし'),
        ].join(tr('　／　')))),
      el('div', { className: 'hv-list-act' },
        button(at === drive ? tr('挿入中') : tr('FD{0} へ', drive), async () => {
          await host.insert(drive, disk);
          rerender();
        }, { disabled: at === drive }),
        disk.blank ? confirmButton(tr('削除'), tr('本当に削除する'), () => host.deleteBlank(disk)) : null));
  });

  return [
    el('h3', { className: 'hv-title' }, tr('フロッピー ドライブ {0} (FD{0})', drive)),
    currentCard,
    el('div', { className: 'hv-section' },
      el('h4', {}, tr('ディスクを入れる / 作成')),
      el('div', { className: 'row' },
        el('label', { className: 'file' }, tr('イメージを開く'), fileInput),
        button(tr('空のディスクを作る'), (e) => { e.currentTarget.disabled = true; host.createBlank(); }, { id: 'new-disk' })),
      listRows.length ? el('div', { className: 'hv-list' }, ...listRows) : null),
  ];
}

function renderDriveDetail(host, kind, slot, h, reopen) {
  const isSasi = kind === 'sasi';
  const count = isSasi ? SASI_SLOTS : SCSI_SLOTS;
  const prefix = isSasi ? 'HD' : 'SC';
  const setSlot = isSasi ? host.setHddSlot : host.setScsiSlot;
  const change = isSasi ? host.changeHdd : host.changeScsi;

  const sel = slotSelect(count, prefix, slot, async (next) => {
    selected = next >= 0 ? { type: kind, slot: next } : { type: `${kind}-add` };
    await setSlot(h, next);
  });

  return [
    el('h3', { className: 'hv-title' }, `${slotLabel(prefix, slot)} — ${isSasi ? tr('SASI ハードディスク') : tr('SCSI ディスク')}`),
    el('div', { className: 'hv-card' },
      el('div', { className: 'hv-kv' },
        el('span', { className: 'hv-k' }, tr('ファイル')),
        el('strong', { className: 'hv-v' }, h.name)),
      el('div', { className: 'hv-kv' },
        el('span', { className: 'hv-k' }, tr('容量')),
        el('span', { className: 'hv-v' }, `${Math.round(h.size / (1 << 20))} MB`)),
      el('div', { className: 'hv-kv' },
        el('span', { className: 'hv-k' }, tr('保存状態')),
        el('span', { className: 'hv-v' }, h.savedAt ? tr('{0} に保存', when(h.savedAt)) : tr('書き込みなし'))),
      el('div', { className: 'hv-kv' },
        el('span', { className: 'hv-k' }, isSasi ? tr('接続先スロット') : 'SCSI ID'),
        el('div', { className: 'hv-v' }, sel)),
      el('div', { className: 'row' },
        button(tr('書き出す'), async () => {
          try { download(imageOf(await loadHdd(h)), h.name); } catch { reopen(tr('{0} を読み込めませんでした', h.name)); }
        }, { title: tr('ディスクイメージをファイルに保存') }),
        button(tr('取り外す'), async () => {
          selected = { type: `${kind}-add` };
          await setSlot(h, -1);
        }),
        !h.blank && h.savedAt ? confirmButton(tr('元に戻す'), tr('書き込みを消す'), () => change(h, revertHdd)) : null,
        !h.built ? confirmButton(tr('削除'), tr('本当に削除する'), () => {
          selected = { type: `${kind}-add` };
          return change(h, deleteHdd);
        }) : null)),
    note(isSasi
      ? tr('接続台数は自動で SRAM に反映されるため、再起動すると Human68k / SX-Window が自動的に認識します。')
      : tr('変更後は上部の「変更を反映して再起動」を押してください。')),
  ];
}

function renderAddDriveDetail(host, kind) {
  const isSasi = kind === 'sasi';
  const count = isSasi ? SASI_SLOTS : SCSI_SLOTS;
  const prefix = isSasi ? 'HD' : 'SC';
  const list = isSasi ? host.hdds() : host.scsis();
  const slotOf = isSasi ? host.hddSlot : host.scsiSlot;
  const setSlot = isSasi ? host.setHddSlot : host.setScsiSlot;
  const change = isSasi ? host.changeHdd : host.changeScsi;

  const used = new Set(list.map(slotOf).filter((s) => s >= 0));
  let targetSlot = firstFreeSlot(count, used);
  const targetSel = slotSelect(count, prefix, targetSlot, (s) => { targetSlot = s; }, false);

  const fileInput = el('input', {
    type: 'file',
    id: isSasi ? 'hdd-file' : 'scsi-file',
    accept: isSasi ? '.hdf,.HDF,.zip,.ZIP,.lzh,.LZH,.lha,.LHA' : '.hds,.HDS,.zip,.ZIP,.lzh,.LZH,.lha,.LHA',
  });
  fileInput.onchange = async () => {
    const f = fileInput.files[0];
    fileInput.value = '';
    if (!f) return;
    const s = isSasi ? await host.pickHdd(f, targetSlot) : await host.pickScsi(f, targetSlot);
    if (s >= 0) selected = { type: kind, slot: s };
  };

  const sizeSel = isSasi
    ? el('select', { id: 'new-hdd-size', 'aria-label': tr('ハードディスク容量') },
      el('option', { value: '10' }, '10 MB'),
      el('option', { value: '20' }, '20 MB'),
      el('option', { value: '40', selected: true }, '40 MB'))
    : null;
  if (sizeSel) sizeSel.value = '40';

  const unmounted = list.filter((h) => slotOf(h) < 0);
  const unmountedRows = unmounted.map((h) => el('div', { className: 'hv-list-row' },
    el('div', { className: 'hv-list-info' },
      el('strong', {}, h.name),
      el('small', {}, `${Math.round(h.size / (1 << 20))} MB`)),
    el('div', { className: 'hv-list-act' },
      button(tr('接続'), async () => {
        selected = { type: kind, slot: targetSlot };
        await setSlot(h, targetSlot);
      }),
      !h.built ? confirmButton(tr('削除'), tr('本当に削除する'), () => change(h, deleteHdd)) : null)));

  return [
    el('h3', { className: 'hv-title' }, isSasi ? tr('SASI ハードディスクを追加') : tr('SCSI ディスクを追加')),
    el('div', { className: 'hv-card' },
      el('div', { className: 'hv-kv' },
        el('span', { className: 'hv-k' }, isSasi ? tr('接続先スロット') : 'SCSI ID'),
        el('div', { className: 'hv-v' }, targetSel))),
    el('div', { className: 'hv-section' },
      el('h4', {}, tr('新しい空のディスクを作成')),
      el('div', { className: 'row' },
        sizeSel,
        button(isSasi ? tr('作成して接続') : tr('空の SCSI ディスクを作成して接続'), async (e) => {
          e.currentTarget.disabled = true;
          const s = isSasi ? await host.newHdd(Number(sizeSel.value), targetSlot) : await host.newScsi(targetSlot);
          if (s >= 0) selected = { type: kind, slot: s };
        }, { id: isSasi ? 'new-hdd' : 'new-scsi' })),
      note(isSasi
        ? tr('Human68k（FAT16）フォーマット済みで作成され、再起動後に自動認識されます。')
        : tr('40 MB の空ディスクを作成します。Human68k で FORMAT.X を実行して初期化してください。'))),
    el('div', { className: 'hv-section' },
      el('h4', {}, tr('ファイルから追加')),
      el('div', { className: 'row' },
        el('label', { className: 'file' }, isSasi ? tr('HDF ファイルを開く') : tr('HDS ファイルを開く'), fileInput)),
      unmountedRows.length ? el('div', { className: 'hv-sub' }, tr('未接続の保存済みイメージ')) : null,
      unmountedRows.length ? el('div', { className: 'hv-list' }, ...unmountedRows) : null),
  ];
}

export function openSettingsPanel(diskHost, settingsHost, { initial = null, message = '' } = {}) {
  const reopen = (msg = '') => openSettingsPanel(diskHost, settingsHost, { message: msg });
  diskHost?.flushDisks();

  const hasDisks = !!diskHost?.ready();
  const disks = hasDisks ? diskHost.disks() : [null, null];
  const mountedSasi = [];
  if (hasDisks) {
    for (let s = 0; s < SASI_SLOTS; s++) {
      const h = diskHost.hdds().find((e) => diskHost.hddSlot(e) === s);
      if (h) mountedSasi.push({ slot: s, h });
    }
  }
  const mountedScsi = [];
  if (hasDisks) {
    for (let s = 0; s < SCSI_SLOTS; s++) {
      const h = diskHost.scsis().find((e) => diskHost.scsiSlot(e) === s);
      if (h) mountedScsi.push({ slot: s, h });
    }
  }

  if (initial === 'machine') {
    selected = { type: 'machine' };
  } else if (initial === 'hdd') {
    if (mountedSasi.length) selected = { type: 'sasi', slot: mountedSasi[0].slot };
    else if (mountedScsi.length) selected = { type: 'scsi', slot: mountedScsi[0].slot };
    else selected = { type: 'sasi-add' };
  }

  const isValid = (sel) => {
    if (!sel) return false;
    if (sel.type === 'machine' || sel.type === 'ui' || sel.type === 'storage' || sel.type === 'about' || sel.type === 'license') return true;
    if (!hasDisks) return false;
    if (sel.type === 'fd') return sel.slot === 0 || sel.slot === 1;
    if (sel.type === 'sasi') return mountedSasi.some((x) => x.slot === sel.slot);
    if (sel.type === 'scsi') return mountedScsi.some((x) => x.slot === sel.slot);
    return sel.type === 'sasi-add' || sel.type === 'scsi-add';
  };
  if (!isValid(selected)) selected = { type: 'machine' };

  const isSel = (type, slot) => selected.type === type && (slot === undefined || selected.slot === slot);
  const treeBtn = (badge, label, active, onclick, extraClass = '') => el('button', {
    type: 'button',
    className: `hv-node${active ? ' active' : ''}${extraClass ? ` ${extraClass}` : ''}`,
    'aria-current': active ? 'true' : 'false',
    onclick,
  }, badge ? el('span', { className: 'hv-badge' }, badge) : null, el('span', { className: 'hv-label' }, label));

  const tree = el('nav', { className: 'hv-tree', 'aria-label': tr('設定一覧') },
    el('div', { className: 'hv-group' }, tr('ハードウェア')),
    treeBtn('CPU', `${tr('マシン')} (${machineSummary(settingsHost)})`, isSel('machine'), () => { selected = { type: 'machine' }; reopen(); }),
    ...(hasDisks ? [
      el('div', { className: 'hv-group' }, tr('フロッピー ドライブ')),
      ...[0, 1].map((d) => treeBtn(
        `FD${d}`,
        disks[d] ? disks[d].name : tr('空'),
        isSel('fd', d),
        () => { selected = { type: 'fd', slot: d }; reopen(); },
        disks[d] ? '' : 'empty',
      )),
      el('div', { className: 'hv-group' }, tr('SASI コントローラー')),
      ...mountedSasi.map(({ slot, h }) => treeBtn(
        `HD${slot}`,
        `${h.name} (${Math.round(h.size / (1 << 20))}MB)`,
        isSel('sasi', slot),
        () => { selected = { type: 'sasi', slot }; reopen(); },
      )),
      treeBtn('+', tr('ハードディスクを追加'), isSel('sasi-add'), () => { selected = { type: 'sasi-add' }; reopen(); }, 'add'),
      el('div', { className: 'hv-group' }, tr('SCSI コントローラー')),
      ...mountedScsi.map(({ slot, h }) => treeBtn(
        `SC${slot}`,
        `${h.name} (${Math.round(h.size / (1 << 20))}MB)`,
        isSel('scsi', slot),
        () => { selected = { type: 'scsi', slot }; reopen(); },
      )),
      treeBtn('+', tr('SCSI ディスクを追加'), isSel('scsi-add'), () => { selected = { type: 'scsi-add' }; reopen(); }, 'add'),
    ] : []),
    el('div', { className: 'hv-group' }, tr('管理')),
    treeBtn('', tr('入力・表示'), isSel('ui'), () => { selected = { type: 'ui' }; reopen(); }),
    treeBtn('', tr('読み込み・データ'), isSel('storage'), () => { selected = { type: 'storage' }; reopen(); }),
    treeBtn('', tr('このアプリについて'), isSel('about'), () => { selected = { type: 'about' }; reopen(); }),
    treeBtn('', tr('ライセンス'), isSel('license'), () => { selected = { type: 'license' }; reopen(); }),
  );

  let detailNodes = [];
  if (selected.type === 'machine') {
    detailNodes = renderMachineDetail(settingsHost, () => reopen());
  } else if (selected.type === 'ui') {
    detailNodes = renderInputDisplayDetail(settingsHost, () => reopen());
  } else if (selected.type === 'storage') {
    detailNodes = renderStorageDetail(settingsHost, hasDisks ? diskHost : null);
  } else if (selected.type === 'about') {
    detailNodes = renderAboutDetail(settingsHost.aboutHost());
  } else if (selected.type === 'license') {
    detailNodes = renderLicenseDetail();
  } else if (selected.type === 'fd') {
    detailNodes = renderFloppyDetail(diskHost, selected.slot, () => reopen());
  } else if (selected.type === 'sasi') {
    const item = mountedSasi.find((x) => x.slot === selected.slot);
    detailNodes = item ? renderDriveDetail(diskHost, 'sasi', item.slot, item.h, reopen) : renderAddDriveDetail(diskHost, 'sasi');
  } else if (selected.type === 'sasi-add') {
    detailNodes = renderAddDriveDetail(diskHost, 'sasi');
  } else if (selected.type === 'scsi') {
    const item = mountedScsi.find((x) => x.slot === selected.slot);
    detailNodes = item ? renderDriveDetail(diskHost, 'scsi', item.slot, item.h, reopen) : renderAddDriveDetail(diskHost, 'scsi');
  } else {
    detailNodes = renderAddDriveDetail(diskHost, 'scsi');
  }

  const dirty = (hasDisks && diskHost.hddDirty()) || settingsHost.hwDirty();
  const restartBanner = dirty ? el('div', { className: 'hv-banner' },
    el('span', { className: 'grow' }, tr('ハードウェア構成が変更されています。')),
    button(tr('変更を反映して再起動'), () => settingsHost.applyRestart(), { className: 'primary', id: 'apply-hdd-restart' })) : null;

  openPanel(tr('設定'),
    restartBanner,
    message && el('p', { className: 'note done', role: 'status' }, message),
    el('div', { className: 'hv-layout' },
      tree,
      el('div', { className: 'hv-detail' }, ...detailNodes)));
  $('panel').classList.add('wide');
}
