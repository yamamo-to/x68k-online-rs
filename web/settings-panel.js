// Settings detail panes for the unified Hyper-V-style Settings modal.

import { tr } from './i18n.js';
import { el, button, confirmButton, note, closePanel } from './ui.js';

export const PRESETS = [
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

function selectKv(id, label, options, value, onchange) {
  const sel = el('select', { id, 'aria-label': label, onchange: () => onchange(sel.value) },
    ...options.map(([v, text]) => el('option', { value: String(v), selected: String(v) === String(value) }, text)));
  sel.value = String(value);
  return {
    row: el('div', { className: 'hv-kv' }, el('span', { className: 'hv-k' }, label), el('div', { className: 'hv-v' }, sel)),
    sel,
  };
}

function checkRow(id, label, checked, onchange) {
  const box = el('input', { type: 'checkbox', id, checked, onchange: () => onchange(box.checked) });
  return el('label', { className: 'row setting-row toggle' }, box, el('span', { className: 'grow' }, label));
}

export function machineSummary(host) {
  const cpu = host.cpu();
  return cpu ? String(cpu) : tr('自動');
}

export function renderMachineDetail(host, onChange) {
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

  const syncPreset = () => {
    preset.sel.value = matchPreset(host.cpu(), host.clock(), host.ram(), host.ipl());
  };

  const preset = selectKv('set-preset', tr('プリセット'), presetOpts,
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
      onChange();
    });

  const cpuRow = selectKv('set-cpu', 'CPU', cpuOpts, host.cpu(), (v) => { host.setCpu(Number(v)); syncPreset(); onChange(); });
  const clockRow = selectKv('set-clock', tr('クロック'), clockOpts, host.clock(), (v) => { host.setClock(Number(v)); syncPreset(); onChange(); });
  const ramRow = selectKv('set-ram', tr('メモリ'), ramOpts, host.ram(), (v) => { host.setRam(Number(v)); syncPreset(); onChange(); });
  const iplRow = selectKv('set-ipl', 'IPL ROM', iplOpts, host.ipl(), (v) => { host.setIpl(v); syncPreset(); onChange(); });

  return [
    el('h3', { className: 'hv-title' }, tr('マシン')),
    el('div', { className: 'hv-card' },
      preset.row,
      cpuRow.row,
      clockRow.row,
      ramRow.row,
      iplRow.row),
    note(tr('マシン設定の変更は「変更を反映して再起動」または「再起動」で反映されます。')),
  ];
}

export function renderInputDisplayDetail(host, onLangChange) {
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
  const langOpts = [
    ['en', 'English'],
    ['ja', tr('日本語')],
  ];
  return [
    el('h3', { className: 'hv-title' }, tr('入力・表示')),
    el('div', { className: 'hv-section' },
      el('h4', {}, tr('入力')),
      el('div', { className: 'hv-card' },
        checkRow('keyjoy', tr('キーをジョイスティックに'), host.keyjoy(), host.setKeyjoy),
        selectKv('mouse', tr('マウス'), mouseOpts, host.mouse(), host.setMouse).row,
        el('div', { className: 'row' },
          button(tr('キー設定'), () => host.openKeys(), { id: 'open-keys' })))),
    el('div', { className: 'hv-section' },
      el('h4', {}, tr('表示')),
      el('div', { className: 'hv-card' },
        selectKv('set-lang', tr('言語'), langOpts, host.lang(), (v) => {
          host.setLang(v);
          onLangChange?.();
        }).row,
        checkRow('chassis-toggle', tr('X68000 本体パネルを表示'), host.chassis(), host.setChassis),
        selectKv('aspect', tr('画面比率'), aspectOpts, host.aspect(), host.setAspect).row,
        host.hasFonts() ? el('div', { className: 'row' },
          button(tr('フォント: {0}', host.fontLabel()), () => host.openFonts(), { id: 'open-fonts' })) : null)),
  ];
}

export function renderStorageDetail(settingsHost, diskHost) {
  const set = diskHost ? diskHost.set() : [];
  const wipe = diskHost ? confirmButton(tr('最初からやり直す'), tr('セーブを消して起動し直す'), () => diskHost.wipe(), {
    id: 'wipe',
    disabled: !set.some((d) => d.savedAt && d.original),
  }) : null;
  const gameTitle = settingsHost.gameTitle();
  const clearGameBtn = gameTitle ? button(tr('保存データを初期化'), async () => {
    const msg = tr('「{0}」の保存データ（セーブステート、ディスク／HDD への書き込み内容）を削除し、初回起動時の状態に戻します。他のソフトや全体設定は残ります。この操作は元に戻せません。実行しますか？', gameTitle);
    if (!window.confirm(msg)) return;
    clearGameBtn.disabled = true;
    closePanel();
    await settingsHost.clearGame();
  }, { id: 'clear-game-storage', className: 'danger' }) : null;

  return [
    el('h3', { className: 'hv-title' }, tr('読み込み・データ')),
    ...(diskHost ? [
      el('div', { className: 'hv-card' },
        el('label', { className: 'toggle' },
          el('input', { type: 'checkbox', id: 'fast-load', checked: diskHost.fastLoad(), onchange: (e) => diskHost.setFastLoad(e.target.checked) }),
          tr('読み込みを自動で速くする')),
        note(tr('ディスクの転送を速め、音が鳴っていない読み込み中は早送りします。うまく動かないソフトではオフにしてください。'))),
      el('div', { className: 'hv-section' },
        el('h4', {}, tr('フロッピーの保存データ')),
        el('div', { className: 'row' }, wipe),
        note(tr('ゲームがディスクに書き込んだ内容は、このブラウザに自動で保存されます。作った空のディスクは「最初からやり直す」でも残ります。'))),
    ] : []),
    ...(gameTitle ? [
      el('div', { className: 'hv-section' },
        el('h4', {}, tr('ストレージ')),
        el('div', { className: 'hv-card' },
          note(tr('「{0}」のセーブステートとディスク／HDD への書き込みを削除して初回起動時の状態に戻します。', gameTitle)),
          el('div', { className: 'row' }, clearGameBtn))),
    ] : []),
  ];
}
