// Settings modal: machine presets & hardware (CPU/clock/RAM/IPL), input, display, and storage reset.

import { tr } from './i18n.js';
import { el, button, note, openPanel, closePanel } from './ui.js';

const PRESETS = [
  { id: 'auto', label: () => tr('自動（ソフト既定）'), cpu: 0, clock: 0, ram: 0, ipl: 'auto' },
  { id: 'x68000', label: () => 'X68000 (10 MHz / 4 MB)', cpu: 68000, clock: 10, ram: 4, ipl: 'ipl10' },
  { id: 'x68000-xvi', label: () => 'X68000 XVI (16 MHz / 12 MB)', cpu: 68000, clock: 16, ram: 12, ipl: 'ipl10' },
  { id: 'x68000-fast', label: () => tr('X68000 高速 (68000 / 50 MHz / 12 MB)'), cpu: 68000, clock: 50, ram: 12, ipl: 'ipl10' },
  { id: 'x68030', label: () => 'X68030 (25 MHz / 12 MB)', cpu: 68030, clock: 25, ram: 12, ipl: 'ipl30' },
  { id: 'x68030-fast', label: () => tr('X68030 高速 (50 MHz / 12 MB)'), cpu: 68030, clock: 50, ram: 12, ipl: 'ipl30' },
  { id: 'x68040', label: () => '68040 (50 MHz / 28 MB)', cpu: 68040, clock: 50, ram: 28, ipl: 'ipl30' },
];

function matchPreset(cpu, clock, ram, ipl) {
  const found = PRESETS.find((p) => p.cpu === cpu && p.clock === clock && p.ram === ram && p.ipl === ipl);
  return found ? found.id : 'custom';
}

function selectRow(id, label, options, value, onchange) {
  const sel = el('select', { id, 'aria-label': label, onchange: () => onchange(sel.value) },
    ...options.map(([v, text]) => el('option', { value: String(v), selected: String(v) === String(value) }, text)));
  sel.value = String(value);
  return { row: el('label', { className: 'row setting-row' }, el('span', { className: 'grow' }, label), sel), sel };
}

function checkRow(id, label, checked, onchange) {
  const box = el('input', { type: 'checkbox', id, checked, onchange: () => onchange(box.checked) });
  return el('label', { className: 'row setting-row toggle' }, box, el('span', { className: 'grow' }, label));
}

/**
 * host: {
 *   running, restart,
 *   cpu, setCpu, clock, setClock, ram, setRam, ipl, setIpl, hasIpl30,
 *   keyjoy, setKeyjoy,
 *   mouse, setMouse,
 *   openKeys,
 *   aspect, setAspect,
 *   hud, setHud,
 *   hasFonts, fontLabel, openFonts,
 *   clearStorage,
 * }
 */
