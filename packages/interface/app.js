import { SEND_STATES, day as fullDay, openAdder } from './adder.js';
import { aiAbout, aiInvitation, aiOnPhone, aiPage, missingDescription } from './ai-page.js';
import { assistantParts, isLive } from './assistants.js';
import { detailBlock } from './detail.js';
import { listenToDrops, refusal } from './drop.js';
import { copyImage, copyText, copyWithPictures, isMenuOpen, leaveMenu, openMenu, openSheet, tick, toast } from './actions.js';
import { attached, closePack, isPackOpen, pack, sendPack } from './pictures.js';
import { h, icon, keys, progress, tip } from './dom.js';
import { addedBy, isAgentNote, KINDS, ORIGINS, author, brief, headings, isVideo, postName, joined, kindOf, length, noise, plural, transcriptTitle, webLink } from './entry.js';
import { isLaptop, openLaptop } from './laptop.js';
import { closeEntry, closeSearch, enlarge, fly, glide, isMoving, morph, openEntry, openSearch, rearrange, settle, shrink, sink, wantsMotion } from './motion.js';
import { android, openPhone, pairFromLink, pairing, readAndroidShares } from './phone.js';
import { isPairingLink } from './relay.js';
import { relayPage } from './relay-page.js';
import { scanPairing } from './scan.js';
import { rereadOffer, versionsBlock } from './reread.js';
import { buildIndex, excerpt, search } from './search.js';
import { marked, openSeek, reason, seekBox } from './seek.js';

const VIEWS = {
  Dashboard: 'Dashboards',
  Liste: 'Listes et tableaux',
  Interface: 'Interfaces',
  "Design avec l'IA": "Design avec l'IA",
  'Conseil SaaS': 'Conseils SaaS',
  'Agents et outils IA': 'Agents et outils IA',
  'Outils et open source': 'Outils et open source',
};
const FILTERS = {
  Vidéos: isVideo,
  Images: (entry) => kindOf(entry) === 'reel' && entry.media.length > 0 && entry.media.every(({ mime }) => mime.startsWith('image/')),
  'Pages web': (entry) => kindOf(entry) === 'page',
  Profils: (entry) => kindOf(entry) === 'profile',
  Documents: (entry) => ['pdf', 'text'].includes(kindOf(entry)),
  'Avec une note': (entry) => Boolean(entry.note),
  'Sans description': (entry) => !entry.described && !isAgentNote(entry),
};
// Un assistant signe ce qu'il ajoute. Ce que la personne a partagé aussi est à elle.
const ADDERS = {
  Moi: (entry) => !entry.added_by,
  'Un assistant': (entry) => Boolean(entry.added_by),
};
const LOADING = 'Lecture de la bibliothèque…';

const compact = matchMedia('(max-width: 820px)');
const DEVICE = matchMedia('(hover: hover) and (pointer: fine)').matches
  ? { this: 'ce navigateur', This: 'Ce navigateur', name: 'navigateur', isBrowser: true }
  : { this: 'cet appareil', This: 'Cet appareil', name: 'appareil', isBrowser: false };
// Chaque appareil garde son affichage de la bibliothèque. Sans mémoire, il repart de la liste.
const VIEW_KEY = 'mnesie-view';
const savedView = () => {
  try {
    return localStorage.getItem(VIEW_KEY) === 'grid' ? 'grid' : 'list';
  } catch {
    return 'list';
  }
};
const saveView = (view) => {
  try {
    localStorage.setItem(VIEW_KEY, view);
  } catch {
    // Le choix vaut alors jusqu'à la fermeture.
  }
};
const ui = { theme: null, filter: null, adder: null, view: savedView(), query: '', link: '', picked: new Set() };
const drafts = new Map();
let source;
let index;
let indexed;
let pending = false;
let refreshResults = null;
// La boîte de recherche du PC, quand elle est ouverte.
let seeking = null;
// La fenêtre qui ajoute un lien, quand elle est ouverte.
let adding = null;
// La fiche dont l'image ou la vidéo est ouverte en grand.
let viewing = null;
// La recherche ouverte depuis la bibliothèque s'y referme.
let openedFromHome = false;

