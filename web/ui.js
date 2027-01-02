// Small DOM helpers and the modal panel.

import { lang } from './i18n.js';

export const $ = (id) => document.getElementById(id);

export function el(tag, props = {}, ...children) {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(props)) {
    if (k.includes('-')) e.setAttribute(k, v);
    else e[k] = v;
  }
  e.append(...children.filter((c) => c != null && c !== false));
  return e;
}

export const button = (text, onclick, props = {}) => el('button', { type: 'button', onclick, ...props }, text);

/** A button that asks for a second click before running `action`. */
export function confirmButton(text, ask, action, props = {}) {
  let armed = false;
  const b = button(text, () => {
    if (armed) return action();
    armed = true;
    b.textContent = ask;
    b.classList.add('danger');
    setTimeout(() => { armed = false; b.textContent = text; b.classList.remove('danger'); }, 4000);
  }, props);
  return b;
}

export const note = (text) => el('p', { className: 'note' }, text);

export const panelOpen = () => $('panel').open;

export function openPanel(title, ...body) {
  $('panel').classList.remove('wide');
  $('panel-title').textContent = title;
  $('panel-body').replaceChildren(...body.filter(Boolean));
  if (!$('panel').open) $('panel').showModal();
}

export function closePanel() {
  $('panel').close();
  if (!$('reset').disabled) $('screen').focus();
}

export const when = (t) => new Date(t).toLocaleString(lang === 'ja' ? 'ja-JP' : 'en-US', { month: 'numeric', day: 'numeric', hour: '2-digit', minute: '2-digit' });
