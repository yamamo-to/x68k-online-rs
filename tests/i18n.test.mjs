// Every interface string needs an English translation.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { EN, tr, setLang } from '../web/i18n.js';
import { X68K_KEYS, x68kLabel, keyLabel } from '../web/keymap.js';

const web = new URL('../web/', import.meta.url);
const read = (f) => fs.readFileSync(new URL(f, web), 'utf8');
const sources = fs.readdirSync(web).filter((f) => f.endsWith('.js') && f !== 'i18n.js');
const JA = /[\u3000-\u30ff\u4e00-\u9fff\uff00-\uffef]/;
const CALL = /\btr\('([^']*)'/g;

const used = new Set(sources.flatMap((f) => [...read(f).matchAll(CALL)].map((m) => m[1])));
for (const [, attrs, text] of read('index.html').matchAll(/<[^<>\s]+([^<>]*\bdata-t\b[^<>]*)>([^<]*)/g)) {
  if (text.trim()) used.add(text);
  for (const m of attrs.matchAll(/(?:aria-label|title)="([^"]*)"/g)) used.add(m[1]);
}
for (const [name] of X68K_KEYS) if (JA.test(name) && !name.startsWith('テンキー ')) used.add(name);

test('every string has a translation', () => {
  assert.ok(used.size > 100);
  assert.deepEqual([...used].filter((k) => !EN[k]), []);
});

test('no unused translations', () => {
  assert.deepEqual(Object.keys(EN).filter((k) => !used.has(k)), []);
});

test('translations keep their placeholders', () => {
  const holes = (s) => (s.match(/\{\d\}/g) ?? []).sort().join();
  for (const [ja, en] of Object.entries(EN)) {
    assert.equal(holes(en), holes(ja), ja);
    assert.ok(!JA.test(en), en);
  }
});

test('no Japanese text bypasses tr()', () => {
  // Longer passages written in both languages, and key names translated on display.
  const allowed = { 'setup.js': /pick\(|^\s*link\(|^\s*\[|^\s*'/, 'keymap.js': /0x|テンキー /, 'main.js': /'日本語'/ };
  const left = [];
  for (const f of sources) {
    read(f).split('\n').forEach((line, i) => {
      const rest = line.replace(CALL, '').replace(/(^|\s)\/\/.*/, '');
      if (JA.test(rest) && !allowed[f]?.test(line)) left.push(`${f}:${i + 1}: ${line.trim()}`);
    });
  }
  assert.deepEqual(left, []);
});

test('switching languages', () => {
  setLang('en');
  assert.equal(tr('ドライブ {0}', 1), EN['ドライブ {0}'].replace('{0}', 1));
  for (const [name] of X68K_KEYS) assert.ok(!JA.test(x68kLabel(name)), name);
  for (const code of ['', 'ShiftLeft', 'AltRight', 'Numpad1']) assert.ok(!JA.test(keyLabel(code)), code);
  setLang('ja');
  assert.equal(tr('ドライブ {0}', 1), 'ドライブ 1');
});
