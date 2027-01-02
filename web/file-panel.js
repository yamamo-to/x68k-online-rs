// Browser <-> X68000 file exchange panel (FAT12 / FAT16 browser + Drive 1 transfer floppy).

import { tr } from './i18n.js';
import { download } from './files.js';
import { parseFatImage, buildTransferFloppy, writeFilesToFat16Image } from './fat.js';
import { el, button, note, openPanel } from './ui.js';

function formatBytes(n) {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  return `${(n / (1024 * 1024)).toFixed(2)} MB`;
}

/**
 * host: {
 *   flushDisks(): Promise<void>,
 *   sources(): Array<{ id: string, label: string, bytes(): Uint8Array | null }>,
 *   hasTransfer(): boolean,
 *   transferBytes(): Uint8Array | null,
 *   mountTransfer(floppy: Uint8Array): void,
 *   clearTransfer(): void,
 *   writeHdd(id: string, nextBytes: Uint8Array): Promise<void>,
 *   hddDirty(): boolean,
 *   applyRestart(): Promise<void>,
 * }
 */
export async function openFileExchange(host, selectedId = null, pathParts = [], message = null, isErr = false, destId = null) {
  await host.flushDisks();

  const sources = host.sources();
  const active = sources.find((s) => s.id === selectedId) ?? sources[0] ?? null;

  // Build list of writable destinations: Drive 1 transfer floppy + any mounted FAT16 HDD/SCSI.
  const hddTargets = sources.filter((s) => (s.id.startsWith('sasi:') || s.id.startsWith('scsi:')) && parseFatImage(s.bytes())?.kind === 'fat16');
  const targets = [
    { id: 'fdd:1', label: tr('ドライブ 1（交換用フロッピー・再起動不要）') },
    ...hddTargets.map((s) => ({ id: s.id, label: tr('{0}（再起動で反映）', s.label) })),
  ];
  const currentDest = targets.find((t) => t.id === destId)?.id
    ?? (hddTargets.length ? hddTargets[hddTargets.length - 1].id : 'fdd:1');

  const destSel = el('select', { id: 'file-dest', 'aria-label': tr('送信先') },
    ...targets.map((t) => el('option', { value: t.id, selected: t.id === currentDest }, t.label)));
  destSel.value = currentDest;

  const sendFiles = async (fileList) => {
    const incoming = await Promise.all([...fileList].map(async (f) => ({
      name: f.name,
      bytes: new Uint8Array(await f.arrayBuffer()),
    })));
    if (!incoming.length) return;
    const target = destSel.value;

    if (target === 'fdd:1') {
      // Preserve existing files if drive 1 already holds a transfer floppy.
      const merged = [];
      if (host.hasTransfer()) {
        const existing = parseFatImage(host.transferBytes());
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
        openFileExchange(host, active?.id ?? null, pathParts, msg, true, target);
        return;
      }
      await host.mountTransfer(floppy);
      openFileExchange(host, 'fdd:1', [], tr('ドライブ 1 に {0} 件のファイルを入れました（再起動不要）', incoming.length), false, target);
      return;
    }

    const src = sources.find((s) => s.id === target);
    if (!src) return;
    let updated;
    try {
      updated = writeFilesToFat16Image(src.bytes(), incoming);
    } catch (err) {
      const msg = err.message === 'too many files'
        ? tr('ファイルが多すぎます')
        : err.message === 'disk full'
          ? tr('ハードディスクの空き容量が足りません')
          : tr('このディスクには直接書き込めません');
      openFileExchange(host, active?.id ?? null, pathParts, msg, true, target);
      return;
    }
    await host.writeHdd(target, updated);
    openFileExchange(host, target, [], tr('{0} に {1} 件のファイルを書き込みました。「変更を反映して再起動」で X68000 に反映されます。', src.label, incoming.length), false, target);
  };

  const picker = el('input', { type: 'file', multiple: true });
  picker.onchange = () => { if (picker.files?.length) sendFiles(picker.files); };
  const dropZone = el('div', { className: 'file-drop' },
    el('span', {}, tr('ここにファイルをドロップするか、選んで送信先へコピーします。')),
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
    sel.onchange = () => openFileExchange(host, sel.value, [], null, false, destSel.value);
    const controls = [
      sel,
      button(tr('更新'), () => openFileExchange(host, active.id, pathParts, null, false, destSel.value)),
    ];
    if (host.hasTransfer()) {
      controls.push(button(tr('ドライブ 1 を空にする'), async () => {
        await host.clearTransfer();
        openFileExchange(host, null, [], null, false, destSel.value);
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
        validPath.length > 0 && button(tr('上へ'), () => openFileExchange(host, active.id, validPath.slice(0, -1), null, false, destSel.value)));
      browseNodes.push(pathBar);

      if (!cur.length) {
        browseNodes.push(note(tr('空のフォルダです。')));
      } else {
        const rows = cur.map((e) => el('div', { className: 'file-row' },
          el('span', { className: 'fname', title: e.name }, e.dir ? `[${e.name}]` : e.name),
          el('span', { className: 'fsize' }, e.dir ? 'DIR' : formatBytes(e.size)),
          e.dir
            ? button(tr('開く'), () => openFileExchange(host, active.id, [...validPath, e.name], null, false, destSel.value))
            : button(tr('ダウンロード'), () => download(e.read(), e.name))));
        browseNodes.push(el('div', { className: 'file-list' }, ...rows));
      }
    }
  }

  const restartBanner = host.hddDirty() ? el('div', { className: 'row' },
    el('span', { className: 'note done grow' }, tr('ハードディスクへの書き込みを反映するには再起動が必要です。')),
    button(tr('変更を反映して再起動'), () => host.applyRestart(), { className: 'primary' })) : null;

  openPanel(tr('ファイル'),
    restartBanner,
    message && note(message, isErr ? 'error' : 'done'),
    el('h3', {}, tr('PC → X68k（ファイルを送る）')),
    el('label', { className: 'row setting-row' }, el('span', {}, tr('送信先')), destSel),
    dropZone,
    el('h3', {}, tr('X68k → PC（ファイルを取得）')),
    ...browseNodes);
}