const route = () => {
  const [name = '', ...rest] = location.hash.replace(/^#\/?/, '').split('/');
  return { name: name || 'bibliotheque', id: decodeURIComponent(rest.join('/')) };
};

const time = new Intl.DateTimeFormat('fr', { hour: '2-digit', minute: '2-digit' });
const day = new Intl.DateTimeFormat('fr', { day: 'numeric', month: 'short' });
const month = new Intl.DateTimeFormat('fr', { month: 'long', year: 'numeric' });

const daysAgo = (date) => {
  const midnight = (value) => new Date(value.getFullYear(), value.getMonth(), value.getDate()).getTime();
  return Math.round((midnight(new Date()) - midnight(date)) / 86_400_000);
};
const dayGroup = (seconds) => {
  const date = new Date(seconds * 1000);
  const days = daysAgo(date);
  if (days <= 0) return "Aujourd'hui";
  if (days === 1) return 'Hier';
  if (days < 7) return 'Cette semaine';
  const name = month.format(date);
  return name[0].toUpperCase() + name.slice(1);
};
const moment = (seconds) => {
  const date = new Date(seconds * 1000);
  const minutes = Math.floor((Date.now() - date.getTime()) / 60_000);
  if (minutes < 1) return "À l'instant";
  if (minutes < 60) return `Il y a ${minutes} min`;
  const days = daysAgo(date);
  if (days <= 0) return time.format(date);
  return days === 1 ? `Hier, ${time.format(date)}` : day.format(date);
};
const openLabel = (entry) => (entry.platform && entry.platform !== 'instagram' ? "Voir l'original" : KINDS[kindOf(entry)].open);
const themeTag = (entry) => entry.theme !== 'Autre' && entry.theme;

const thumbnail = (entry, iconSize = 16) => {
  if (!entry.has_thumbnail) return h('span', { class: 'thumb missing' }, icon(KINDS[kindOf(entry)].icon, iconSize));
  const image = h('img', { class: `thumb ${kindOf(entry)}`, alt: '', loading: 'lazy', decoding: 'async' });
  image.addEventListener('error', () => image.removeAttribute('src'));
  source.thumbnail(entry).then((url) => url && image.setAttribute('src', url));
  return image;
};

const entryLink = (entry) => `#/reel/${entry.id}`;
// Une relecture se suit dans sa fiche : elle n'ajoute rien à la bibliothèque.
const additions = () => source.state.sends.filter((send) => !send.is_reread);
const inProgress = () => additions().filter((send) => SEND_STATES[send.state]);
// Un lien illisible ne se relance pas : il ne reste pas « à revoir ».
const failed = () => additions().filter((send) => send.state === 'failed' && send.url);
const sendSummary = () =>
  [
    inProgress().length && `${inProgress().length} en cours`,
    failed().length && `${failed().length} à revoir`,
  ]
    .filter(Boolean)
    .join(', ');

const helpers = () => source.state.assistants.known.filter((assistant) => assistant.is_connected);
const liveSessions = () => source.state.assistants.sessions.filter(isLive);
const phones = () => source.state.setup?.devices ?? [];

const laptopStatus = () => {
  const { kind, online, revoked, heardAt, failure, receiving, entries } = source.state;
  if (kind === 'laptop') return online ? (failure ? 'Lecture impossible' : 'Tout est sur ce PC') : 'Mnésie est arrêtée';
  if (revoked) return `${DEVICE.This} n'est plus appairé`;
  if (receiving) return `Réception : ${plural(entries.length, 'fiche')}`;
  const heard = heardAt ? `Reçu du PC : ${moment(heardAt).toLowerCase()}` : 'Aucune nouvelle du PC';
  return online ? heard : `Hors ligne. ${heard}`;
};

// Ce que Mnésie prépare toute seule après l'installation, sans rien bloquer.
const modelNotice = () => {
  const model = source.state.setup?.model;
  if (!model || model.state === 'ready') return null;
  const [picture, text] =
    model.state === 'failed'
      ? [icon('clock'), `Les vidéos attendent leur transcription : ${model.message}. Mnésie réessaie toute seule.`]
      : [progress(model.percent / 100), `Mnésie télécharge de quoi transcrire les vidéos : ${model.percent} % de ${Math.round(model.total_bytes / 1e6)} Mo. Tu peux déjà t'en servir, leurs paroles arriveront ensuite.`];
  return h('p', { class: 'banner', role: 'status' }, picture, h('span', {}, text));
};

/* Actions rapides */

// Une action qui ne vaut pas pour un sujet n'est pas montrée. 
const linkOf = ({ entry }) => webLink(entry.url);
const ACTIONS = [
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
const actionsFor = (subject) =>
  ACTIONS.filter(({ fits }) => fits(subject)).map((action) => (action.id === 'pick' && ui.picked.has(subject.entry.id) ? { ...action, label: 'Ne plus choisir' } : action));

const subjectOf = (node) => {
  const id = node?.closest('[data-entry]')?.dataset.entry;
  const entry = id && source.state.entries.find((candidate) => candidate.id === id);
  return entry ? { entry } : null;
};
// Ce que vise une touche : la ligne choisie, sinon la fiche affichée.
const currentSubject = () => (viewing ? { entry: viewing } : (subjectOf(document.activeElement) ?? subjectOf(document.querySelector('.shell:not(.leaving) .card'))));

const itemClass = (entry) => `item ${ui.picked.has(entry.id) ? 'picked' : ''}`;
const roundButtons = (subject, ids) =>
  ids
    .map((id) => ACTIONS.find((action) => action.id === id))
    .filter(({ fits }) => fits(subject))
    .map(({ id, key, icon: picture, label }) => h('button', { class: 'round act', type: 'button', tabindex: -1, 'data-act': id, 'aria-label': label }, icon(picture, 14), tip(label, key)));
const moreButton = (props) => h('button', { class: 'round act', type: 'button', 'data-act': 'more', 'aria-label': 'Toutes les actions', 'aria-haspopup': 'menu', ...props }, icon('more', 14), tip('Toutes les actions'));
const quick = (subject, ids) =>
  h(
    'span',
    { class: 'quick only-pc' },
    roundButtons(subject, ids),
    moreButton({ tabindex: -1 }),
  );
const mainButton = () => h('button', { class: 'pill primary main', type: 'button', 'data-act': 'claude' }, icon('claude', 14), 'Copier pour Claude', keys('C'));

const noteOf = (entry) => drafts.get(entry.id) ?? entry.note;
const pickedEntries = () => [...ui.picked].map((id) => source.state.entries.find((entry) => entry.id === id)).filter(Boolean);

const pickBar = () => {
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
  for (const node of document.querySelectorAll('.item[data-entry]')) node.classList.toggle('picked', ui.picked.has(node.dataset.entry));
  const before = document.querySelector('.many');
  const known = new Set([...(before?.querySelectorAll('.pile > span') ?? [])].map((node) => node.dataset.id));
  const bar = pickBar();
  if (bar && before) {
    bar.classList.add('still');
    for (const node of bar.querySelectorAll('.pile > span')) node.classList.toggle('new', !known.has(node.dataset.id));
  }
  if (before && bar) before.replaceWith(bar);
  else if (bar) document.querySelector('.shell:not(.leaving) main')?.append(bar);
  else if (before) {
    before.classList.remove('many');
    before.classList.add('many-going');
    sink(before);
  }
  return bar;
};
const togglePick = (entry) => {
  const from = document.querySelector(`.item[data-entry="${CSS.escape(entry.id)}"] img.thumb`)?.getBoundingClientRect();
  const added = !ui.picked.delete(entry.id);
  if (added) ui.picked.add(entry.id);
  const first = !document.querySelector('.many');
  const bar = showPicks();
  if (!added || !from || !bar) return;
  // L'image rejoint la pile, mesurée à sa place définitive.
  bar.classList.add('still');
  const target = bar.querySelector(`[data-id="${CSS.escape(`pile-${entry.id}`)}"] img.thumb`);
  if (target) source.thumbnail(entry).then(() => {
    fly(from, target, document.body);
    if (first) bar.classList.remove('still');
  });
};
const clearPicks = () => {
  ui.picked.clear();
  showPicks();
};

const say = async (copying, text) => {
  // Android 13 montre lui-même ce qui vient d'être copié.
  if (!(await copying)) toast(text);
};
const visit = (address) => h('a', { href: address, target: '_blank', rel: 'noreferrer' }).click();
const writeNote = (entry) => {
  showCard(entry);
  document.getElementById('note')?.focus();
};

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
  if (failure) toast(`${copied} sans image : ${failure.message}`, { failed: true });
  else toast(count ? `${copied} avec ${plural(count, 'image')}` : `${copied} pour Claude`);
};

const choosePictures = async (entry, byKey) => {
  showCard(entry);
  // Une fiche tout juste montrée lit d'abord ses images.
  await attached(source, [entry]);
  /** @type {Element & { toggle?: (byKey: boolean) => void }} */ (document.querySelector('.shell:not(.leaving) .card .pack'))?.toggle?.(byKey);
};

const showCard = (entry) => {
  if (document.querySelector(`.shell:not(.leaving) .card[data-entry="${CSS.escape(entry.id)}"]`)) return;
  location.hash = entryLink(entry);
  showRoute();
};

const putBack = async (entry) => {
  try {
    await source.restore(entry);
    toast('Fiche remise');
  } catch (error) {
    toast(`Pas remise : ${error.message}`, { failed: true });
  }
};

const removeEntry = async (entry) => {
  try {
    await source.remove(entry);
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
 * @param {any} subject
 * @param {{ button?: HTMLElement, from?: Element, all?: boolean, byKey?: boolean }} [options]
 */
const act = async (id, subject, { button, from, all = false, byKey = false } = {}) => {
  const entries = all && ui.picked.size ? pickedEntries() : [subject?.entry].filter(Boolean);
  try {
    if (id === 'claude') {
      const noted = entries.map((entry) => ({ ...entry, note: noteOf(entry) }));
      const copied = entries.length > 1 ? `${entries.length} fiches copiées` : 'Fiche copiée';
      if (source.pictures) await copyPictured(noted, copied);
      else await say(copyText(brief(noted)), `${copied} pour Claude`);
    } else if (id === 'link') {
      const links = entries.length ? entries.map(({ url }) => webLink(url)).filter(Boolean) : [linkOf(subject)];
      await say(copyText(links.join('\n')), links.length > 1 ? `${links.length} liens copiés` : 'Lien copié');
    } else if (id === 'image') {
      const [entry] = entries;
      const shown = viewing && /** @type {HTMLImageElement | HTMLVideoElement} */ (document.querySelector('.viewer :is(video, img)'));
      const original = source.media(entry).find(({ mime }) => mime.startsWith('image/'))?.url;
      await copyImage(shown ? (shown.tagName === 'VIDEO' ? shown : shown.src) : (original ?? (await source.thumbnail(entry))));
      toast('Image copiée', { image: await source.thumbnail(entry), from });
    } else if (id === 'open') visit(linkOf(subject));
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

const menuItems = (subject, node) =>
  actionsFor(subject).map((action) => ({ label: action.label, picture: action.icon, key: action.key, run: () => act(action.id, subject, { from: node?.querySelector('img.thumb') }) }));
const showSheet = (subject) =>
  openSheet(
    actionsFor(subject)
      .filter(({ id }) => BY_TOUCH.includes(id))
      .map((action) => ({ label: action.label, picture: action.icon, main: action.id === 'claude', run: () => act(action.id, subject) })),
    [thumbnail(subject.entry), h('strong', {}, subject.entry.title)],
  );

/* Navigation */

// Filtre ou trie la liste affichée, qui repart du haut.
const refine = (change) => {
  const move = wantsMotion() ? rearrange() : null;
  Object.assign(ui, change);
  // Une fiche que le filtre écarte laisse sa place : la liste et la fiche parlent de la même chose.
  const { name, id } = route();
  if (name === 'reel' && !change.view && !visibleEntries().some((entry) => entry.id === id)) history.replaceState(null, '', '#/bibliotheque');
  render();
  for (const node of document.querySelectorAll('[data-scroll="list"]')) node.scrollTop = 0;
  if (change.view) document.querySelector('.item > [aria-current]')?.scrollIntoView({ block: 'nearest' });
  showPressedChip(move ? 'smooth' : 'auto');
  move?.(() => pending && !isBusy() && render());
};

// Sur le PC, une fiche ouverte reste à côté de la liste.
const isInLibrary = () => route().name === 'bibliotheque' || (!compact.matches && route().name === 'reel');
const showTheme = (theme) => {
  const change = { theme: ui.theme === theme ? null : theme };
  if (isInLibrary()) refine(change);
  else {
    Object.assign(ui, change);
    location.hash = '#/bibliotheque';
  }
};

const showAll = (event) => {
  const change = { theme: null, filter: null, adder: null };
  if (!isInLibrary()) {
    Object.assign(ui, change);
    return;
  }
  event.preventDefault();
  if (ui.theme || ui.filter || ui.adder) refine(change);
};

const knownThemes = () => Object.keys(VIEWS).filter((theme) => source.state.entries.some((entry) => entry.theme === theme));

// La fenêtre de l'app reçoit Ctrl N, qu'un navigateur garde pour lui.
const inWindow = () => 'window' in document.documentElement.dataset;

const side = (screen) => {
  const themes = knownThemes();
  const working = inProgress().length;
  return h(
    'nav',
    { class: 'side', 'aria-label': 'Navigation' },
    h('div', { class: 'brand' }, h('img', { src: '/icons/mnesie.svg', alt: '' }), h('span', { class: 'grow' }, 'Mnésie')),
    h('button', { class: 'nav', type: 'button', onclick: openFinder }, icon('search'), h('span', { class: 'grow' }, 'Rechercher'), keys('Ctrl K')),
    h(
      'button',
      { class: 'nav adds', type: 'button', onclick: () => showAdder({ typing: true }) },
      working ? progress(Math.max(...inProgress().map(({ state }) => SEND_STATES[state][1]))) : icon('plus'),
      h('span', { class: 'grow' }, 'Ajouter un lien', sendSummary() && h('span', { class: 'sr' }, `, ${sendSummary()}`)),
      failed().length > 0 && h('i', { class: 'dot', title: `${failed().length} à revoir` }),
      keys(inWindow() ? 'Ctrl N' : 'A'),
    ),
    h(
      'a',
      { class: 'nav first', href: '#/bibliotheque', 'aria-current': ['bibliotheque', 'reel'].includes(screen) && !ui.theme && 'page', onclick: showAll, 'data-id': 'library' },
      icon('library'),
      h('span', { class: 'grow' }, 'Bibliothèque'),
      source.state.entries.length > 0 && h('small', {}, source.state.entries.length),
    ),
    source.state.assistants.sessions.length + helpers().length > 0 &&
      h('a', { class: 'nav', href: '#/sessions', 'aria-current': screen === 'sessions' && 'page', 'data-id': 'sessions' }, icon('assistant'), h('span', { class: 'grow' }, 'Sessions'), liveSessions().length > 0 && h('i', { class: 'live', title: `${liveSessions().length} en cours` })),
    themes.length > 0 && h('h2', {}, 'Vues'),
    themes.map((theme) =>
      h('button', { class: 'nav', type: 'button', 'data-id': `theme-${theme}`, 'aria-pressed': String(ui.theme === theme), onclick: () => showTheme(theme) }, icon('filter'), VIEWS[theme]),
    ),
    h(
      'div',
      { class: 'side-end' },
      source.state.setup && !phones().length && screen !== 'parametres' && h('a', { class: 'nav', href: '#/parametres/appareils' }, icon('phone'), 'Relier un appareil'),
      h('a', { class: 'nav', href: '#/parametres', 'aria-current': screen === 'parametres' && 'page', 'data-id': 'settings' }, icon('settings'), 'Paramètres'),
    ),
    h('div', { class: 'status', role: 'status' }, icon('laptop'), h('span', {}, laptopStatus())),
  );
};

// Le téléphone n'a qu'un écran : la recherche et l'ajout flottent en bas, sous le pouce.
const dock = () =>
  h(
    'div',
    { class: 'dock' },
    h('a', { class: 'find', href: '#/recherche', onclick: (event) => (event.preventDefault(), openFinder()) }, icon('search', 19), 'Décris ce dont tu te souviens'),
    h('button', { class: 'plus', type: 'button', 'aria-label': 'Ajouter un lien', onclick: () => showAdder({ typing: true }) }, icon('plus', 20)),
  );

const panel = (title, actions, ...content) =>
  h('div', { class: 'panel' }, h('header', { class: 'head' }, h('h1', {}, title), actions), content);

const empty = (title, text, action) => h('div', { class: 'empty' }, h('h2', {}, title), text && h('p', {}, text), action);

const emptyLibrary = () => {
  const { failure, kind } = source.state;
  if (failure) return empty('La bibliothèque ne se lit pas', failure);
  if (!source.state.loaded) return empty(LOADING);
  if (kind === 'laptop') {
    return empty('Rien pour le moment', 'Colle un premier lien, Mnésie en fera une fiche.', h('button', { class: 'pill primary', type: 'button', onclick: () => showAdder({ typing: true }) }, 'Ajouter un lien'));
  }
  if (source.state.receiving) return empty('Réception en cours', 'Les fiches arrivent de ton PC.');
  return empty(
    source.state.heardAt ? 'Rien pour le moment' : 'En attente de ton PC',
    'Les fiches arrivent dès que ton PC est allumé et connecté.',
    h('button', { class: 'pill', type: 'button', onclick: () => source.resync() }, 'Redemander la bibliothèque'),
  );
};

// Un champ et son bouton, d'un seul tenant.
const entryBar = ({ id, label, placeholder, picture, action, value = '', onsubmit, oninput }) => {
  const button = h('button', { class: 'pill primary', type: 'submit', disabled: !value }, action);
  const input = h('input', {
    id,
    type: 'text',
    inputmode: 'url',
    autocomplete: 'off',
    autocapitalize: 'off',
    spellcheck: 'false',
    placeholder,
    value,
    'data-id': id,
    oninput: () => {
      button.disabled = !input.value.trim();
      oninput?.(input.value);
    },
  });
  const submit = async (event) => {
    event.preventDefault();
    button.disabled = true;
    await onsubmit(input);
    button.disabled = !input.value.trim();
  };
  return h('form', { class: 'bar', novalidate: true, onsubmit: submit }, icon(picture, 17), h('label', { class: 'sr', for: id }, label), input, button);
};

// Des puces sur une seule ligne, qui défile. Un fondu et, à la souris, une flèche montrent la suite.
const strip = (name, attributes, chips) => {
  const row = h('div', { class: 'chips', 'data-strip': name, ...attributes }, chips);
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
    const next = { ArrowLeft: 'previousElementSibling', ArrowRight: 'nextElementSibling' }[event.key];
    const chip = next && document.activeElement[next];
    if (!chip?.matches('button')) return;
    event.preventDefault();
    chip.focus();
  });
  const resized = new ResizeObserver(mark);
  [row, ...row.children].forEach((node) => resized.observe(node));
  return frame;
};

const showPressedChip = (behavior, within = document) => {
  for (const row of within.querySelectorAll('.shell:not(.leaving) [data-strip]')) {
    const chip = /** @type {HTMLElement} */ (row.querySelector('[aria-pressed="true"]'));
    if (chip) row.scrollTo({ left: chip.offsetLeft - (row.clientWidth - chip.offsetWidth) / 2, behavior });
  }
};

/* Bibliothèque */

const capital = (text) => text[0].toUpperCase() + text.slice(1);
const byAdder = () => `ajouté par ${ui.adder.toLowerCase()}`;
const isByChosen = (entry) => !ui.adder || ADDERS[ui.adder](entry);
// Sans rien d'un assistant, il n'y a rien à trier.
const offersAdders = () => Boolean(ui.adder) || source.state.entries.some(ADDERS['Un assistant']);

const visibleEntries = () =>
  source.state.entries.filter(
    (entry) => (!ui.theme || entry.theme === ui.theme) && (!ui.filter || FILTERS[ui.filter](entry)) && isByChosen(entry),
  );

const row = (entry, current) =>
  h(
    'div',
    { class: itemClass(entry), 'data-entry': entry.id, 'data-move': entry.id },
    h(
      'a',
      { class: 'row', href: entryLink(entry), 'aria-current': entry.id === current && 'true', 'data-id': entry.id, draggable: 'false' },
      thumbnail(entry),
      h(
        'span',
        { class: 'grow' },
        h('strong', {}, entry.title),
        h('span', { class: 'meta only-pc' }, author(entry)),
        h('span', { class: 'meta only-phone' }, joined(themeTag(entry), kindOf(entry) === 'reel' ? length(entry.duration_secs) : author(entry), day.format(entry.added_at * 1000))),
      ),
      themeTag(entry) && h('span', { class: 'tag' }, entry.theme),
      h('time', {}, length(entry.duration_secs)),
    ),
    quick({ entry }, ['claude', 'image', 'link']),
  );

const tile = (entry, current) =>
  h(
    'div',
    { class: itemClass(entry), 'data-entry': entry.id, 'data-move': `tile-${entry.id}` },
    h(
      'a',
      { class: 'tile', href: entryLink(entry), 'aria-current': entry.id === current && 'true', 'data-id': entry.id, draggable: 'false' },
      thumbnail(entry, 24),
      h('span', {}, h('strong', {}, entry.title), h('span', { class: 'meta' }, entry.visual ?? entry.summary ?? '')),
    ),
    quick({ entry }, ['image', 'claude']),
  );

const usefulFilters = () => Object.keys(FILTERS).filter((name) => ui.filter === name || source.state.entries.some(FILTERS[name]));

// Sur le PC, les filtres sont la ligne du haut.
const kinds = () => {
  const kind = (name) =>
    h('button', { class: 'kind', type: 'button', 'data-id': `kind-${name}`, 'aria-pressed': String(ui.filter === name), onclick: () => ui.filter !== name && refine({ filter: name }) }, name ?? 'Tout');
  return strip('kinds', { role: 'group', 'aria-label': 'Filtrer' }, [kind(null), usefulFilters().map(kind)]);
};

const option = (label, isChosen, change) =>
  h('button', { class: 'nav', type: 'button', 'aria-pressed': String(isChosen), onclick: () => refine(change) }, icon('check'), label);

// Sur le PC, à côté des filtres : les deux choix s'ajoutent.
const adderMenu = () =>
  offersAdders() &&
  h(
    'details',
    { class: 'menu adders' },
    h('summary', { class: `pill ${ui.adder ? 'on' : ''}` }, ui.adder ? capital(byAdder()) : 'Ajouté par', icon('down', 12)),
    h('div', {}, option('Tous', !ui.adder, { adder: null }), Object.keys(ADDERS).map((name) => option(name, ui.adder === name, { adder: name }))),
  );

const filterMenu = () => {
  const chosen = [ui.filter, ui.adder && byAdder()].filter(Boolean).join(', ');
  return h(
    'details',
    { class: 'menu' },
    h('summary', { class: `round ${chosen ? 'on' : ''}`, 'aria-label': chosen ? `Filtrer : ${chosen}` : 'Filtrer' }, icon('filter')),
    h(
      'div',
      {},
      option('Tout', !chosen, { filter: null, adder: null }),
      usefulFilters().map((name) => option(name, ui.filter === name, { filter: ui.filter === name ? null : name })),
      offersAdders() && h('div', { role: 'group', 'aria-label': 'Ajouté par' }, h('h2', { 'aria-hidden': 'true' }, 'Ajouté par'), Object.keys(ADDERS).map((name) => option(name, ui.adder === name, { adder: ui.adder === name ? null : name }))),
    ),
  );
};

const themeChips = () => {
  const themes = knownThemes();
  if (!themes.length && !ui.theme) return null;
  const chip = (theme, label) =>
    h('button', { class: 'chip', type: 'button', 'data-id': label, 'aria-pressed': String(ui.theme === theme), onclick: () => refine({ theme }) }, label);
  return h('div', { class: 'themes' }, strip('themes', { role: 'group', 'aria-label': 'Thème' }, [chip(null, 'Tout'), themes.map((theme) => chip(theme, VIEWS[theme]))]));
};

const showView = (view) => {
  if (ui.view === view) return;
  saveView(view);
  // La première fiche s'affiche sans être choisie. La grille la perdrait.
  const card = document.querySelector('.split > .card');
  if (card && !compact.matches && route().name !== 'reel') history.replaceState(null, '', entryLink({ id: card.dataset.entry }));
  refine({ view });
};
const viewSwitch = () => {
  const [other, label] = ui.view === 'grid' ? ['list', 'Afficher en liste'] : ['grid', 'Afficher en grille'];
  // WebKitGTK garde l'infobulle d'avant le clic tant que la souris ne bouge pas : elle vaut pour les deux.
  return h('button', { class: 'round', type: 'button', 'data-id': 'view', 'aria-label': label, title: 'Liste ou grille', onclick: () => showView(other) }, icon(other));
};

// Dans l'en-tête plutôt que dans la fiche, pour que le titre garde sa largeur de la vue en liste.
const closeCard = () => h('a', { class: 'round shut', href: '#/bibliotheque', 'aria-label': 'Fermer la fiche', title: 'Fermer la fiche (Échap)', onclick: (event) => (event.preventDefault(), goBack('#/bibliotheque')) }, icon('fold'));

// Une fenêtre étroite du PC n'a pas la colonne de gauche.
const settingsLink = () => h('a', { class: 'round', href: '#/parametres', 'aria-label': 'Paramètres' }, icon('settings'));

const library = (selected) => {
  const entries = visibleEntries();
  const isGrid = ui.view === 'grid';
  const chosen = entries.find(({ id }) => id === selected) ?? source.state.entries.find(({ id }) => id === selected);
  // La grille prend toute la place tant qu'aucune fiche n'est ouverte.
  const opened = compact.matches ? null : (chosen ?? (isGrid ? null : entries[0]));
  const summary = sendSummary();
  const { unreadable } = source.state;
  const rows = () =>
    [...Map.groupBy(entries, (entry) => dayGroup(entry.added_at))].map(([name, group]) => [h('h2', { class: 'day', 'data-move': name }, name), group.map((entry) => row(entry, opened?.id))]);
  const list = h(
    'section',
    { class: 'scroll list', 'aria-label': 'Fiches', 'data-scroll': 'list' },
    source.state.kind === 'phone' && h('p', { class: 'synced only-phone', role: 'status' }, laptopStatus()),
    source.state.revoked && h('a', { class: 'banner', href: '#/appairer' }, `Relier de nouveau ${DEVICE.this}`),
    modelNotice(),
    aiInvitation(source, knownAi(), render),
    source.state.setup && !phones().length && h('a', { class: 'banner only-phone', href: '#/parametres/appareils' }, icon('phone'), h('span', {}, 'Relier un appareil')),
    unreadable > 0 && h('p', { class: 'banner' }, h('span', { class: 'notice' }, `${plural(unreadable, 'message')} du PC illisible ici. Relie de nouveau ${DEVICE.this}.`)),
    summary && h('button', { class: 'banner only-phone', type: 'button', onclick: () => showAdder() }, inProgress().length ? progress(0.6) : h('i', { class: 'dot' }), h('span', { class: 'grow' }, summary), icon('forward', 13)),
    isGrid ? entries.length > 0 && h('div', { class: 'tiles' }, entries.map((entry) => tile(entry, opened?.id))) : rows(),
    !source.state.entries.length && emptyLibrary(),
    source.state.entries.length > 0 && !entries.length && empty('Rien ici', 'Aucune fiche ne correspond à ces filtres.'),
  );
  const content = opened ? h('div', { class: 'split' }, list, card(opened)) : list;
  const hasEntries = source.state.entries.length > 0;
  if (compact.matches) return panel('Bibliothèque', [hasEntries && [viewSwitch(), filterMenu()], settingsLink()], themeChips(), content);
  const title = ui.theme ? VIEWS[ui.theme] : 'Bibliothèque';
  if (!hasEntries) return panel(title, null, content);
  return h('div', { class: 'panel' }, h('header', { class: 'head line' }, h('h1', { class: 'sr' }, title), kinds(), adderMenu(), opened && isGrid && closeCard(), viewSwitch()), content);
};

/* Fiche */

const block = (title, ...content) => h('section', { class: 'block' }, h('h3', {}, title), content);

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

/** Un texte souvent faux, replié avec un avertissement. */
const folded = (title, warning, text) =>
  text && h('section', { class: 'block' }, h('details', { class: 'read' }, h('summary', {}, icon('down', 12), title), h('p', { class: 'from' }, warning), h('p', { class: 'said' }, text)));

const transcript = (entry) => {
  const [title, warning] = noise(entry) ?? [];
  return title ? folded(title, warning, entry.transcript) : longText(transcriptTitle(entry), entry.transcript);
};

const screenText = (entry) =>
  // La partie détaillée a déjà une meilleure lecture des mêmes images.
  !entry.detail?.screens.length &&
  folded(ORIGINS.screen, 'Lecture automatique, souvent fausse. Elle sert surtout à la recherche.', entry.statements.filter(({ origin }) => origin === 'screen').map(({ text }) => text).join('\n\n'));

const saveNote = async (id) => {
  const note = drafts.get(id);
  await source.annotate({ id }, { note });
  if (drafts.get(id) === note) drafts.delete(id);
};

const saveNotes = () => Promise.allSettled([...drafts.keys()].map(saveNote));

// Une note en cours de frappe part avant que la page s'efface. La fenêtre du PC attend `saveNotes`.
const keepNotes = () => {
  globalThis.saveNotes = saveNotes;
  const keep = () => {
    saveNotes();
    keepShare();
  };
  window.addEventListener('pagehide', keep);
  document.addEventListener('visibilitychange', () => document.hidden && keep());
};

// Ce que la personne a dit, avant le nettoyage de sa note.
const dictated = (entry) => {
  const { state, original } = entry.dictation ?? {};
  if (state === 'waiting') return h('p', { class: 'muted' }, 'Ta dictée sera nettoyée par ton PC.');
  if (state !== 'tidied' || original === entry.note) return null;
  const restore = async () => {
    button.disabled = true;
    // Ouvert, ce bloc retiendrait la mise à jour de la fiche.
    button.closest('details').open = false;
    try {
      drafts.delete(entry.id);
      await source.annotate(entry, { note: original });
      toast('Ton texte est remis');
    } catch (error) {
      button.disabled = false;
      toast(`Pas remis : ${error.message}`, { failed: true });
    }
  };
  const button = h('button', { class: 'pill', type: 'button', onclick: restore }, 'Remettre ce texte');
  return h('details', { class: 'dictated' }, h('summary', {}, 'Nettoyée. Voir ma dictée'), h('p', {}, original), button);
};

const noteField = (entry) => {
  const saved = h('span', { class: 'saved', role: 'status' });
  const field = h('textarea', {
    class: 'field',
    id: 'note',
    rows: 2,
    maxlength: 2000,
    placeholder: 'Pourquoi tu le gardes ?',
    value: drafts.get(entry.id) ?? entry.note ?? '',
  });
  let timer;
  const save = async () => {
    clearTimeout(timer);
    if (!drafts.has(entry.id)) return;
    try {
      await saveNote(entry.id);
      saved.textContent = 'Enregistré';
    } catch (error) {
      saved.textContent = `Pas enregistré : ${error.message}`;
    }
  };
  field.addEventListener('input', () => {
    drafts.set(entry.id, field.value);
    saved.textContent = '';
    clearTimeout(timer);
    timer = setTimeout(save, 800);
  });
  field.addEventListener('blur', save);
  return h('section', { class: 'block' }, h('label', { for: 'note' }, 'Ma note'), field, dictated(entry), saved);
};

const themeField = (entry) => {
  const select = h(
    'select',
    { class: 'theme', 'aria-label': 'Thème', onchange: () => source.annotate(entry, { theme: select.value }) },
    // Un PC plus récent peut donner un thème que cette app ne connaît pas encore.
    [...new Set([...source.state.themes, entry.theme])].map((theme) => h('option', { value: theme, selected: theme === entry.theme }, theme)),
  );
  return select;
};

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

/* Profil : ses derniers posts, à garder un par un */

const POST_KINDS = { reel: 'Reel', carousel: 'Carrousel', image: 'Photo' };

const keepButton = (post) => {
  const send = source.state.sends.find(({ entry_id: id }) => id === post.id);
  if (SEND_STATES[send?.state]) return h('span', { class: 'pill', role: 'status' }, progress(SEND_STATES[send.state][1]), 'En cours');
  const again = send?.state === 'failed';
  const button = h(
    'button',
    {
      class: 'pill',
      type: 'button',
      'data-id': `keep-${post.id}`,
      onclick: async () => {
        button.disabled = true;
        try {
          await (again ? source.retry(send) : source.send(post.url));
          toast('Post envoyé, sa fiche arrive');
        } catch (error) {
          button.disabled = false;
          toast(`Pas envoyé : ${error.message}`, { failed: true });
        }
      },
    },
    icon(again ? 'retry' : 'plus', 13),
    again ? 'Relancer' : 'Garder',
  );
  return button;
};

const postTile = (profile, post) => {
  const kept = source.state.entries.find(({ id }) => id === post.id);
  const name = postName(post) ?? `${POST_KINDS[post.kind] ?? 'Post'} sans légende`;
  const picture = post.cover ? h('img', { class: 'thumb', alt: '', loading: 'lazy', decoding: 'async' }) : h('span', { class: 'thumb missing' }, icon('image', 20));
  if (post.cover) source.cover(profile, post).then((url) => url && picture.setAttribute('src', url));
  return h(
    'li',
    {},
    h(
      'a',
      { href: webLink(post.url), target: '_blank', rel: 'noreferrer', title: name },
      picture,
      post.kind === 'reel' && h('span', { class: 'play' }, icon('play', 12)),
      h('span', { class: 'said' }, name),
      h('span', { class: 'meta' }, joined(POST_KINDS[post.kind], post.published_at && day.format(post.published_at * 1000))),
    ),
    kept ? h('a', { class: 'pill on', href: entryLink(kept) }, icon('check', 13), 'Gardé') : keepButton(post),
  );
};

const samePerson = (left, right) => left.handle && left.handle.replace(/^@/, '').toLowerCase() === right.handle?.replace(/^@/, '').toLowerCase();

const profilePosts = (profile) => {
  if (kindOf(profile) !== 'profile') return null;
  const shown = new Set(profile.posts.map(({ id }) => id));
  const others = source.state.entries.filter((entry) => entry.platform === 'instagram' && kindOf(entry) === 'reel' && samePerson(entry, profile) && !shown.has(entry.id));
  return [
    profile.posts.length > 0 && block(`Derniers posts au ${day.format(profile.captured_at * 1000)}`, h('ul', { class: 'posts' }, profile.posts.map((post) => postTile(profile, post)))),
    others.length > 0 &&
      block('Ses autres posts dans ta bibliothèque', h('ul', { class: 'kept' }, others.map((entry) => h('li', {}, h('a', { href: entryLink(entry) }, thumbnail(entry), h('span', {}, entry.title)))))),
  ];
};

// Sous un post, le nom du compte mène à son profil s'il est gardé.
const byline = (entry) => {
  const profile = kindOf(entry) === 'reel' && entry.platform === 'instagram' && source.state.entries.find((other) => kindOf(other) === 'profile' && samePerson(entry, other));
  return h('p', { class: 'muted' }, profile ? h('a', { class: 'by', href: entryLink(profile) }, author(entry)) : author(entry), entry.duration_secs && ` · ${length(entry.duration_secs)}`, addedBy(entry) && ` · ${addedBy(entry)}`);
};

const card = (entry) => {
  const link = webLink(entry.url);
  const names = headings(entry);
  const doing = h('div', { class: 'doing only-pc' }, mainButton(), moreButton());
  const images = pack(source, entry, doing, () => pending && !isBusy() && render());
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

const detail = (id) => {
  const entry = source.state.entries.find((candidate) => candidate.id === id);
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

const view = (entry, media) => {
  let position = 0;
  const stage = h('div', {});
  const show = (step) => {
    position = (position + step + media.length) % media.length;
    const { mime, url } = media[position];
    stage.replaceChildren(
      mime.startsWith('video/')
        ? // Le format d'un reel, le temps de connaître celui de la vidéo : l'image ne saute pas.
          h('video', { src: url, controls: true, autoplay: true, playsinline: true, onloadedmetadata: (event) => event.target.classList.add('ready') })
        : h('img', { src: url, alt: `${entry.title}, média ${position + 1} sur ${media.length}` }),
    );
  };
  const step = (label, picture, name, by) =>
    media.length > 1 && h('button', { class: `round step ${name}`, type: 'button', 'aria-label': label, onclick: () => show(by) }, icon(picture));
  const dialog = h(
    'dialog',
    { class: 'viewer', 'aria-label': entry.title },
    stage,
    step('Média précédent', 'back', 'previous', -1),
    step('Média suivant', 'forward', 'next', 1),
    source.state.kind === 'laptop' && h('button', { class: 'round grab', type: 'button', 'data-act': 'image', 'aria-label': "Copier l'image" }, icon('image'), tip("Copier l'image", 'I')),
    h('button', { class: 'round', type: 'button', 'aria-label': 'Fermer', onclick: () => dialog.close() }, icon('cross')),
  );
  dialog.addEventListener('click', (event) => event.target === dialog && dialog.close());
  dialog.addEventListener('keydown', (event) => {
    if (event.target.tagName === 'VIDEO') return;
    if (event.key === 'ArrowLeft') show(-1);
    if (event.key === 'ArrowRight') show(1);
  });
  const cover = /** @type {HTMLImageElement} */ (document.querySelector(`.shell:not(.leaving) [data-entry="${CSS.escape(entry.id)}"] .cover img.thumb`));
  dialog.addEventListener('close', () => {
    viewing = null;
    dialog.querySelector('video')?.pause();
    shrink(dialog, cover);
  });
  viewing = entry;
  document.body.append(dialog);
  show(0);
  dialog.showModal();
  const image = stage.querySelector('img');
  if (image) {
    // Sa taille n'est connue qu'une fois lue.
    dialog.style.opacity = 0;
    image.decode().catch(() => {}).then(() => {
      dialog.style.opacity = '';
      if (dialog.open) enlarge(dialog, cover);
    });
  } else {
    const video = stage.querySelector('video');
    if (cover?.src) video.poster = cover.src;
    enlarge(dialog, cover);
  }
};

/* Recherche */

const MAX_FOUND = 20;
const MAX_LATEST = 8;
// La recherche garde le choix fait dans la bibliothèque, et le montre pour qu'on puisse le retirer.
const found = (query) => search(currentIndex(), query, MAX_FOUND, isByChosen);
const latest = () => source.state.entries.filter(isByChosen).slice(0, MAX_LATEST);
const adderChip = (removed) => {
  if (!ui.adder) return null;
  const label = capital(byAdder());
  const chip = h('button', { class: 'pill on only-added', type: 'button', 'aria-label': `Retirer le filtre : ${label}`, onclick: () => ((ui.adder = null), chip.remove(), removed()) }, label, icon('cross', 12));
  return chip;
};

const currentIndex = () => {
  if (indexed !== source.state.entries) {
    indexed = source.state.entries;
    index = buildIndex(indexed);
  }
  return index;
};

const suggestions = () => {
  const counts = new Map();
  for (const entry of source.state.entries) {
    for (const term of new Set(entry.search_terms.map((value) => value.toLowerCase()))) {
      if (term.includes(' ') && term.length < 28) counts.set(term, (counts.get(term) ?? 0) + 1);
    }
  }
  return [...counts].sort((left, right) => right[1] - left[1]).slice(0, 4).map(([term]) => term);
};

// Android n'ouvre pas le clavier quand la page choisit elle-même le champ. La seconde
// demande sert si le champ n'était pas encore prêt à la première.
const startTyping = (input) => {
  input.focus({ preventScroll: true });
  input.select();
  if (!android) return;
  android.showKeyboard();
  setTimeout(() => document.activeElement === input && android.showKeyboard(), 120);
};

const closeFinder = (event) => {
  if (!openedFromHome) return;
  event.preventDefault();
  history.back();
};

const finder = () => {
  const results = h('div', { class: 'results' });
  const count = h('p', { class: 'sr', role: 'status' });
  const show = () => {
    const asked = ui.query.trim();
    const shown = asked ? found(asked) : latest().map((entry) => ({ entry }));
    count.textContent = asked ? plural(shown.length, 'résultat') : '';
    tries.hidden = Boolean(asked);
    results.replaceChildren(
      ...(!asked && shown.length ? [h('h2', {}, 'Dernières fiches')] : []),
      ...shown.map(({ entry, match, why }) =>
        h(
          'a',
          { class: 'result', href: entryLink(entry), 'data-entry': entry.id, draggable: 'false' },
          thumbnail(entry),
          h(
            'span',
            {},
            h('strong', {}, entry.title),
            match && h('span', { class: 'extract' }, marked(excerpt(match.text, ui.query), ui.query)),
            h('span', { class: match ? 'why' : 'meta' }, match ? reason({ match, why }) : joined(themeTag(entry), length(entry.duration_secs) || author(entry), day.format(entry.added_at * 1000))),
          ),
        ),
      ),
    );
    if (!ui.query.trim() && source.state.loaded && !source.state.entries.length) results.append(h('p', {}, "Rien à chercher pour l'instant : aucune fiche n'est arrivée ici."));
    else if (ui.query.trim() && !source.state.loaded) results.append(h('p', {}, LOADING));
    else if (ui.query.trim() && !shown.length) {
      results.append(h('p', {}, "Rien trouvé. Essaie un détail vu à l'écran, un mot lu ou entendu."));
    }
  };
  const input = h('input', {
    id: 'query',
    type: 'search',
    autocomplete: 'off',
    enterkeyhint: 'search',
    placeholder: 'Décris ce dont tu te souviens',
    value: ui.query,
    oninput: () => {
      ui.query = input.value;
      show();
    },
    onkeydown: (event) => {
      if (event.key === 'Enter') input.blur();
    },
  });
  const terms = suggestions();
  const tries = h(
    'div',
    { class: 'suggested' },
    terms.length > 0 &&
      strip(
        'suggestions',
        {},
        terms.map((term) =>
          h(
            'button',
            {
              class: 'pill',
              type: 'button',
              onclick: () => {
                ui.query = term;
                input.value = term;
                show();
              },
            },
            term,
          ),
        ),
      ),
  );
  show();
  refreshResults = show;
  // Le champ reste en bas, à sa place dans la bibliothèque, et toujours au-dessus du clavier.
  return h(
    'div',
    { class: 'panel finding' },
    h('div', { class: 'scroll', 'data-scroll': 'search' }, count, adderChip(() => (show(), input.focus({ preventScroll: true }))), results),
    tries,
    h('div', { class: 'ask' }, icon('search', 19), h('label', { class: 'sr', for: 'query' }, 'Rechercher dans Mnésie'), input, h('a', { class: 'close', href: '#/bibliotheque', 'aria-label': 'Fermer', onclick: closeFinder }, icon('cross', 18))),
  );
};

/* Recherche du PC */

const seekTools = () => ({
  find: found,
  latest,
  chip: () =>
    adderChip(() => {
      // Ailleurs que dans la bibliothèque, rien ne change dessous : un formulaire garde son texte.
      if (isInLibrary()) render();
      seeking?.begin();
      seeking?.refresh();
    }),
  suggestions: () => suggestions().slice(0, 3),
  loading: () => (source.state.loaded ? null : LOADING),
  empty: () => "Rien à chercher pour l'instant : aucune fiche n'est arrivée ici.",
  thumbnail,
  noteOf,
  // Les images se choisissent dans la fiche. Une action sans touche se fait aussi là-bas.
  actions: (entry) => actionsFor({ entry }).filter(({ id, key }) => key && id !== 'pictures'),
  picks: () => pickedEntries().length,
  isPicked: (entry) => ui.picked.has(entry.id),
});

const openFinder = () => {
  adding?.close();
  if (compact.matches) {
    location.hash = '#/recherche';
    showRoute();
    return;
  }
  if (seeking) return;
  /** @type {HTMLDialogElement} */ (document.querySelector('.viewer[open]'))?.close();
  const closed = (query) => {
    ui.query = query;
    seeking = null;
  };
  const open = async (entry, preview) => {
    const start = preview.querySelector('.picture img')?.getBoundingClientRect();
    seeking?.close();
    location.hash = entryLink(entry);
    showRoute();
    // L'image de l'aperçu rejoint la fiche, une fois son adresse connue.
    await source.thumbnail(entry);
    const cover = document.querySelector('.card .cover img.thumb');
    if (start && cover) fly(start, cover);
  };
  const run = (id, entry, options) => {
    if (id === 'note') seeking?.close(true);
    return act(id, { entry }, { ...options, all: true });
  };
  seeking = openSeek({ ...seekTools(), open, run }, ui.query, closed);
};

// La recherche seule, dans la petite fenêtre qu'un raccourci du bureau ouvre. Sans cette
// fenêtre, dans un navigateur, elle reste une page.
const smallWindow = () => globalThis.webkit?.messageHandlers?.mnesie;
const aloneFinder = () => {
  const goTo = (address) => (smallWindow() ? smallWindow().postMessage(address) : (location.hash = address));
  const leave = () => {
    ui.picked.clear();
    // Sans adresse à montrer, la fenêtre s'efface.
    smallWindow()?.postMessage('');
  };
  const run = (id, entry, options) => (id === 'note' ? goTo(`#/noter/${entry.id}`) : act(id, { entry }, { ...options, all: true }));
  seeking = seekBox({ ...seekTools(), open: (entry) => goTo(entryLink(entry)), run, leave }, { query: ui.query, alone: true });
  return seeking.box;
};

/* Envois */

const entryOf = (send) =>
  source.state.entries.find((entry) => entry.id === send.entry_id || (send.capture_id && entry.capture_id === send.capture_id));

// Ce que les Envois ne disent pas d'un dépôt : fichiers refusés, déjà présents, ou en cours
// de copie. Ces lignes partent avec la fenêtre.
let aside = [];

const refusedFile = (name, message) => ({ id: crypto.randomUUID(), title: name, state: 'failed', error: { message } });

const dropFiles = async (files) => {
  const messages = files.map(refusal);
  const ranks = messages.flatMap((message, rank) => (message ? [] : [rank]));
  const copying = ranks.map((rank) => ({ id: crypto.randomUUID(), title: files[rank].name, state: 'queued' }));
  aside = [...copying, ...files.flatMap(({ name }, rank) => (messages[rank] ? [refusedFile(name, messages[rank])] : [])), ...aside];
  const show = () => (adding ? adding.refresh() : showAdder());
  show();
  if (!ranks.length) return;
  let news;
  try {
    const answers = await source.sendFiles(ranks);
    aside = aside.filter((send) => !copying.includes(send));
    // La fiche d'un fichier déjà présent doit être lue avant d'y mener.
    await source.reload();
    news = answers.flatMap(({ name, state, entry_id: id, reason }) => {
      if (state === 'refused') return [refusedFile(name, reason)];
      return state === 'known' && entryOf({ entry_id: id }) ? [{ id: `known-${id}`, state, entry_id: id }] : [];
    });
  } catch (error) {
    aside = aside.filter((send) => !copying.includes(send));
    news = copying.map(({ title }) => refusedFile(title, error.message));
  }
  const ids = new Set(news.map(({ id }) => id));
  aside = [...new Map(news.map((send) => [send.id, send])).values(), ...aside.filter(({ id }) => !ids.has(id))];
  // Refermée pendant la copie, la fenêtre ne revient que pour ce qui n'est pas ajouté.
  if (adding || news.length) show();
};

const REREAD_HINT = "Si elle a changé, l'ancienne version reste dans la fiche.";

const sendLink = async (link) => {
  const known = await source.send(link);
  // Le téléphone, lui, le dit dans son Envoi.
  if (source.state.kind !== 'laptop' || !known || !entryOf({ entry_id: known })) return;
  const id = `known-${known}`;
  aside = [{ id, state: 'known', entry_id: known }, ...aside.filter((send) => send.id !== id)];
  adding?.refresh();
};

const showAdder = ({ typing = false } = {}) => {
  if (adding) return;
  seeking?.close?.(true);
  /** @type {HTMLDialogElement} */ (document.querySelector('.viewer[open]'))?.close();
  const isPhone = compact.matches;
  adding = openAdder(
    {
      takesFiles: Boolean(source.sendFiles),
      sends: () => [...aside, ...additions()],
      offer: (entry) => rereadOffer(source, entry, REREAD_HINT),
      entryOf,
      thumbnail,
      send: sendLink,
      retry: (send) => source.retry(send),
      forget: async (send) => {
        if (!aside.includes(send)) return source.forget(send);
        aside = aside.filter((other) => other !== send);
        adding.refresh();
      },
      open: (entry) => {
        if (isPhone) location.replace(entryLink(entry));
        else location.hash = entryLink(entry);
        showRoute();
      },
    },
    {
      isPhone,
      typing,
      draft: ui.link,
      button: () => document.querySelector('.shell:not(.leaving) .dock .plus'),
      closed: (draft) => {
        ui.link = draft;
        adding = null;
        aside = [];
      },
    },
  );
};

/* Partage, sur le téléphone */

const TIDY_KEY = 'mnesie-nettoyer-dictee';
const wantsTidy = () => {
  try {
    return localStorage.getItem(TIDY_KEY) === 'true';
  } catch {
    return false;
  }
};

const tidyExplanation = (host) => {
  if (host === null) return "Ton PC n'a pas de modèle pour le faire : ta note restera telle quelle.";
  const model = host ? `à ${host}, le modèle réglé sur ton PC` : 'au modèle réglé sur ton PC';
  return `Ta note est envoyée ${model}, qui enlève les hésitations. Ce que tu as dit reste gardé.`;
};

// La feuille de partage ouverte ne se redessine pas : elle doit quand même dire où part la note.
const refreshTidy = () => {
  const explanation = document.getElementById('tidy-more');
  if (explanation) explanation.textContent = tidyExplanation(source.state.modelHost);
};

const tidySetting = () => {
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

// Envoie ce qui a changé sur la feuille de partage ouverte, si elle l'est.
let saveShare = async () => {};

// Sans « Terminé », la note part quand même : app quittée, geste retour, autre partage.
const keepShare = () => saveShare().catch((error) => toast(`Note pas enregistrée : ${error.message}`, { failed: true }));

const shareSheet = (id) => {
  const send = source.state.sends.find((candidate) => candidate.id === id);
  const kept = send?.known && source.state.entries.find((entry) => entry.id === send.entry_id);
  let theme = kept ? kept.theme : null;
  const chips = source.state.themes
    .filter((name) => name !== 'Autre')
    .map((name) =>
      h(
        'button',
        {
          class: 'chip',
          type: 'button',
          'aria-pressed': String(name === theme),
          onclick: () => {
            theme = theme === name ? null : name;
            chips.forEach((chip) => chip.setAttribute('aria-pressed', String(chip.textContent === theme)));
          },
        },
        name,
      ),
    );
  const note = h('textarea', { class: 'field', rows: 2, maxlength: 2000, placeholder: 'La courbe, pour mon dashboard' }, kept?.note ?? '');
  let saved = { note: kept?.note ?? '', theme: kept?.theme ?? null };
  saveShare = async () => {
    const before = saved;
    const written = { note: note.value.trim(), theme: theme ?? before.theme, dictated: wantsTidy() };
    const isNewNote = written.note !== before.note || (before.dictated ?? written.dictated) !== written.dictated;
    const change = { ...(isNewNote && { note: written.note, ...(written.note && written.dictated && { dictated: true }) }), ...(written.theme !== before.theme && { theme: written.theme }) };
    if (!Object.keys(change).length) return;
    saved = { ...written, dictated: isNewNote ? written.dictated : before.dictated };
    try {
      await (kept ? source.annotate(kept, change, id) : source.annotateShare(id, change));
    } catch (error) {
      saved = before;
      throw error;
    }
  };
  const finish = async () => {
    try {
      await saveShare();
    } catch (error) {
      toast(`Note pas enregistrée : ${error.message}`, { failed: true });
      return;
    }
    location.replace('#/bibliotheque');
    android?.leave();
  };
  const later = send?.state === 'waiting_network' ? 'Il partira dès le retour du réseau.' : "La fiche sera prête dès que ton PC l'aura faite.";
  return h(
    'section',
    { class: 'sheet', 'aria-label': 'Partage vers Mnésie' },
    h('div', { class: 'shared' }, h('span', {}, icon('check', 22)), h('div', {}, h('h1', {}, kept ? `Déjà gardé le ${fullDay.format(kept.added_at * 1000)}` : 'Envoyé à Mnésie'), h('p', {}, kept ? h('a', { href: entryLink(kept) }, kept.title) : later))),
    kept && rereadOffer(source, kept, REREAD_HINT),
    h('label', {}, h('span', {}, 'Pourquoi tu le gardes ? ', h('span', { class: 'muted' }, 'Facultatif')), note),
    tidySetting(),
    h('div', { class: 'chips', role: 'group', 'aria-label': 'Thème' }, chips),
    h('button', { class: 'pill primary large', type: 'button', onclick: finish }, 'Terminé'),
  );
};

/* Paramètres, sur le PC */

let invitation = null;
let inviteError = '';

const phoneName = (name) => name.replace(/^appareil-(\d+)$/, 'Appareil $1').replace(/^./, (first) => first.toUpperCase());
const sentence = (text) => `${text.replace(/^./, (first) => first.toUpperCase()).replace(/\.$/, '')}.`;

const showInvitation = (next) => {
  invitation = next;
  const [button, code] = ['.inviter > .pill', '.invitation .code'];
  morph(render, next ? { from: button, to: code } : { from: code, to: button });
};

const invitedDevice = () => phones().find(({ id, seen_at: seen }) => id === invitation.name && seen);

const welcomed = (device) =>
  h(
    'section',
    { class: 'welcomed', role: 'status' },
    h('span', { class: 'badge on' }, icon('check', 17)),
    h('div', {}, h('h2', {}, `${device.name ?? phoneName(device.id)} est relié`), h('p', {}, 'Tes fiches y arrivent.'), h('button', { class: 'pill', type: 'button', onclick: () => showInvitation(null) }, 'Terminé')),
  );

const invited = () =>
  h(
    'section',
    { class: 'invitation' },
    h('img', { class: 'code', src: `data:image/svg+xml,${encodeURIComponent(invitation.qr_code)}`, alt: "QR code d'appairage" }),
    h(
      'div',
      {},
      h('h2', {}, 'Scanne ce code'),
      h('p', {}, "Vise-le avec l'appareil photo de ton téléphone ou de ta tablette. Mnésie s'y ouvre, et tes fiches arrivent. Sans l'app, la page propose de l'installer."),
      h('p', {}, 'Pour un autre ordinateur, ouvre plutôt le lien dans son navigateur.'),
      h(
        'div',
        { class: 'invitation-acts' },
        h(
          'button',
          {
            class: 'pill',
            type: 'button',
            onclick: async () => {
              try {
                await copyText(invitation.link);
                toast('Lien copié');
              } catch (error) {
                toast(`Le lien n'est pas copié : ${error.message}`, { failed: true });
              }
            },
          },
          icon('link', 13),
          'Copier le lien',
        ),
        h('button', { class: 'pill', type: 'button', onclick: () => showInvitation(null) }, 'Terminé'),
      ),
      h('p', { class: 'muted' }, 'Ce code ouvre ta bibliothèque à qui le scanne. Ne le partage pas.'),
    ),
  );

const inviter = () => {
  const { relay } = source.state.setup;
  const output = h('output', { class: 'failed' }, inviteError);
  const button = h('button', { class: 'pill primary large', type: 'submit' }, 'Afficher le QR code');
  const submit = async (event) => {
    event.preventDefault();
    output.textContent = '';
    button.disabled = true;
    button.ariaBusy = 'true';
    button.textContent = 'Un instant…';
    try {
      const received = await source.invite();
      inviteError = '';
      showInvitation(received);
    } catch (error) {
      inviteError = sentence(error.message);
      output.textContent = inviteError;
      button.disabled = false;
      button.ariaBusy = null;
      button.textContent = 'Afficher le QR code';
    }
  };
  return h(
    'form',
    { class: 'inviter', onsubmit: submit },
    h('h2', {}, phones().length ? 'Relier un autre appareil' : 'Retrouve tes fiches sur tes autres appareils'),
    h('p', {}, 'Et envoie à Mnésie ce que tu croises, depuis le menu Partager.'),
    h('p', {}, 'Un téléphone, une tablette ou un autre ordinateur.'),
    button,
    output,
    h('p', { class: 'muted' }, `Les fiches passent, chiffrées, par ${relay.is_public ? 'le relais du projet' : new URL(relay.url).host}, qui ne peut pas les lire.`),
    h('a', { class: 'other', href: '#/parametres/relais' }, 'Voir ou changer le relais'),
  );
};

const DEVICE_KINDS = { phone: ['phone', 'Téléphone'], tablet: ['phone', 'Tablette'], browser: ['page', 'Navigateur'] };
const dayAndMonth = new Intl.DateTimeFormat('fr-FR', { day: 'numeric', month: 'long' });
const clockTime = new Intl.DateTimeFormat('fr-FR', { hour: '2-digit', minute: '2-digit' });
const seenText = ({ seen_at: seen, added_at: added }) => {
  if (!seen) return added ? 'En attente du scan' : 'Dernier passage inconnu';
  const date = new Date(seen * 1000);
  const minutes = Math.floor((Date.now() - date.getTime()) / 60_000);
  // Un appareil ouvert se signale toutes les cinq minutes.
  if (minutes < 6) return "Actif à l'instant";
  if (minutes < 60) return `Vu il y a ${minutes} min`;
  const day = ["aujourd'hui", 'hier'][daysAgo(date)] ?? `le ${dayAndMonth.format(date)}`;
  return `Vu ${day} à ${clockTime.format(date)}`;
};

let naming = null;
const stopNaming = () => {
  naming = null;
  render();
};

const deviceForm = (id, name) => {
  const keep = h('button', { class: 'pill primary', type: 'submit' }, 'Garder');
  const submit = async (event) => {
    event.preventDefault();
    const wanted = String(new FormData(event.target).get('name')).trim();
    if (!wanted || wanted === name) return stopNaming();
    keep.disabled = true;
    try {
      await source.renameDevice(id, wanted);
      stopNaming();
    } catch (error) {
      keep.disabled = false;
      toast(sentence(error.message), { failed: true });
    }
  };
  const leave = (event) => {
    if (event.key !== 'Escape') return;
    event.stopPropagation();
    stopNaming();
  };
  return h('form', { class: 'naming', onsubmit: submit, onkeydown: leave }, h('input', { class: 'field', name: 'name', value: name, 'aria-label': "Nom de l'appareil", maxlength: 40, autocomplete: 'off' }), keep);
};

/**
 * Une ligne de la liste. `about` : ce qu'on en sait, une ligne par texte.
 * @param {{ id: string, name: string, picture: string, about: string[], isHere?: boolean, act?: HTMLElement }} device
 */
const deviceRow = ({ id, name, picture, about, isHere, act }) => {
  const badge = h('span', { class: `badge ${isHere ? 'on' : ''}` }, icon(picture, 17));
  if (naming === id) return h('li', {}, badge, deviceForm(id, name));
  const rename = () => {
    naming = id;
    render();
    /** @type {HTMLInputElement} */ (document.querySelector('.naming input')).select();
  };
  return h(
    'li',
    {},
    badge,
    h('span', { class: 'grow' }, h('strong', {}, name, h('button', { class: 'rename', type: 'button', 'aria-label': `Renommer ${name}`, onclick: rename }, icon('note', 13))), about.map((line) => h('span', { class: 'meta' }, line))),
    act,
  );
};

const hereRow = () => deviceRow({ id: 'laptop', name: source.state.setup.here ?? 'Ce PC', picture: 'laptop', about: ['Cet appareil, qui garde ta bibliothèque'], isHere: true });

const phoneRow = (device) => {
  const { id, kind, added_at: added } = device;
  const name = device.name ?? phoneName(id);
  const [picture, type] = DEVICE_KINDS[kind] ?? ['phone'];
  const remove = h(
    'button',
    {
      class: 'pill',
      type: 'button',
      'data-id': `device-${id}`,
      onclick: async () => {
        if (!remove.dataset.sure) {
          remove.dataset.sure = 'true';
          remove.textContent = 'Confirmer le retrait';
          return;
        }
        remove.disabled = true;
        try {
          await source.revoke(id);
          if (invitation?.name === id) invitation = null;
          toast(`${name} retiré`);
          render();
        } catch (error) {
          remove.disabled = false;
          toast(sentence(error.message), { failed: true });
        }
      },
    },
    'Retirer',
  );
  const about = [[type, seenText(device)].filter(Boolean).join(' · '), added ? `${device.seen_at ? 'Relié' : 'Ajouté'} le ${dayAndMonth.format(new Date(added * 1000))}` : "Date d'ajout inconnue"];
  return deviceRow({ id, name, picture, about, act: remove });
};

const startupSetting = () => {
  const isOn = source.state.setup.opens_with_session;
  const change = async () => {
    const wanted = toggle.getAttribute('aria-checked') !== 'true';
    toggle.setAttribute('aria-checked', String(wanted));
    try {
      await source.openWithSession(wanted);
    } catch (error) {
      toggle.setAttribute('aria-checked', String(!wanted));
      toast(`Réglage pas enregistré : ${error.message}`, { failed: true });
    }
  };
  const toggle = h('button', { class: 'switch', type: 'button', role: 'switch', 'aria-checked': String(isOn), 'aria-labelledby': 'startup', 'aria-describedby': 'startup-more', 'data-id': 'startup', onclick: change });
  return h(
    'section',
    {},
    h('h2', {}, 'Démarrage'),
    h('div', { class: 'setting' }, h('div', { class: 'grow' }, h('strong', { id: 'startup' }, 'Ouvrir Mnésie au démarrage du PC'), h('p', { class: 'muted', id: 'startup-more' }, "La fenêtre s'ouvre avec ta session.")), toggle),
  );
};

const devicesPage = () =>
  h('div', { class: 'settings assistants' }, h('div', { class: 'phones' }, invitation ? (invitedDevice() ? welcomed(invitedDevice()) : invited()) : inviter(), phones().length > 0 && h('section', { class: 'who' }, h('h2', {}, 'Tes appareils'), h('ul', {}, hereRow(), phones().map(phoneRow)))));

const openedSessions = new Set();
const assistants = () => assistantParts({ source, dayGroup, thumbnail, entryLink, laptopStatus, rerender: render, opened: openedSessions, isApart: !compact.matches });

const assistantsPage = () => {
  const { who, may, journal } = assistants();
  // Sur un téléphone il n'y a rien à régler : la page sert surtout à suivre les sessions.
  return h('div', { class: 'settings assistants' }, who(), compact.matches && journal({ isTitled: true }), may());
};

/** Ce qui se règle d'un geste : le démarrage sur le PC, la dictée sur le téléphone. */
const generalSettings = () =>
  source.state.setup
    ? // Absent si la fenêtre n'est pas installée : l'app est alors ouverte dans un navigateur.
      typeof source.state.setup.opens_with_session === 'boolean' && startupSetting()
    : compact.matches && h('section', {}, h('h2', {}, 'Partage'), tidySetting());

/** `undefined` : le PC ne l'a pas encore dit à ce téléphone. */
const knownAi = () => (source.state.setup ? source.state.setup.ai.current : source.state.ai);

const settingsPages = () =>
  [
    !compact.matches && generalSettings() && { id: 'general', name: 'Général', picture: 'settings', show: () => h('div', { class: 'settings' }, generalSettings()) },
    source.state.setup && { id: 'appareils', name: 'Appareils', picture: 'phone', about: phones().length ? `${plural(phones().length, 'appareil')} ${phones().length > 1 ? 'reliés' : 'relié'}` : 'Relier un téléphone ou une tablette', show: devicesPage },
    source.state.setup && { id: 'relais', name: 'Relais', picture: 'relay', about: source.state.setup.relay.is_public ? 'Celui du projet' : new URL(source.state.setup.relay.url).host, show: () => relayPage({ source, count: phones().length, rerender: render, update, moved: () => (invitation = null) }) },
    { id: 'ia', name: 'IA', picture: 'claude', about: aiAbout(knownAi()), show: () => (source.state.setup ? aiPage({ source, rerender: render, update }) : aiOnPhone(knownAi(), source)) },
    {
      id: 'assistants',
      name: 'Assistants',
      picture: 'assistant',
      about: helpers().length ? [helpers().map(({ name }) => name).join(', '), liveSessions().length && `${plural(liveSessions().length, 'session')} en cours`].filter(Boolean).join(' · ') : 'Aucun connecté',
      show: assistantsPage,
    },
  ].filter(Boolean);

const settingsScreen = (id) => {
  const pages = settingsPages();
  const back = (href) => compact.matches && h('a', { class: 'round', href, 'aria-label': 'Retour' }, icon('back'));
  const chosen = pages.find((page) => page.id === id);
  if (compact.matches) {
    if (chosen) return panel([back('#/parametres'), chosen.name], null, h('div', { class: 'scroll', 'data-scroll': `settings-${id}` }, chosen.show()));
    return panel(
      [back('#/bibliotheque'), 'Paramètres'],
      null,
      h('div', { class: 'scroll', 'data-scroll': 'settings' }, h('div', { class: 'settings' }, generalSettings(), h('nav', { class: 'entries', 'aria-label': 'Pages des paramètres' }, pages.map((page) => h('a', { href: `#/parametres/${page.id}` }, icon(page.picture, 18), h('span', { class: 'grow' }, h('strong', {}, page.name), h('span', { class: 'meta' }, page.about)), icon('forward', 13)))))),
    );
  }
  const page = chosen ?? pages[0];
  return panel(
    'Paramètres',
    null,
    h(
      'div',
      { class: `pages ${pages.length > 1 ? '' : 'single'}` },
      pages.length > 1 && h('nav', { 'aria-label': 'Pages des paramètres' }, pages.map((other) => h('a', { class: 'nav', href: `#/parametres/${other.id}`, 'aria-current': other === page && 'page' }, icon(other.picture), other.name))),
      h('div', { class: 'scroll', 'data-scroll': `settings-${page.id}` }, page.show()),
    ),
  );
};

/* Sessions des assistants */

const sessionsScreen = () => {
  const journal = assistants().journal({ isTitled: false });
  return panel(
    [compact.matches && h('a', { class: 'round', href: '#/parametres/assistants', 'aria-label': 'Retour' }, icon('back')), 'Sessions'],
    h('a', { class: 'pill', href: '#/parametres/assistants' }, 'Assistants'),
    journal ? h('div', { class: 'scroll', 'data-scroll': 'sessions' }, h('div', { class: 'settings assistants' }, journal)) : empty('Aucune session', "Connecte un assistant dans les Paramètres. Tu verras ici ce qu'il cherche et ce qu'il ajoute."),
  );
};

/* Lien d'appairage ouvert par l'appareil photo d'Android */

const APP_PACKAGE = 'dev.niddam.mnesie';
const APP_FILE = 'https://github.com/benja971/mnesie/releases/latest/download/mnesie.apk';
const APP_MISSING = 'app=absente';

// Le nom du paquet réserve ce lien à Mnésie : une autre app ne peut pas recevoir la clé.
const appLink = () => {
  const here = `${location.origin}/${location.hash}`;
  const missing = `${location.origin}/?${APP_MISSING}${location.hash}`;
  const extra = (name, value) => `S.${name}=${encodeURIComponent(value)}`;
  return `intent://relier/#Intent;scheme=mnesie;package=${APP_PACKAGE};${extra('link', here)};${extra('browser_fallback_url', missing)};end`;
};

// Rend la main si la personne préfère ce navigateur à l'app.
const offerApp = () =>
  new Promise((stay) => {
    const isMissing = location.search.includes(APP_MISSING);
    const open = h('a', { class: `pill large ${isMissing ? '' : 'primary'}`, href: appLink() }, "Ouvrir dans l'app");
    const install = h('a', { class: `pill large ${isMissing ? 'primary' : ''}`, href: APP_FILE }, "Installer l'app");
    document.body.replaceChildren(
      h(
        'main',
        { class: 'gate' },
        h(
          'div',
          { class: 'pairing offer' },
          h('img', { src: '/icons/icon.svg', alt: '' }),
          h('h1', {}, 'Relie cet appareil à ton PC'),
          isMissing && h('p', { role: 'status' }, "L'app n'est pas encore sur cet appareil."),
          isMissing ? [install, open] : [open, install],
          h('p', {}, "Une fois l'app installée, reviens ici et touche «\u00a0Ouvrir dans l'app\u00a0», ou scanne de nouveau le code."),
          h('button', { class: 'plain', type: 'button', onclick: stay }, 'Continuer dans ce navigateur'),
        ),
      ),
    );
  });

/* Appairage, dans l'app Android */

const pairScreen = () => {
  const output = h('output', { class: 'failed', role: 'status' });
  const open = (link) => {
    // Un autre relais a son propre site : son lien ne marche pas ici.
    if (android ? !android.pair(link) : !isPairingLink(link) || new URL(link).origin !== location.origin) return false;
    location.href = link;
    // Même adresse qu'avant : seul le fragment change, la page ne se rechargerait pas.
    if (new URL(link).origin === location.origin) location.reload();
    return true;
  };
  const camera = h('video', { class: 'scanner', muted: true, playsinline: true, hidden: true });
  const start = h(
    'button',
    {
      class: 'pill primary large',
      type: 'button',
      onclick: async () => {
        output.textContent = '';
        start.hidden = true;
        camera.hidden = false;
        try {
          await scanPairing(camera, open);
        } catch {
          camera.hidden = true;
          start.hidden = false;
          output.textContent = "La caméra n'est pas accessible. Autorise-la, ou colle le lien.";
        }
      },
    },
    'Scanner le QR code',
  );
  const connect = (input) => {
    output.textContent = open(input.value.trim()) ? '' : "Ce lien n'est pas un lien d'appairage de Mnésie.";
  };
  const link = entryBar({ id: 'pairing', label: DEVICE.isBrowser ? "Lien d'appairage" : 'Ou colle le lien', placeholder: DEVICE.isBrowser ? 'Colle le lien affiché' : 'Ou colle le lien', picture: 'link', action: 'Relier', onsubmit: connect, oninput: () => (output.textContent = '') });
  return h(
    'div',
    { class: 'pairing' },
    h('img', { src: '/icons/mnesie.svg', alt: '' }),
    h('h1', {}, DEVICE.isBrowser ? 'Connecte ce navigateur' : 'Relie cet appareil à ton PC'),
    h(
      'ol',
      {},
      h('li', {}, h('p', {}, h('span', {}, 'Sur ton PC, ouvre Mnésie et clique sur « Relier un appareil ». Sans la fenêtre : ', h('code', {}, `mnesie device pair ${DEVICE.name}`)))),
      h('li', {}, h('p', {}, DEVICE.isBrowser ? 'Copie le lien, et colle-le ici.' : 'Scanne le QR code affiché.'), !DEVICE.isBrowser && [camera, start], link, output),
    ),
    DEVICE.isBrowser && h('p', { class: 'aside' }, 'Tu es sur ce PC ? ', h('a', { href: 'http://localhost:8420' }, 'localhost:8420'), ' marche sans connexion, et lit les vidéos.'),
  );
};

/* Affichage */

const SCREENS = {
  bibliotheque: () => library(),
  reel: (id) => (compact.matches ? detail(id) : library(id)),
  recherche: finder,
  'recherche-rapide': aloneFinder,
  parametres: settingsScreen,
  sessions: sessionsScreen,
  appairer: pairScreen,
  partage: shareSheet,
  'partage-lecture': () => empty('Lecture du fichier…', 'Mnésie le copie sur cet appareil.'),
  'partage-refuse': (message) => empty('Ce partage n’a pas pu être gardé', message, h('a', { class: 'pill', href: '#/bibliotheque' }, 'Ouvrir la bibliothèque')),
};
const PLAIN = new Set(['recherche', 'recherche-rapide', 'reel', 'parametres', 'sessions', 'appairer', 'partage', 'partage-lecture', 'partage-refuse']);
const scrolls = new Map();
let shown = '';

const place = () => {
  const { name, id } = route();
  const screen = SCREENS[name] ? name : 'bibliotheque';
  return { screen, id, key: `${screen}/${id}` };
};

// Rend le mouvement qui mène d'un écran à l'autre, ou `null`.
const motionTo = (screen, leaving, id) => {
  const before = shown.split('/')[0];
  if (!leaving || !compact.matches || !wantsMotion() || before === screen) return null;
  if (screen === 'recherche' && before === 'bibliotheque') return openSearch;
  if (before === 'recherche' && screen === 'bibliotheque') return closeSearch;
  if (screen === 'reel') return openEntry(id);
  if (before === 'reel') return closeEntry(shown.slice('reel/'.length));
  return null;
};

// Trois adresses demandent un geste plus qu'un écran.
const takeRequest = () => {
  const { name, id } = route();
  if (name === 'recherche' && !compact.matches) {
    history.replaceState(null, '', '#/bibliotheque');
    return openFinder;
  }
  if (name === 'envois') {
    history.replaceState(null, '', '#/bibliotheque');
    return () => showAdder({ typing: id === 'ajouter' });
  }
  if (name === 'noter') {
    history.replaceState(null, '', `#/reel/${id}`);
    return () => document.getElementById('note')?.focus();
  }
  return null;
};

const keepScrolls = () => {
  for (const node of document.querySelectorAll('[data-scroll]')) scrolls.set(node.dataset.scroll, node.scrollTop);
  for (const node of document.querySelectorAll('.shell:not(.leaving) [data-strip]')) scrolls.set(node.dataset.strip, node.scrollLeft);
};

const restoreScrolls = (shell) => {
  for (const node of shell.querySelectorAll('[data-scroll]')) node.scrollTop = scrolls.get(node.dataset.scroll) ?? 0;
  for (const node of shell.querySelectorAll('[data-strip]')) node.scrollLeft = scrolls.get(node.dataset.strip) ?? 0;
};

const makeShell = (screen, id) => {
  const waits = !source.state.loaded && screen !== 'partage-lecture' && !screen.startsWith('recherche') && screen !== 'reel';
  return h(
    'div',
    { class: `shell ${screen === 'recherche-rapide' ? 'alone' : ''}` },
    screen !== 'recherche-rapide' && side(screen),
    h('main', {}, waits ? h('div', { class: 'panel' }, empty(LOADING)) : SCREENS[screen](id), !compact.matches && screen !== 'recherche-rapide' && pickBar()),
    compact.matches && !PLAIN.has(screen) && dock(),
  );
};

const render = () => {
  const request = takeRequest();
  const { screen, id, key } = place();
  const leaving = document.querySelector('.shell:not(.leaving)');
  const move = motionTo(screen, leaving, id);
  settle();
  refreshResults = null;
  leaveMenu();
  closePack();
  // Une fiche rouverte repart du haut ; les listes gardent leur place.
  for (const name of scrolls.keys()) if (name.startsWith('card-')) scrolls.delete(name);
  keepScrolls();
  // Une puce touchée du doigt n'a pas à montrer le contour du clavier.
  const focused = document.activeElement?.closest?.('[data-id]:not(.chip), .chip[data-id]:focus-visible')?.dataset.id;
  const shell = makeShell(screen, id);
  // L'écran quitté reste dans la page sans en sortir : il perdrait sa position.
  // Une confirmation et une recherche qui s'efface finissent sur l'écran suivant.
  for (const node of [...document.body.children]) if (!(move && node === leaving) && !node.matches('.toast, .flying, .over, .going')) node.remove();
  shell.querySelector('.many')?.classList.add('still');
  document.body.append(shell);
  restoreScrolls(shell);
  if (key !== shown) showPressedChip('auto');
  if (focused) document.querySelector(`[data-id="${CSS.escape(focused)}"]`)?.focus({ preventScroll: true });
  if (key !== shown) {
    shell.querySelector('.item > [aria-current]')?.scrollIntoView({ block: 'nearest' });
    if (screen === 'recherche') {
      openedFromHome = move === openSearch || (openedFromHome && shown.startsWith('reel/'));
      // Au retour d'une fiche, le clavier cacherait les résultats.
      if (!move && !(compact.matches && shown.startsWith('reel/'))) startTyping(shell.querySelector('#query'));
    }
  }
  if (screen === 'recherche-rapide' && key !== shown) seeking.begin();
  shown = key;
  pending = false;
  move?.(leaving, shell, {
    ready: () => startTyping(shell.querySelector('#query')),
    ended: () => pending && !isBusy() && render(),
  });
  request?.();
};

const showRoute = () => {
  if (place().key === shown && !['noter', 'envois'].includes(route().name) && !(route().name === 'recherche' && !compact.matches)) return;
  keepShare();
  // Une fiche qui s'ouvre ou se ferme à côté de la grille en change les colonnes.
  const isGrid = ({ screen }) => !compact.matches && ui.view === 'grid' && ['bibliotheque', 'reel'].includes(screen);
  const move = wantsMotion() && isGrid(place()) && isGrid({ screen: shown.split('/')[0] }) && document.querySelector('[data-scroll="list"]') ? rearrange() : null;
  render();
  move?.(() => pending && !isBusy() && render());
};

// Une mise à jour reçue n'interrompt ni une saisie ni un partage en cours.
const isBusy = () =>
  isMoving() ||
  isMenuOpen() ||
  isPackOpen() ||
  document.activeElement?.matches('input, textarea, select') ||
  document.querySelector('dialog[open], details[open]:not(.assistants *), .sheet, .who [aria-busy=true], .who [data-sure]:focus') !== null;
const update = () => {
  if (!isBusy()) {
    const { screen, key } = place();
    const arrive = wantsMotion() && key === shown && screen === 'bibliotheque' ? rearrange({ arrival: true }) : null;
    render();
    arrive?.(() => pending && !isBusy() && update());
  } else {
    pending = true;
    refreshResults?.();
    seeking?.refresh();
    adding?.refresh();
    refreshTidy();
  }
};

/* Déplacement au clavier */

/** Montre une autre fiche à droite de la liste, sans redessiner la liste. */
const follow = (entry, { keep = false } = {}) => {
  const items = [...document.querySelectorAll('.split .item > a')];
  const next = items.find((node) => node.dataset.id === entry.id);
  const before = items.find((node) => node.hasAttribute('aria-current'));
  if (!next || next === before) return;
  history[keep ? 'replaceState' : 'pushState'](null, '', entryLink(entry));
  shown = place().key;
  before?.removeAttribute('aria-current');
  next.setAttribute('aria-current', 'true');
  if (before?.matches('.row')) glide(before.parentElement, next.parentElement);
  closePack();
  document.querySelector('.split > .card').replaceWith(card(entry));
};

const move = (key) => {
  const nodes = [...document.querySelectorAll('.shell:not(.leaving) :is(.row, .result, .tile)')];
  if (!nodes.length) return false;
  const held = document.activeElement?.closest('.item, .result');
  const at = nodes.findIndex((node) => (held ? held === node || held.contains(node) : node.hasAttribute('aria-current')));
  const isGrid = nodes[0].matches('.tile');
  if (!isGrid && !key.endsWith('Up') && !key.endsWith('Down')) return false;
  const top = (node) => node.parentElement.offsetTop;
  const columns = isGrid ? nodes.filter((node) => top(node) === top(nodes[0])).length : 1;
  const step = { ArrowDown: columns, ArrowUp: -columns, ArrowRight: 1, ArrowLeft: -1 }[key];
  if (at === 0 && step < 0 && nodes[0].matches('.result')) {
    document.getElementById('query').focus();
    return true;
  }
  const next = nodes[at < 0 ? (step < 0 ? nodes.length - 1 : 0) : at + step];
  if (!next) return at >= 0;
  const entry = next.closest('.split') && subjectOf(next)?.entry;
  if (entry) follow(entry, { keep: true });
  next.focus({ preventScroll: true });
  next.scrollIntoView({ block: 'nearest' });
  return true;
};

const goBack = (address) => {
  const { id } = route();
  location.hash = address;
  showRoute();
  document.querySelector(`.item[data-entry="${CSS.escape(id)}"] > :is(a, .row)`)?.focus();
};

const escape = () => {
  const menu = /** @type {HTMLDetailsElement} */ (document.querySelector('.menu[open]'));
  if (menu) menu.open = false;
  else if (closePack()) return;
  else if (document.activeElement?.matches('#note, select')) {
    document.activeElement.blur();
    document.querySelector('.item > [aria-current]')?.focus({ preventScroll: true });
  } else if (ui.picked.size) clearPicks();
  else if (route().name === 'recherche') location.hash = '#/bibliotheque';
  else if (document.querySelector('.head > .shut')) goBack('#/bibliotheque');
};

// Dans la fenêtre du PC, l'en-tête sert de barre de titre.
const listenToFrame = () => {
  const frame = inWindow() && globalThis.webkit?.messageHandlers?.frame;
  if (!frame) return;
  document.addEventListener('mousedown', (event) => {
    const target = /** @type {Element} */ (event.target);
    if (event.button !== 0 || !target.closest('.head, .brand') || target.closest('a, button, input, summary, .menu')) return;
    event.preventDefault();
    frame.postMessage(event.detail === 2 ? 'maximize' : 'move');
  });
};

const listenToFiles = () => {
  if (source.sendFiles) listenToDrops({ canDrop: () => !document.querySelector('.alone, .gate'), dropped: dropFiles });
};

const listenToKeys = () => {
  document.addEventListener('keydown', (event) => {
    if (event.defaultPrevented) return;
    // Une touche pressée juste après un clic vaut pour l'écran demandé, pas pour celui qu'on quitte.
    showRoute();
    const control = (event.ctrlKey || event.metaKey) && !event.altKey;
    const key = event.key.toLowerCase();
    if (control && key === 'k') {
      event.preventDefault();
      if (!document.querySelector('.alone')) openFinder();
      return;
    }
    if (control && key === 'n' && !event.shiftKey) {
      event.preventDefault();
      if (!document.querySelector('.alone')) showAdder({ typing: true });
      return;
    }
    if (document.querySelector('dialog[open]') && !viewing) return;
    if (event.key === 'Escape') {
      if (!viewing) escape();
      return;
    }
    const { activeElement } = document;
    if (event.key.startsWith('Arrow') && !viewing && !control && !activeElement?.matches('textarea, select, input:not(#query)')) {
      if (activeElement?.matches('#query') && event.key !== 'ArrowDown') return;
      if (move(event.key)) event.preventDefault();
      return;
    }
    if (activeElement?.matches('textarea, select, input') || event.altKey || event.shiftKey) return;
    // Ctrl C garde son sens dès que du texte est sélectionné.
    if (control && (key !== 'c' || String(getSelection()))) return;
    if (key === 'a' && !control && !event.repeat && !viewing && !document.querySelector('.alone')) {
      event.preventDefault();
      showAdder({ typing: true });
      return;
    }
    const subject = currentSubject();
    if (event.key === ' ') {
      if (viewing || !subject?.entry || activeElement?.closest('button, summary')) return;
      event.preventDefault();
      const media = source.media(subject.entry);
      if (media.length) view(subject.entry, media);
      return;
    }
    const isAll = ui.picked.size > 0 && !viewing && (key === 'c' || key === 'l');
    const action = isAll ? ACTIONS.find((candidate) => candidate.key?.toLowerCase() === key) : subject && actionsFor(subject).find((candidate) => candidate.key?.toLowerCase() === key);
    if (!action || event.repeat || (viewing && ['note', 'pick', 'pictures'].includes(action.id))) return;
    event.preventDefault();
    const place = viewing ? document.querySelector('.viewer') : isAll ? document.querySelector('.many') : (document.querySelector(`.shell:not(.leaving) .card[data-entry="${CSS.escape(subject.entry.id)}"]`) ?? activeElement?.closest('.item'));
    act(action.id, subject, { all: isAll, byKey: true, button: place?.querySelector(`[data-act="${action.id}"]`), from: place?.querySelector('img.thumb') });
  });
  document.addEventListener('click', (event) => {
    const menu = /** @type {HTMLDetailsElement} */ (document.querySelector('.menu[open]'));
    const target = /** @type {Element} */ (event.target);
    if (menu && !menu.contains(target)) menu.open = false;
    const button = /** @type {HTMLElement} */ (target.closest('[data-act]'));
    if (button && !button.closest('.seek')) {
      const node = button.closest('.item, .card, .deck');
      const subject = viewing ? { entry: viewing } : subjectOf(button);
      if (button.dataset.act === 'more') openMenu(menuItems(subject, node), button);
      else act(button.dataset.act, subject, { button, from: node?.querySelector('img.thumb'), all: Boolean(button.closest('.many')) });
      return;
    }
    if (event.ctrlKey || event.metaKey || event.shiftKey) return;
    const item = target.closest('.item');
    const entry = item && subjectOf(item)?.entry;
    if (!entry || compact.matches) return;
    if (ui.picked.size && target.closest('.thumb')) {
      event.preventDefault();
      togglePick(entry);
    } else if (item.closest('.split')) {
      event.preventDefault();
      follow(entry);
      item.querySelector('.row, .tile').focus({ preventScroll: true });
    }
  });
  document.addEventListener('contextmenu', (event) => {
    const node = /** @type {Element} */ (event.target).closest('.item, .result');
    const subject = subjectOf(node);
    if (!subject || !actionsFor(subject).length) return;
    event.preventDefault();
    if (compact.matches) {
      showSheet(subject);
      return;
    }
    // La touche Menu n'a pas de position : le menu s'ouvre sous la ligne.
    openMenu(menuItems(subject, node), event.clientX || event.clientY ? { x: event.clientX, y: event.clientY } : node);
  });
  const catchUp = () => setTimeout(() => pending && !isBusy() && update());
  document.addEventListener('focusout', catchUp);
  // Une fenêtre qui s'efface n'est fermée qu'à la fin de son animation. `close` ne remonte pas.
  document.addEventListener('close', catchUp, true);
};

const registerWorker = async () => {
  // L'app Android a déjà ses fichiers.
  if (android || !('serviceWorker' in navigator)) return;
  const replaces = Boolean(navigator.serviceWorker.controller);
  let stale = false;
  navigator.serviceWorker.addEventListener('controllerchange', () => (stale = replaces));
  document.addEventListener('visibilitychange', () => {
    if (!document.hidden && stale && !isBusy()) location.reload();
  });
  await navigator.serviceWorker.register('/sw.js', { type: 'module' });
};

const gate = (title, text, action) => document.body.replaceChildren(h('main', { class: 'gate' }, empty(title, text, action)));

const openShares = async (event) => {
  const target = await readAndroidShares();
  if (!target) {
    // La copie du fichier a échoué : Android l'a déjà dit.
    if (event && route().name === 'partage-lecture') location.replace('#/bibliotheque');
    return;
  }
  source.push();
  location.replace(target);
};

const followAndroidBars = () => {
  const apply = () => {
    const { top, bottom } = JSON.parse(android.insets());
    document.documentElement.style.setProperty('--top', `${top}px`);
    document.documentElement.style.setProperty('--bottom', `${bottom}px`);
  };
  window.addEventListener('mnesie-insets', apply);
  apply();
};

// Le clavier rétrécit la page dans Chrome et dans l'app. Ailleurs il la recouvre : `--keyboard`
// dit alors de combien, et ce qui est en bas remonte d'autant.
const followKeyboard = () => {
  const { style, classList } = document.documentElement;
  const view = window.visualViewport;
  let tallest = innerHeight;
  let width = innerWidth;
  const apply = () => {
    if (innerWidth !== width) [tallest, width] = [0, innerWidth];
    tallest = Math.max(tallest, innerHeight);
    style.setProperty('--keyboard', `${Math.max(0, Math.round(innerHeight - view.height * view.scale - view.offsetTop))}px`);
    classList.toggle('typing', compact.matches && view.height * view.scale < tallest - 120);
  };
  view?.addEventListener('resize', apply);
  view?.addEventListener('scroll', apply);
};

// Le curseur d'une zone de texte n'a pas de position lisible : une copie coupée au curseur la donne.
const caretBottom = (field) => {
  const copy = field.cloneNode();
  copy.value = field.value.slice(0, field.selectionEnd);
  copy.style.cssText = `position: absolute; visibility: hidden; width: ${field.offsetWidth}px; min-height: 0; max-height: none`;
  field.after(copy);
  const bottom = copy.scrollHeight - parseFloat(getComputedStyle(copy).paddingBottom);
  copy.remove();
  return bottom;
};

const showCaret = (field, sheet) => {
  const line = parseFloat(getComputedStyle(field).lineHeight);
  const bottom = caretBottom(field);
  const nearest = (now, top, end) => Math.min(Math.max(now, end), top);
  field.scrollTop = nearest(field.scrollTop, bottom - line, bottom - field.clientHeight);
  const end = field.getBoundingClientRect().top + field.clientTop + bottom - field.scrollTop - sheet.getBoundingClientRect().top + sheet.scrollTop;
  sheet.scrollTop = nearest(sheet.scrollTop, end - line * 1.5, end + line / 2 - sheet.clientHeight);
};

// Chrome ne ramène pas toujours le curseur quand le clavier s'ouvre ou que le téléphone tourne.
const followCaret = () => {
  let [width, height] = [innerWidth, innerHeight];
  window.addEventListener('resize', () => {
    const isTighter = innerWidth !== width || innerHeight < height;
    [width, height] = [innerWidth, innerHeight];
    const field = document.activeElement;
    const sheet = field?.closest('.sheet');
    if (isTighter && sheet && field.matches('textarea')) showCaret(field, sheet);
  });
};

const start = async () => {
  if (android) followAndroidBars();
  // Un lien d'appairage collé dans l'adresse d'une page déjà ouverte ne la recharge pas.
  window.addEventListener('hashchange', () => location.hash.startsWith('#pair=') && location.reload());
  if (!android && isPairingLink(location.href) && /Android/.test(navigator.userAgent)) await offerApp();
  try {
    await pairFromLink();
  } catch (error) {
    gate("L'appairage a échoué", error.message);
    return;
  }
  if (await pairing()) {
    source = openPhone();
    registerWorker();
  } else if (!android && (await isLaptop())) {
    source = openLaptop();
  } else {
    document.body.replaceChildren(h('main', { class: 'gate' }, pairScreen()));
    return;
  }
  keepNotes();
  listenToFrame();
  listenToFiles();
  listenToKeys();
  followKeyboard();
  followCaret();
  // Tourner le téléphone ne redessine pas la feuille de partage : la note en cours serait perdue.
  compact.addEventListener('change', () => !document.querySelector('.sheet') && render());
  // La petite fenêtre de recherche garde sa page entre deux ouvertures.
  document.addEventListener('visibilitychange', () => {
    if (document.hidden || !document.querySelector('.alone')) return;
    document.querySelector('.toast')?.remove();
    seeking.begin();
  });
  window.addEventListener('hashchange', showRoute);
  render();
  await source.start(update);
  if (android) {
    window.addEventListener('mnesie-share', openShares);
    await openShares();
  }
};

start();