export function openSettings(host) {
  const auto = tr('自動（ソフト既定）');
  const cpuOpts = [[0, auto], [68000, '68000'], [68030, '68030'], [68040, '68040']];
  const clockOpts = [[0, auto], [10, '10 MHz'], [16, '16 MHz'], [25, '25 MHz'], [50, '50 MHz']];
  const ramOpts = [[0, auto], [2, '2 MB'], [4, '4 MB'], [6, '6 MB'], [8, '8 MB'], [12, '12 MB'], [28, '28 MB (68040)'], [44, '44 MB (68040)']];
  const iplOpts = [
    ['auto', auto],
    ['ipl10', 'X68000 (IPL 1.0)'],
    ...(host.hasIpl30() ? [['ipl30', 'X68030 (IPL 1.6)']] : []),
  ];
  const presetOpts = [
    ...PRESETS.filter((p) => p.ipl !== 'ipl30' || host.hasIpl30()).map((p) => [p.id, p.label()]),
    ['custom', tr('カスタム')],
  ];
  const mouseOpts = [
    ['off', tr('オフ')],
    ['on', tr('オン')],
    ['pad', tr('キー・パッドで操作')],
  ];
  const aspectOpts = [
    ['4:3', '4:3'],
    ['native', tr('元の比率')],
    ['stretch', tr('画面に合わせる')],
  ];

  const syncPreset = () => {
    preset.sel.value = matchPreset(host.cpu(), host.clock(), host.ram(), host.ipl());
  };

  const preset = selectRow('set-preset', tr('プリセット'), presetOpts,
    matchPreset(host.cpu(), host.clock(), host.ram(), host.ipl()), (id) => {
      const p = PRESETS.find((x) => x.id === id);
      if (!p) return;
      host.setCpu(p.cpu);
      host.setClock(p.clock);
      host.setRam(p.ram);
      host.setIpl(p.ipl);
      cpuRow.sel.value = String(p.cpu);
      clockRow.sel.value = String(p.clock);
      ramRow.sel.value = String(p.ram);
      iplRow.sel.value = p.ipl;
    });

  const cpuRow = selectRow('set-cpu', 'CPU', cpuOpts, host.cpu(), (v) => { host.setCpu(Number(v)); syncPreset(); });
  const clockRow = selectRow('set-clock', tr('クロック'), clockOpts, host.clock(), (v) => { host.setClock(Number(v)); syncPreset(); });
  const ramRow = selectRow('set-ram', tr('メモリ'), ramOpts, host.ram(), (v) => { host.setRam(Number(v)); syncPreset(); });
  const iplRow = selectRow('set-ipl', 'IPL ROM', iplOpts, host.ipl(), (v) => { host.setIpl(v); syncPreset(); });

  const gameTitle = host.gameTitle();
  const clearGameBtn = gameTitle ? button(tr('保存データを初期化'), async () => {
    const msg = tr('「{0}」の保存データ（セーブステート、ディスク／HDD への書き込み内容）を削除し、初回起動時の状態に戻します。他のソフトや全体設定は残ります。この操作は元に戻せません。実行しますか？', gameTitle);
    if (!window.confirm(msg)) return;
    clearGameBtn.disabled = true;
    closePanel();
    await host.clearGame();
  }, { id: 'clear-game-storage', className: 'danger' }) : null;

  const clearAllBtn = button(tr('すべて初期化'), async () => {
    const msg = tr('ブラウザに保存されているすべてのデータ（全ソフトのセーブステート、ディスク／HDD への書き込み内容、読み込んだ ROM、各種設定）を削除し、初回アクセス時の状態に戻します。この操作は元に戻せません。実行しますか？');
    if (!window.confirm(msg)) return;
    clearAllBtn.disabled = true;
    await host.clearStorage();
  }, { id: 'clear-storage', className: 'danger' });

  openPanel(tr('設定'),
    el('h3', {}, tr('マシン')),
    preset.row,
    cpuRow.row,
    clockRow.row,
    ramRow.row,
    iplRow.row,
    el('div', { className: 'row' },
      el('span', { className: 'note grow' }, tr('マシン設定の変更は「再起動」で反映されます。')),
      host.running() ? button(tr('再起動'), () => { closePanel(); host.restart(); }) : null),

    el('h3', {}, tr('入力')),
    checkRow('keyjoy', tr('キーをジョイスティックに'), host.keyjoy(), host.setKeyjoy),
    selectRow('mouse', tr('マウス'), mouseOpts, host.mouse(), host.setMouse).row,
    el('div', { className: 'row' },
      button(tr('キー設定'), () => host.openKeys(), { id: 'open-keys' })),

    el('h3', {}, tr('表示')),
    selectRow('aspect', tr('画面比率'), aspectOpts, host.aspect(), host.setAspect).row,
    host.hasFonts() ? el('div', { className: 'row' },
      button(tr('フォント: {0}', host.fontLabel()), () => host.openFonts(), { id: 'open-fonts' })) : null,

    el('h3', {}, tr('ストレージ')),
    note(gameTitle
      ? tr('「{0}」のセーブステートとディスク／HDD への書き込みを削除して初回起動時の状態に戻します。', gameTitle)
      : tr('セーブステート、ディスク／HDD への書き込み、保存済み ROM、各種設定をすべて削除して初回アクセス時の状態に戻します。')),
    el('div', { className: 'row' }, clearGameBtn, clearAllBtn),
  );
}
