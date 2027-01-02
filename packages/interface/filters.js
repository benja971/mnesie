// Le tri de la bibliothèque : par thème, par genre, et selon qui a ajouté la fiche.
import { source, ui } from './app-state.js';
import { isAgentNote, isVideo, kindOf } from './entry.js';

/** @type {Record<string, string>} */
export const VIEWS = {
  Dashboard: 'Dashboards',
  Liste: 'Listes et tableaux',
  Interface: 'Interfaces',
  "Design avec l'IA": "Design avec l'IA",
  'Conseil SaaS': 'Conseils SaaS',
  'Agents et outils IA': 'Agents et outils IA',
  'Outils et open source': 'Outils et open source',
};
/** @type {Record<string, (entry: Entry) => boolean>} */
export const FILTERS = {
  Vidéos: isVideo,
  Images: (entry) => kindOf(entry) === 'reel' && entry.media.length > 0 && entry.media.every(({ mime }) => mime.startsWith('image/')),
  'Pages web': (entry) => kindOf(entry) === 'page',
  Profils: (entry) => kindOf(entry) === 'profile',
  Documents: (entry) => ['pdf', 'text'].includes(kindOf(entry)),
  'Avec une note': (entry) => Boolean(entry.note),
  'Sans description': (entry) => !entry.described && !isAgentNote(entry),
};
// Un assistant signe ce qu'il ajoute. Ce que la personne a partagé aussi est à elle.
/** @type {Record<string, (entry: Entry) => boolean>} */
export const ADDERS = {
  Moi: (entry) => !entry.added_by,
  'Un assistant': (entry) => Boolean(entry.added_by),
};

export const knownThemes = () => Object.keys(VIEWS).filter((theme) => source.state.entries.some((entry) => entry.theme === theme));

/** @param {string} text */
export const capital = (text) => text[0].toUpperCase() + text.slice(1);
export const byAdder = () => `ajouté par ${/** @type {string} */ (ui.adder).toLowerCase()}`;
/** @param {Entry} entry */
export const isByChosen = (entry) => !ui.adder || ADDERS[ui.adder](entry);
// Sans rien d'un assistant, il n'y a rien à trier.
export const offersAdders = () => Boolean(ui.adder) || source.state.entries.some(ADDERS['Un assistant']);

export const visibleEntries = () =>
  source.state.entries.filter(
    (entry) => (!ui.theme || entry.theme === ui.theme) && (!ui.filter || FILTERS[ui.filter](entry)) && isByChosen(entry),
  );

export const usefulFilters = () => Object.keys(FILTERS).filter((name) => ui.filter === name || source.state.entries.some(FILTERS[name]));
