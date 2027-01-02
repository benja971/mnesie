// La fiche : son image, ses champs, et les textes lus ou entendus.
import { missingDescription } from './ai-page.js';
import { compact, drawPending, source } from './app-state.js';
import { detailBlock } from './detail.js';
import { h, icon } from './dom.js';
import { headings, isAgentNote, kindOf, noise, ORIGINS, plural, transcriptTitle, webLink } from './entry.js';
import { FILTERS } from './filters.js';
import { noteField } from './notes.js';
import { block, empty, LOADING, openLabel, thumbnail } from './parts.js';
import { pack } from './pictures.js';
import { byline, profilePosts } from './profile.js';
import { mainButton, moreButton } from './quick-actions.js';
import { versionsBlock } from './reread.js';
import { view } from './viewer.js';

/**
 * @param {string} title
 * @param {string | null} [text]
 */
const longText = (title, text) => {
  if (!text) return null;
  const body = h('p', { class: 'clamp' }, text);
  const more = h(
    'button',
    {
      class: 'pill',
      type: 'button',
      'aria-expanded': 'false',
      onclick: () => {
        const open = body.classList.toggle('clamp');
        more.textContent = open ? 'Tout lire' : 'Réduire';
        more.setAttribute('aria-expanded', String(!open));
      },
    },
    'Tout lire',
  );
  requestAnimationFrame(() => (more.hidden = body.scrollHeight <= body.clientHeight + 2));
  return block(title, body, more);
};

/**
 * Un texte souvent faux, replié avec un avertissement.
 * @param {string} title
 * @param {string} warning
 * @param {string | null} [text]
 */
const folded = (title, warning, text) =>
  text && h('section', { class: 'block' }, h('details', { class: 'read' }, h('summary', {}, icon('down', 12), title), h('p', { class: 'from' }, warning), h('p', { class: 'said' }, text)));

/** @param {Entry} entry */
const transcript = (entry) => {
  const [title, warning] = noise(entry) ?? [];
  return title ? folded(title, warning, entry.transcript) : longText(transcriptTitle(entry), entry.transcript);
};

/** @param {Entry} entry */
const screenText = (entry) =>
  // La partie détaillée a déjà une meilleure lecture des mêmes images.
  !entry.detail?.screens.length &&
  folded(ORIGINS.screen, 'Lecture automatique, souvent fausse. Elle sert surtout à la recherche.', entry.statements.filter(({ origin }) => origin === 'screen').map(({ text }) => text).join('\n\n'));

/** @param {Entry} entry */
const themeField = (entry) => {
  const select = h(
    'select',
    { class: 'theme', 'aria-label': 'Thème', onchange: () => source.annotate(entry, { theme: select.value }) },
    // Un PC plus récent peut donner un thème que cette app ne connaît pas encore.
    [...new Set([...source.state.themes, entry.theme])].map((theme) => h('option', { value: theme, selected: theme === entry.theme }, theme)),
  );
  return select;
};

/** @param {Entry} entry */
const cover = (entry) => {
  const isProfile = kindOf(entry) === 'profile';
  // L'image d'un compte ne s'agrandit pas : elle mène à son profil.
  const media = isProfile ? [] : source.media(entry);
  const video = media.some(({ mime }) => mime.startsWith('video/')) || (!media.length && FILTERS.Vidéos(entry));
  const content = [
    thumbnail(entry, 28),
    video && h('span', { class: 'play' }, compact.matches ? icon('play', 22) : icon(media.length ? 'play' : 'external', 14)),
    entry.media.length > 1 && !isProfile && h('span', { class: 'count' }, plural(entry.media.length, 'média')),
  ];
  if (media.length) {
    return h('button', { class: 'cover', type: 'button', 'aria-label': video ? 'Lire la vidéo' : "Agrandir l'image", onclick: () => view(entry, media) }, content);
  }
  const link = webLink(entry.url);
  return link
    ? h('a', { class: 'cover', href: link, target: '_blank', rel: 'noreferrer', 'aria-label': openLabel(entry) }, content)
    : h('div', { class: 'cover' }, content);
};

/** @param {Entry} entry */
export const card = (entry) => {
  const link = webLink(entry.url);
  const names = headings(entry);
  const doing = h('div', { class: 'doing only-pc' }, mainButton(), moreButton());
  const images = pack(source, entry, doing, drawPending);
  if (images) doing.append(images);
  return h(
    'article',
    { class: 'card', 'aria-label': 'Fiche', 'data-scroll': `card-${entry.id}`, 'data-entry': entry.id },
    h(
      'div',
      { class: 'lead' },
      cover(entry),
      h(
        'div',
        {},
        h('h2', {}, entry.title),
        byline(entry),
        themeField(entry),
        link && h('a', { class: 'pill', href: link, target: '_blank', rel: 'noreferrer' }, icon('external', 13), openLabel(entry)),
      ),
    ),
    doing,
    entry.summary && block('Résumé', h('p', { class: 'strong' }, entry.summary)),
    entry.points.length > 0 && block(names.points, h('ul', {}, entry.points.map((point) => h('li', {}, point)))),
    detailBlock(source, entry, view),
    entry.visual && block(names.visual, h('p', {}, entry.visual)),
    profilePosts(entry),
    entry.tools && block('Outils cités', h('p', {}, entry.tools)),
    !entry.described && !isAgentNote(entry) && block('Description', missingDescription(source, entry)),
    transcript(entry),
    longText(names.caption, entry.caption),
    longText('Texte', entry.text),
    versionsBlock(source, entry),
    screenText(entry),
    noteField(entry),
  );
};

/** @param {string} id */
export const detail = (id) => {
  const entry = source.state.entries.find((candidate) => candidate.id === id);
  /** @param {MouseEvent} event */
  const back = (event) => {
    event.preventDefault();
    if (history.length > 1) history.back();
    else location.hash = '#/bibliotheque';
  };
  const link = entry && webLink(entry.url);
  return h(
    'div',
    { class: 'detail', 'data-scroll': `card-${id}` },
    h('a', { class: 'float left', href: '#/bibliotheque', 'aria-label': 'Retour', onclick: back }, icon('back', 18)),
    entry &&
      h(
        'div',
        { class: 'deck', 'data-entry': entry.id },
        mainButton(),
        link && h('button', { class: 'round', type: 'button', 'data-act': 'link', 'aria-label': 'Copier le lien' }, icon('link', 18)),
        link && h('a', { class: 'round', href: link, target: '_blank', rel: 'noreferrer', 'aria-label': openLabel(entry) }, icon('external', 18)),
      ),
    entry ? card(entry) : !source.state.loaded ? empty(LOADING) : empty('Fiche introuvable', "Cette fiche n'est pas encore arrivée ici, ou elle a été retirée."),
  );
};
