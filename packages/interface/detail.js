// La partie détaillée d'une fiche : ses règles ou ses étapes, avec leurs valeurs et l'image
// qui les montre.
import { h, icon } from './dom.js';
import { FROM, kindOf, placeOf, plural } from './entry.js';

/**
 * @typedef {(entry: Entry, media: { mime: string, url: string }[]) => unknown} Show
 * @typedef {{ small: string, full: string }} Picture
 */

/**
 * @param {Entry} entry
 * @param {{ artifact_id?: string, time_secs?: number }} item
 * @param {Picture | '' | undefined} picture
 * @param {Show} show
 */
const shot = (entry, item, picture, show) =>
  picture &&
  h(
    'button',
    { class: 'shown', type: 'button', 'aria-label': `Agrandir : ${placeOf(item)}`, onclick: () => show(entry, [{ mime: 'image/jpeg', url: picture.full }]) },
    h('img', { src: picture.small, alt: '', loading: 'lazy', decoding: 'async' }),
  );

/**
 * @param {Entry} entry
 * @param {DetailItem} item
 * @param {Picture | '' | undefined} picture
 * @param {Show} show
 */
const row = (entry, item, picture, show) =>
  h(
    'li',
    {},
    h(
      'div',
      {},
      h('p', { class: 'rule' }, item.text),
      item.values.length > 0 && h('p', { class: 'values' }, item.values.map((value) => h('code', {}, value))),
      item.reason && h('p', {}, item.reason),
      h('p', { class: 'from' }, [FROM[/** @type {'said' | 'written'} */ (item.origin)], placeOf(item)].filter(Boolean).join(' · ')),
    ),
    shot(entry, item, picture, show),
  );

/**
 * `show` agrandit une image de la fiche.
 * @param {Source} source
 * @param {Entry} entry
 * @param {Show} show
 */
export const detailBlock = (source, entry, show) => {
  const { detail } = entry;
  if (detail) {
    const picture = /** @param {{ artifact_id?: string }} item */ (item) => item.artifact_id && source.shot?.(detail.capture_id, item.artifact_id);
    return h(
      'section',
      { class: 'block detailed' },
      h('h3', {}, 'En détail'),
      detail.sections.map(({ title, items }) => [h('h4', {}, title), h('ul', { class: 'rules' }, items.map((item) => row(entry, item, picture(item), show)))]),
      detail.screens.length > 0 &&
        h(
          'details',
          { class: 'read' },
          h('summary', {}, icon('down', 12), `Texte lu sur ${plural(detail.screens.length, 'image')}`),
          h('p', { class: 'from' }, `Lecture automatique, parfois fausse${source.shot ? " : l'image à côté fait foi" : ''}.`),
          h('ul', { class: 'rules' }, detail.screens.map((screen) => h('li', {}, h('div', {}, h('p', { class: 'from' }, placeOf(screen)), h('pre', {}, screen.text)), shot(entry, screen, picture(screen), show)))),
        ),
      detail.unspecified.length > 0 && [h('h4', {}, 'Ce que la source ne précise pas'), h('ul', {}, detail.unspecified.map((text) => h('li', {}, text)))],
    );
  }
  // Un document ne part vers l'IA que si la personne l'a permis.
  const leaves = entry.url ? ['reel', 'page'].includes(kindOf(entry)) : source.state.setup?.ai?.current?.sends_documents;
  if (!source.detail || !entry.described || !leaves) return null;
  const pending = source.state.details?.find(({ capture_id: id }) => id === entry.capture_id);
  if (pending && !pending.error) {
    return h('section', { class: 'block detailed' }, h('h3', {}, 'En détail'), h('p', { class: 'writing', role: 'status' }, 'Le détail s’écrit, il apparaîtra ici…'));
  }
  const button = h(
    'button',
    {
      class: 'pill',
      type: 'button',
      'data-id': `detail-${entry.id}`,
      onclick: async () => {
        button.disabled = true;
        await /** @type {NonNullable<Source['detail']>} */ (source.detail)(entry).catch((error) => {
          button.disabled = false;
          note.textContent = `Pas demandé : ${error.message}`;
        });
      },
    },
    icon(pending ? 'retry' : 'list', 13),
    pending ? 'Réessayer' : 'Détailler',
  );
  const note = h('p', { class: 'muted', role: 'status' }, pending ? "Le détail n'a pas pu être écrit." : 'Chaque règle ou étape, avec ses valeurs et son image.');
  return h('section', { class: 'block detailed offer' }, button, note);
};
