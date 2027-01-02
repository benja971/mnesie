// Les morceaux que plusieurs écrans dessinent : un panneau, une page vide, la miniature d'une fiche.
import { source } from './app-state.js';
import { h, icon } from './dom.js';
import { kindOf, KINDS } from './entry.js';
import { wantsMotion } from './motion.js';

export const LOADING = 'Lecture de la bibliothèque…';
/** @param {Entry} entry */
export const openLabel = (entry) => (entry.platform && entry.platform !== 'instagram' ? "Voir l'original" : KINDS[kindOf(entry)].open);
/** @param {Entry} entry */
export const themeTag = (entry) => entry.theme !== 'Autre' && entry.theme;

/**
 * @param {Entry} entry
 * @param {number} [iconSize]
 */
export const thumbnail = (entry, iconSize = 16) => {
  if (!entry.has_thumbnail) return h('span', { class: 'thumb missing' }, icon(KINDS[kindOf(entry)].icon, iconSize));
  const image = h('img', { class: `thumb ${kindOf(entry)}`, alt: '', loading: 'lazy', decoding: 'async' });
  image.addEventListener('error', () => image.removeAttribute('src'));
  source.thumbnail(entry).then((url) => url && image.setAttribute('src', url));
  return image;
};

/** @param {{ id: string }} entry */
export const entryLink = (entry) => `#/reel/${entry.id}`;

/**
 * @param {any} title
 * @param {any} actions
 * @param {any[]} content
 */
export const panel = (title, actions, ...content) =>
  h('div', { class: 'panel' }, h('header', { class: 'head' }, h('h1', {}, title), actions), content);

/**
 * @param {string} title
 * @param {string} [text]
 * @param {any} [action]
 */
export const empty = (title, text, action) => h('div', { class: 'empty' }, h('h2', {}, title), text && h('p', {}, text), action);

/**
 * Des puces sur une seule ligne, qui défile. Un fondu et, à la souris, une flèche montrent la suite.
 * @param {string} name
 * @param {Record<string, any>} attributes
 * @param {any} chips
 */
export const strip = (name, attributes, chips) => {
  const row = h('div', { class: 'chips', 'data-strip': name, ...attributes }, chips);
  /**
   * @param {number} step
   * @param {string} picture
   */
  const arrow = (step, picture) =>
    h('button', { class: `round ${picture}`, type: 'button', tabindex: -1, 'aria-hidden': 'true', onclick: () => row.scrollBy({ left: step * row.clientWidth * 0.7, behavior: wantsMotion() ? 'smooth' : 'auto' }) }, icon(picture, 13));
  const frame = h('div', { class: 'strip' }, row, arrow(-1, 'back'), arrow(1, 'forward'));
  const rest = () => row.scrollWidth - row.clientWidth - row.scrollLeft;
  const mark = () => {
    frame.classList.toggle('before', row.scrollLeft > 1);
    frame.classList.toggle('after', rest() > 1);
  };
  row.addEventListener('scroll', mark);
  row.addEventListener('wheel', (event) => {
    if (event.ctrlKey || Math.abs(event.deltaY) <= Math.abs(event.deltaX)) return;
    // Au bout de la ligne, la molette fait de nouveau défiler la page.
    if (event.deltaY > 0 ? rest() <= 1 : row.scrollLeft <= 0) return;
    event.preventDefault();
    row.scrollLeft += event.deltaY * (event.deltaMode === WheelEvent.DOM_DELTA_LINE ? 16 : 1);
  });
  row.addEventListener('keydown', (event) => {
    const next = /** @type {Record<string, string>} */ ({ ArrowLeft: 'previousElementSibling', ArrowRight: 'nextElementSibling' })[event.key];
    const chip = next && /** @type {any} */ (document.activeElement)[next];
    if (!chip?.matches('button')) return;
    event.preventDefault();
    chip.focus();
  });
  const resized = new ResizeObserver(mark);
  [row, ...row.children].forEach((node) => resized.observe(node));
  return frame;
};

/**
 * @param {ScrollBehavior} behavior
 * @param {ParentNode} [within]
 */
export const showPressedChip = (behavior, within = document) => {
  for (const row of within.querySelectorAll('.shell:not(.leaving) [data-strip]')) {
    const chip = /** @type {HTMLElement} */ (row.querySelector('[aria-pressed="true"]'));
    if (chip) row.scrollTo({ left: chip.offsetLeft - (row.clientWidth - chip.offsetWidth) / 2, behavior });
  }
};

/**
 * @param {string} title
 * @param {any[]} content
 */
export const block = (title, ...content) => h('section', { class: 'block' }, h('h3', {}, title), content);
