// Les actions rapides d'une fiche, par bouton, par touche ou par menu, et le choix de plusieurs fiches.
import { copyImage, copyText, copyWithPictures, openSheet, tick, toast } from './actions.js';
import { compact, showRoute, source, ui } from './app-state.js';
import { h, icon, keys, tip } from './dom.js';
import { brief, plural, webLink } from './entry.js';
import { fly, sink } from './motion.js';
import { noteOf } from './notes.js';
import { entryLink, thumbnail } from './parts.js';
import { attached, sendPack } from './pictures.js';
import { route } from './route.js';
import { viewing } from './viewer.js';

/** @typedef {{ entry: Entry }} Subject */
/** @typedef {{ id: string, key?: string, icon: string, label: string, fits: (subject: Subject) => unknown }} Action */

// Une action qui ne vaut pas pour un sujet n'est pas montrée.
/** @param {Subject} subject */
const linkOf = ({ entry }) => webLink(entry.url);
/** @type {Action[]} */
export const ACTIONS = [
  { id: 'claude', key: 'C', icon: 'claude', label: 'Copier pour Claude', fits: ({ entry }) => entry },
  // Le téléphone et le site n'ont que des miniatures.
  { id: 'pictures', key: 'J', icon: 'image', label: 'Choisir les images à joindre', fits: ({ entry }) => entry?.has_thumbnail && source.pictures },
  { id: 'image', key: 'I', icon: 'image', label: "Copier l'image", fits: ({ entry }) => entry?.has_thumbnail && source.state.kind === 'laptop' },
  { id: 'link', key: 'L', icon: 'link', label: 'Copier le lien', fits: linkOf },
  { id: 'open', key: 'O', icon: 'external', label: "Voir l'original", fits: linkOf },
  { id: 'note', key: 'N', icon: 'note', label: 'Noter', fits: ({ entry }) => entry },
  { id: 'pick', key: 'X', icon: 'pick', label: 'Choisir plusieurs', fits: ({ entry }) => entry },
  // Le PC garde la bibliothèque : lui seul en retire une fiche. Sans touche, pour ne pas le faire par erreur.
  { id: 'remove', icon: 'remove', label: 'Supprimer', fits: ({ entry }) => entry && !viewing && source.remove },
];
const BY_TOUCH = ['claude', 'link', 'open'];
/** @param {Subject} subject */
export const actionsFor = (subject) =>
  ACTIONS.filter(({ fits }) => fits(subject)).map((action) => (action.id === 'pick' && ui.picked.has(subject.entry.id) ? { ...action, label: 'Ne plus choisir' } : action));

/** @param {Element | null | undefined} node */
export const subjectOf = (node) => {
  const id = /** @type {HTMLElement | null | undefined} */ (node?.closest('[data-entry]'))?.dataset.entry;
  const entry = id && source.state.entries.find((candidate) => candidate.id === id);
  return entry ? { entry } : null;
};
// Ce que vise une touche : la ligne choisie, sinon la fiche affichée.
export const currentSubject = () => (viewing ? { entry: viewing } : (subjectOf(document.activeElement) ?? subjectOf(document.querySelector('.shell:not(.leaving) .card'))));

/** @param {Entry} entry */
export const itemClass = (entry) => `item ${ui.picked.has(entry.id) ? 'picked' : ''}`;
/**
 * @param {Subject} subject
 * @param {string[]} ids
 */
const roundButtons = (subject, ids) =>
  ids
    .map((id) => /** @type {Action} */ (ACTIONS.find((action) => action.id === id)))
    .filter(({ fits }) => fits(subject))
    .map(({ id, key, icon: picture, label }) => h('button', { class: 'round act', type: 'button', tabindex: -1, 'data-act': id, 'aria-label': label }, icon(picture, 14), tip(label, key)));
/** @param {Record<string, any>} [props] */
export const moreButton = (props) => h('button', { class: 'round act', type: 'button', 'data-act': 'more', 'aria-label': 'Toutes les actions', 'aria-haspopup': 'menu', ...props }, icon('more', 14), tip('Toutes les actions'));
/**
 * @param {Subject} subject
 * @param {string[]} ids
 */
export const quick = (subject, ids) =>
  h(
    'span',
    { class: 'quick only-pc' },
    roundButtons(subject, ids),
    moreButton({ tabindex: -1 }),
  );
export const mainButton = () => h('button', { class: 'pill primary main', type: 'button', 'data-act': 'claude' }, icon('claude', 14), 'Copier pour Claude', keys('C'));
export const pickedEntries = () => /** @type {Entry[]} */ ([...ui.picked].map((id) => source.state.entries.find((entry) => entry.id === id)).filter(Boolean));

