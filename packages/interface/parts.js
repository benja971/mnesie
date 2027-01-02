// Les morceaux que plusieurs écrans dessinent : un panneau, une page vide, la miniature d'une fiche.
import { source } from './app-state.js';
import { h, icon } from './dom.js';
import { kindOf, KINDS } from './entry.js';

export const LOADING = 'Lecture de la bibliothèque…';
export const openLabel = (entry) => (entry.platform && entry.platform !== 'instagram' ? "Voir l'original" : KINDS[kindOf(entry)].open);
export const themeTag = (entry) => entry.theme !== 'Autre' && entry.theme;

export const thumbnail = (entry, iconSize = 16) => {
  if (!entry.has_thumbnail) return h('span', { class: 'thumb missing' }, icon(KINDS[kindOf(entry)].icon, iconSize));
  const image = h('img', { class: `thumb ${kindOf(entry)}`, alt: '', loading: 'lazy', decoding: 'async' });
  image.addEventListener('error', () => image.removeAttribute('src'));
  source.thumbnail(entry).then((url) => url && image.setAttribute('src', url));
  return image;
};

export const entryLink = (entry) => `#/reel/${entry.id}`;

export const panel = (title, actions, ...content) =>
  h('div', { class: 'panel' }, h('header', { class: 'head' }, h('h1', {}, title), actions), content);

export const empty = (title, text, action) => h('div', { class: 'empty' }, h('h2', {}, title), text && h('p', {}, text), action);
