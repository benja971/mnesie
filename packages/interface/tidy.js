// Le réglage « Nettoyer ma dictée » du téléphone.
import { toast } from './actions.js';
import { source } from './app-state.js';
import { h } from './dom.js';

const TIDY_KEY = 'mnesie-nettoyer-dictee';
export const wantsTidy = () => {
  try {
    return localStorage.getItem(TIDY_KEY) === 'true';
  } catch {
    return false;
  }
};

/** @param {string | null | undefined} host */
const tidyExplanation = (host) => {
  if (host === null) return "Ton PC n'a pas de modèle pour le faire : ta note restera telle quelle.";
  const model = host ? `à ${host}, le modèle réglé sur ton PC` : 'au modèle réglé sur ton PC';
  return `Ta note est envoyée ${model}, qui enlève les hésitations. Ce que tu as dit reste gardé.`;
};

// La feuille de partage ouverte ne se redessine pas : elle doit quand même dire où part la note.
export const refreshTidy = () => {
  const explanation = document.getElementById('tidy-more');
  if (explanation) explanation.textContent = tidyExplanation(source.state.modelHost);
};

export const tidySetting = () => {
  const toggle = h('button', {
    class: 'switch',
    type: 'button',
    role: 'switch',
    'aria-checked': String(wantsTidy()),
    'aria-labelledby': 'tidy',
    'aria-describedby': 'tidy-more',
    onclick: () => {
      const wanted = String(!wantsTidy());
      try {
        localStorage.setItem(TIDY_KEY, wanted);
        toggle.setAttribute('aria-checked', wanted);
      } catch {
        toast('Réglage pas enregistré', { failed: true });
      }
    },
  });
  return h(
    'div',
    { class: 'setting' },
    h('div', { class: 'grow' }, h('strong', { id: 'tidy' }, 'Nettoyer ma dictée'), h('p', { class: 'muted', id: 'tidy-more' }, tidyExplanation(source.state.modelHost))),
    toggle,
  );
};