export const pickBar = () => {
  const entries = pickedEntries();
  if (!entries.length) return null;
  return h(
    'div',
    { class: 'many', role: 'group', 'aria-label': 'Fiches choisies' },
    h('span', { class: 'pile' }, entries.slice(-4).map((entry) => h('span', { 'data-id': `pile-${entry.id}` }, thumbnail(entry, 12)))),
    h('strong', { role: 'status' }, plural(entries.length, 'fiche')),
    mainButton(),
    entries.some((entry) => webLink(entry.url)) && h('button', { class: 'round act', type: 'button', 'data-act': 'link', 'aria-label': 'Copier les liens' }, icon('link', 14), tip('Copier les liens', 'L')),
    h('button', { class: 'round act', type: 'button', 'data-act': 'clear', 'aria-label': 'Ne plus rien choisir' }, icon('cross', 14), tip('Ne plus rien choisir', 'Échap')),
  );
};
// Le choix change sans redessiner l'écran : la liste garde sa place et ses mouvements.
const showPicks = () => {
  for (const node of /** @type {NodeListOf<HTMLElement>} */ (document.querySelectorAll('.item[data-entry]'))) node.classList.toggle('picked', ui.picked.has(/** @type {string} */ (node.dataset.entry)));
  const before = document.querySelector('.many');
  const known = new Set([...(/** @type {NodeListOf<HTMLElement> | undefined} */ (before?.querySelectorAll('.pile > span')) ?? [])].map((node) => node.dataset.id));
  const bar = pickBar();
  if (bar && before) {
    bar.classList.add('still');
    for (const node of /** @type {NodeListOf<HTMLElement>} */ (bar.querySelectorAll('.pile > span'))) node.classList.toggle('new', !known.has(node.dataset.id));
  }
  if (before && bar) before.replaceWith(bar);
  else if (bar) document.querySelector('.shell:not(.leaving) main')?.append(bar);
  else if (before) {
    before.classList.remove('many');
    before.classList.add('many-going');
    sink(/** @type {HTMLElement} */ (before));
  }
  return bar;
};
/** @param {Entry} entry */
export const togglePick = (entry) => {
  const from = document.querySelector(`.item[data-entry="${CSS.escape(entry.id)}"] img.thumb`)?.getBoundingClientRect();
  const added = !ui.picked.delete(entry.id);
  if (added) ui.picked.add(entry.id);
  const first = !document.querySelector('.many');
  const bar = showPicks();
  if (!added || !from || !bar) return;
  // L'image rejoint la pile, mesurée à sa place définitive.
  bar.classList.add('still');
  const target = /** @type {HTMLImageElement | null} */ (bar.querySelector(`[data-id="${CSS.escape(`pile-${entry.id}`)}"] img.thumb`));
  if (target) source.thumbnail(entry).then(() => {
    fly(from, target, document.body);
    if (first) bar.classList.remove('still');
  });
};
export const clearPicks = () => {
  ui.picked.clear();
  showPicks();
};

/**
 * @param {Promise<boolean | void>} copying
 * @param {string} text
 */
const say = async (copying, text) => {
  // Android 13 montre lui-même ce qui vient d'être copié.
  if (!(await copying)) toast(text);
};
/** @param {string} address */
const visit = (address) => h('a', { href: address, target: '_blank', rel: 'noreferrer' }).click();
/** @param {Entry} entry */
const writeNote = (entry) => {
  showCard(entry);
  document.getElementById('note')?.focus();
};

/**
 * @param {Entry[]} entries
 * @param {string} copied
 */
const copyPictured = async (entries, copied) => {
  let count = 0;
  /** @type {Error | null} */
  let failure = null;
  const prepare = async () => {
    // Des images illisibles ne retiennent pas le texte.
    const lists = await attached(source, entries).catch((error) => {
      failure = error;
      return [];
    });
    const pictured = entries.map((entry, position) => ({ ...entry, pictures: lists[position] }));
    const images = lists.flat().map(({ path }) => path);
    count = images.length;
    return { text: brief(pictured), attached: brief(pictured, false), images };
  };
  await copyWithPictures(prepare());
  sendPack();
  if (failure) toast(`${copied} sans image : ${/** @type {Error} */ (failure).message}`, { failed: true });
  else toast(count ? `${copied} avec ${plural(count, 'image')}` : `${copied} pour Claude`);
};

/**
 * @param {Entry} entry
 * @param {boolean} byKey
 */
const choosePictures = async (entry, byKey) => {
  showCard(entry);
  // Une fiche tout juste montrée lit d'abord ses images.
  await attached(source, [entry]);
  /** @type {import('./pictures.js').PackButton | null} */ (document.querySelector('.shell:not(.leaving) .card .pack'))?.toggle?.(byKey);
};

/** @param {Entry} entry */
const showCard = (entry) => {
  if (document.querySelector(`.shell:not(.leaving) .card[data-entry="${CSS.escape(entry.id)}"]`)) return;
  location.hash = entryLink(entry);
  showRoute();
};

/** @param {Entry} entry */
const putBack = async (entry) => {
  try {
    await /** @type {NonNullable<Source['restore']>} */ (source.restore)(entry);
    toast('Fiche remise');
  } catch (error) {
    toast(`Pas remise : ${error.message}`, { failed: true });
  }
};

/** @param {Entry} entry */
const removeEntry = async (entry) => {
  try {
    await /** @type {NonNullable<Source['remove']>} */ (source.remove)(entry);
  } catch (error) {
    toast(`Pas supprimée : ${error.message}`, { failed: true });
    return;
  }
  ui.picked.delete(entry.id);
  showPicks();
  if (compact.matches && route().name === 'reel') location.hash = '#/bibliotheque';
  toast('Fiche supprimée', { undo: () => putBack(entry) });
};

/**
 * Fait une action et dit qu'elle est faite. `all` : sur toutes les fiches choisies. Rend `true` si c'est fait.
 * @param {string} id
 * @param {Subject | null} subject
 * @param {{ button?: HTMLElement, from?: Element, all?: boolean, byKey?: boolean }} [options]
 */
export const act = async (id, subject, { button, from, all = false, byKey = false } = {}) => {
  const entries = all && ui.picked.size ? pickedEntries() : /** @type {Entry[]} */ ([subject?.entry].filter(Boolean));
  try {
    if (id === 'claude') {
      const noted = entries.map((entry) => ({ ...entry, note: noteOf(entry) }));
      const copied = entries.length > 1 ? `${entries.length} fiches copiées` : 'Fiche copiée';
      if (source.pictures) await copyPictured(noted, copied);
      else await say(copyText(brief(noted)), `${copied} pour Claude`);
    } else if (id === 'link') {
      const links = entries.length ? entries.map(({ url }) => webLink(url)).filter(Boolean) : [linkOf(/** @type {Subject} */ (subject))];
      await say(copyText(links.join('\n')), links.length > 1 ? `${links.length} liens copiés` : 'Lien copié');
    } else if (id === 'image') {
      const [entry] = entries;
      const shown = viewing && /** @type {HTMLImageElement | HTMLVideoElement} */ (document.querySelector('.viewer :is(video, img)'));
      const original = source.media(entry).find(({ mime }) => mime.startsWith('image/'))?.url;
      await copyImage(/** @type {string | HTMLVideoElement} */ (shown ? (shown.tagName === 'VIDEO' ? shown : shown.src) : (original ?? (await source.thumbnail(entry)))));
      toast('Image copiée', { image: /** @type {string} */ (await source.thumbnail(entry)), from });
    } else if (id === 'open') visit(/** @type {string} */ (linkOf(/** @type {Subject} */ (subject))));
    else if (id === 'note') writeNote(entries[0]);
    else if (id === 'pictures') choosePictures(entries[0], byKey);
    else if (id === 'pick') togglePick(entries[0]);
    else if (id === 'remove') await removeEntry(entries[0]);
    else if (id === 'clear') clearPicks();
    if (['claude', 'link', 'image'].includes(id)) tick(button);
    return true;
  } catch (error) {
    toast(id === 'image' ? `Image pas copiée : ${error.message}` : 'Copie refusée. Clique dans la page, puis réessaie.', { failed: true });
    return false;
  }
};

/**
 * @param {Subject} subject
 * @param {Element | null} [node]
 */
export const menuItems = (subject, node) =>
  actionsFor(subject).map((action) => ({ label: action.label, picture: action.icon, key: action.key, run: () => act(action.id, subject, { from: /** @type {Element | undefined} */ (node?.querySelector('img.thumb')) }) }));
/** @param {Subject} subject */
export const showSheet = (subject) =>
  openSheet(
    actionsFor(subject)
      .filter(({ id }) => BY_TOUCH.includes(id))
      .map((action) => ({ label: action.label, picture: action.icon, main: action.id === 'claude', run: () => act(action.id, subject) })),
    [thumbnail(subject.entry), h('strong', {}, subject.entry.title)],
  );
