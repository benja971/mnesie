import { copyImage, copyText, copyWithPictures, isMenuOpen, leaveMenu, openMenu, openSheet, tick, toast } from './actions.js';
import { attached, closePack, isPackOpen, pack, sendPack } from './pictures.js';
import { h, icon, keys, progress, tip } from './dom.js';
import { KINDS, ORIGINS, author, brief, headings, isVideo, postName, joined, kindOf, length, plural, transcriptTitle, webLink } from './entry.js';
import { isLaptop, openLaptop } from './laptop.js';
import { closeSearch, drag, fly, glide, isMoving, markerOf, openSearch, rearrange, settle, slide, wantsMotion } from './motion.js';
import { android, openPhone, pairFromLink, pairing, readAndroidShares } from './phone.js';
import { isPairingLink } from './relay.js';
import { scanPairing } from './scan.js';
import { buildIndex, excerpt, search } from './search.js';
import { marked, openSeek, reason, seekBox } from './seek.js';
import { listenToSwipes } from './swipe.js';

const INSPIRING = ['Dashboard', 'Liste', 'Interface', "Design avec l'IA"];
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
  'Sans description': (entry) => !entry.described,
};
const SEND_STATES = {
  waiting_network: ['En attente du réseau', 0.05],
  waiting_laptop: ['En attente du PC', 0.1],
  queued: ["Dans la file d'attente", 0.1],
  capturing: ['Capture en cours', 0.35],
  describing: ['Description des images', 0.75],
};

const OPENING_ENTRY = 260;
const LOADING = 'Lecture de la bibliothèque…';

const compact = matchMedia('(max-width: 820px)');
const DEVICE = matchMedia('(hover: hover) and (pointer: fine)').matches
  ? { this: 'ce navigateur', This: 'Ce navigateur', name: 'navigateur', isBrowser: true }
  : { this: 'cet appareil', This: 'Cet appareil', name: 'appareil', isBrowser: false };
const ui = { theme: null, filter: null, query: '', category: 'Tout', oldest: false, link: '', linkError: '', picked: new Set() };
const drafts = new Map();
let source;
let index;
let indexed;
let pending = false;
let refreshResults = null;
// La boîte de recherche du PC, quand elle est ouverte.
let seeking = null;
// La fiche dont l'image ou la vidéo est ouverte en grand.
let viewing = null;
// L'écran d'où une fiche a été ouverte : Échap y ramène.
let cameFrom = null;
// La recherche ouverte depuis un onglet se referme vers cet onglet.
let openedFromTab = false;

const route = () => {
  const [name = '', ...rest] = location.hash.replace(/^#\/?/, '').split('/');
  return { name: name || 'bibliotheque', id: decodeURIComponent(rest.join('/')) };
};

const time = new Intl.DateTimeFormat('fr', { hour: '2-digit', minute: '2-digit' });
const day = new Intl.DateTimeFormat('fr', { day: 'numeric', month: 'short' });
const month = new Intl.DateTimeFormat('fr', { month: 'long', year: 'numeric' });

const daysAgo = (date) => {
  const midnight = (value) => new Date(value.getFullYear(), value.getMonth(), value.getDate());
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
  const minutes = Math.floor((Date.now() - date) / 60_000);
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
const inProgress = () => source.state.sends.filter((send) => SEND_STATES[send.state]);
// Un lien illisible ne se relance pas : il ne reste pas « à revoir ».
const failed = () => source.state.sends.filter((send) => send.state === 'failed' && send.url);
const sendSummary = () =>
  [
    inProgress().length && `${inProgress().length} en cours`,
    failed().length && `${failed().length} à revoir`,
  ]
    .filter(Boolean)
    .join(', ');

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

// Une action qui ne vaut pas pour un sujet n'est pas montrée. Un sujet est une Entrée, un Envoi, ou les deux.
const linkOf = ({ entry, send }) => webLink(entry?.url ?? send?.url);
const ACTIONS = [
  { id: 'retry', key: 'R', icon: 'retry', label: 'Relancer', fits: ({ send }) => send?.state === 'failed' && send.url },
  { id: 'claude', key: 'C', icon: 'claude', label: 'Copier pour Claude', fits: ({ entry }) => entry },
  // Le téléphone et le site n'ont que des miniatures.
  { id: 'pictures', key: 'J', icon: 'image', label: 'Choisir les images à joindre', fits: ({ entry }) => entry?.has_thumbnail && source.pictures },
  { id: 'image', key: 'I', icon: 'image', label: "Copier l'image", fits: ({ entry }) => entry?.has_thumbnail && source.state.kind === 'laptop' },
  { id: 'link', key: 'L', icon: 'link', label: 'Copier le lien', fits: linkOf },
  { id: 'open', key: 'O', icon: 'external', label: "Voir l'original", fits: linkOf },
  { id: 'note', key: 'N', icon: 'note', label: 'Noter', fits: ({ entry }) => entry },
  { id: 'pick', key: 'X', icon: 'pick', label: 'Choisir plusieurs', fits: ({ entry }) => entry },
];
const BY_TOUCH = ['retry', 'claude', 'link', 'open'];
const actionsFor = (subject) =>
  ACTIONS.filter(({ fits }) => fits(subject)).map((action) => (action.id === 'pick' && ui.picked.has(subject.entry.id) ? { ...action, label: 'Ne plus choisir' } : action));

const subjectOf = (node) => {
  const { entry: entryId, send: sendId } = node?.closest('[data-entry], [data-send]')?.dataset ?? {};
  const entry = entryId && source.state.entries.find(({ id }) => id === entryId);
  const send = sendId && source.state.sends.find(({ id, job_id }) => (id ?? job_id) === sendId);
  return entry || send ? { entry, send } : null;
};
// Ce que vise une touche : la ligne choisie, sinon la fiche affichée.
const currentSubject = () => (viewing ? { entry: viewing } : (subjectOf(document.activeElement) ?? subjectOf(document.querySelector('.shell:not(.leaving) .card'))));

const itemClass = (entry) => `item ${ui.picked.has(entry.id) ? 'picked' : ''}`;
const roundButtons = (subject, ids) =>
  ids
    .map((id) => ACTIONS.find((action) => action.id === id))
    .filter(({ fits }) => fits(subject))
    .map(({ id, key, icon: picture, label }) => h('button', { class: 'round act', type: 'button', tabindex: -1, 'data-act': id, 'aria-label': label }, icon(picture, 14), tip(label, key)));
const quick = (subject, ids) =>
  h(
    'span',
    { class: 'quick only-pc' },
    roundButtons(subject, ids),
    h('button', { class: 'round act', type: 'button', tabindex: -1, 'data-act': 'more', 'aria-label': 'Toutes les actions', 'aria-haspopup': 'menu' }, icon('more', 14), tip('Toutes les actions')),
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
  else before?.remove();
};
const togglePick = (entry) => {
  if (!ui.picked.delete(entry.id)) ui.picked.add(entry.id);
  showPicks();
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
  document.querySelector('.shell:not(.leaving) .card .pack')?.toggle?.(byKey);
};

const showCard = (entry) => {
  if (document.querySelector(`.shell:not(.leaving) .card[data-entry="${CSS.escape(entry.id)}"]`)) return;
  location.hash = entryLink(entry);
  showRoute();
};

/** Fait une action et dit qu'elle est faite. `all` : sur toutes les fiches choisies. Rend `true` si c'est fait. */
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
      const shown = viewing && document.querySelector('.viewer :is(video, img)');
      const original = source.media(entry).find(({ mime }) => mime.startsWith('image/'))?.url;
      await copyImage(shown ? (shown.tagName === 'VIDEO' ? shown : shown.src) : (original ?? (await source.thumbnail(entry))));
      toast('Image copiée', { image: await source.thumbnail(entry), from });
    } else if (id === 'open') visit(linkOf(subject));
    else if (id === 'note') writeNote(entries[0]);
    else if (id === 'pictures') choosePictures(entries[0], byKey);
    else if (id === 'pick') togglePick(entries[0]);
    else if (id === 'clear') clearPicks();
    else if (id === 'retry') document.querySelector(`[data-send="${CSS.escape(subject.send.id ?? subject.send.job_id)}"] .retry`)?.click();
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
    [subject.entry ? thumbnail(subject.entry) : h('span', { class: 'thumb missing' }, icon('link')), h('strong', {}, subject.entry?.title ?? subject.send.title ?? subject.send.url)],
  );

/* Navigation */

const sideLink = (screen, name, label, picture, extra) =>
  h(
    'a',
    { class: 'nav', href: `#/${name}`, 'aria-current': isCurrent(screen, name) && 'page' },
    icon(picture),
    h('span', { class: 'grow' }, label),
    extra && h('small', {}, extra),
  );

const isCurrent = (screen, name) => name === screen || (name === 'bibliotheque' && screen === 'reel');

// Filtre ou trie la liste affichée, qui repart du haut.
const refine = (change) => {
  const move = wantsMotion() ? rearrange() : null;
  Object.assign(ui, change);
  render();
  for (const node of document.querySelectorAll('[data-scroll="board"], [data-scroll="list"]')) node.scrollTop = 0;
  showPressedChip(move ? 'smooth' : 'auto');
  move?.(() => pending && !isBusy() && render());
};

const showTheme = (theme) => {
  const change = { theme: ui.theme === theme ? null : theme };
  if (route().name === 'bibliotheque') refine(change);
  else {
    Object.assign(ui, change);
    location.hash = '#/bibliotheque';
  }
};

const side = (screen) => {
  const waiting = inProgress().length + failed().length;
  const themes = Object.keys(VIEWS).filter((theme) => source.state.entries.some((entry) => entry.theme === theme));
  return h(
    'nav',
    { class: 'side', 'aria-label': 'Navigation' },
    h(
      'div',
      { class: 'brand' },
      h('img', { src: '/icons/mnesie.svg', alt: '' }),
      h('span', { class: 'grow' }, 'Mnésie'),
      h('a', { class: 'round', href: '#/envois/ajouter', 'aria-label': 'Ajouter un lien', title: 'Ajouter un lien' }, icon('plus', 14)),
    ),
    h('button', { class: 'nav', type: 'button', onclick: openFinder }, icon('search'), h('span', { class: 'grow' }, 'Rechercher'), keys('Ctrl K')),
    sideLink(screen, 'bibliotheque', 'Bibliothèque', 'library', source.state.entries.length || null),
    sideLink(screen, 'inspirations', 'Inspirations', 'grid'),
    sideLink(screen, 'envois', 'Envois', 'send', waiting || null),
    themes.length > 0 && h('h2', {}, 'Vues'),
    themes.map((theme) =>
      h(
        'button',
        { class: 'nav', type: 'button', 'aria-pressed': String(ui.theme === theme), onclick: () => showTheme(theme) },
        icon('filter'),
        VIEWS[theme],
      ),
    ),
    source.state.setup &&
      h('a', { class: 'nav device', href: '#/appareils', 'aria-current': screen === 'appareils' && 'page' }, icon('phone'), h('span', { class: 'grow' }, phones().length ? 'Appareils' : 'Relier un appareil'), phones().length > 0 && h('small', {}, phones().length)),
    h(
      'div',
      { class: 'status', role: 'status' },
      icon('laptop'),
      h('span', {}, laptopStatus(), inProgress().length > 0 && [h('br'), `${plural(inProgress().length, 'envoi')} en cours`]),
    ),
  );
};

const tabs = (screen) => {
  const tab = (name, label, picture) =>
    h('a', { href: `#/${name}`, 'aria-label': label, 'aria-current': isCurrent(screen, name) && 'page' }, isCurrent(screen, name) && h('span', { class: 'marker' }), icon(picture, 21));
  return h(
    'nav',
    { class: 'tabs', 'aria-label': 'Navigation' },
    h('div', {}, tab('bibliotheque', 'Bibliothèque', 'library'), tab('inspirations', 'Inspirations', 'grid'), tab('envois', 'Envois', 'send')),
    tab('recherche', 'Rechercher', 'search'),
  );
};

const panel = (title, actions, ...content) =>
  h('div', { class: 'panel' }, h('header', { class: 'head' }, h('h1', {}, title), actions), content);

const empty = (title, text, action) => h('div', { class: 'empty' }, h('h2', {}, title), text && h('p', {}, text), action);

const emptyLibrary = () => {
  const { failure, kind } = source.state;
  if (failure) return empty('La bibliothèque ne se lit pas', failure);
  if (kind === 'laptop') {
    return empty('Rien pour le moment', 'Colle un premier lien, Mnésie en fera une fiche.', h('a', { class: 'pill primary', href: '#/envois/ajouter' }, 'Ajouter un lien'));
  }
  if (source.state.receiving) return empty('Réception en cours', 'Les fiches arrivent de ton PC.');
  return empty(
    source.state.heardAt ? 'Rien pour le moment' : 'En attente de ton PC',
    'Les fiches arrivent dès que ton PC est allumé et connecté.',
    h('button', { class: 'pill', type: 'button', onclick: () => source.resync() }, 'Redemander la bibliothèque'),
  );
};

// Un champ et son bouton, d'un seul tenant : ajouter un lien, connecter un appareil.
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
    const chip = row.querySelector('[aria-pressed="true"]');
    if (chip) row.scrollTo({ left: chip.offsetLeft - (row.clientWidth - chip.offsetWidth) / 2, behavior });
  }
};

/* Bibliothèque */

const visibleEntries = () =>
  source.state.entries.filter(
    (entry) => (!ui.theme || entry.theme === ui.theme) && (!ui.filter || FILTERS[ui.filter](entry)),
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

const filterMenu = () => {
  const option = (label, active, choose) =>
    h('button', { class: 'nav', type: 'button', 'aria-pressed': String(active), onclick: choose }, icon('check'), label);
  const choose = (change) => () => refine(change);
  return h(
    'details',
    { class: 'menu' },
    h('summary', { class: `pill ${ui.filter || (compact.matches && ui.theme) ? 'on' : ''}` }, icon('filter'), ui.filter ?? 'Filtrer'),
    h(
      'div',
      {},
      option('Tout', !ui.filter && !ui.theme, choose({ filter: null, theme: null })),
      Object.keys(FILTERS)
        .filter((name) => ui.filter === name || source.state.entries.some(FILTERS[name]))
        .map((name) => option(name, ui.filter === name, choose({ filter: ui.filter === name ? null : name }))),
      compact.matches && h('hr', {}),
      compact.matches &&
        Object.entries(VIEWS).map(([theme, label]) => option(label, ui.theme === theme, choose({ theme: ui.theme === theme ? null : theme }))),
    ),
  );
};

const library = (selected) => {
  const entries = visibleEntries();
  const current = entries.find(({ id }) => id === selected) ?? source.state.entries.find(({ id }) => id === selected) ?? entries[0];
  const groups = Map.groupBy(entries, (entry) => dayGroup(entry.added_at));
  const summary = sendSummary();
  const list = h(
    'section',
    { class: 'scroll list', 'aria-label': 'Fiches', 'data-scroll': 'list' },
    source.state.kind === 'phone' && h('p', { class: 'synced only-phone', role: 'status' }, laptopStatus()),
    source.state.revoked && h('a', { class: 'banner', href: '#/appairer' }, `Relier de nouveau ${DEVICE.this}`),
    modelNotice(),
    source.state.setup && !phones().length && h('a', { class: 'banner only-phone', href: '#/appareils' }, icon('phone'), h('span', {}, 'Relier un appareil')),
    summary && h('a', { class: 'banner only-phone', href: '#/envois' }, progress(0.6), h('span', {}, summary)),
    [...groups].map(([name, rows]) => [h('h2', { class: 'day', 'data-move': name }, name), rows.map((entry) => row(entry, !compact.matches && current?.id))]),
    !source.state.entries.length && emptyLibrary(),
    source.state.entries.length > 0 && !entries.length && empty('Rien ici', 'Aucune fiche ne correspond à ce filtre.'),
  );
  return panel(
    ui.theme ? VIEWS[ui.theme] : 'Bibliothèque',
    [
      source.state.entries.length > 0 && filterMenu(),
      h('button', { class: 'pill only-pc', type: 'button', onclick: openFinder }, icon('search'), 'Rechercher'),
      h('a', { class: 'round only-phone', href: '#/envois/ajouter', 'aria-label': 'Ajouter un lien' }, icon('plus')),
    ],
    current && !compact.matches ? h('div', { class: 'split' }, list, card(current)) : list,
  );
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
    const note = field.value;
    if (!drafts.has(entry.id)) return;
    try {
      await source.annotate(entry, { note });
      if (drafts.get(entry.id) === note) drafts.delete(entry.id);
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
  return h('section', { class: 'block' }, h('label', { for: 'note' }, 'Ma note'), field, saved);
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
  return h('p', { class: 'muted' }, profile ? h('a', { class: 'by', href: entryLink(profile) }, author(entry)) : author(entry), entry.duration_secs && ` · ${length(entry.duration_secs)}`);
};

const card = (entry) => {
  const link = webLink(entry.url);
  const names = headings(entry);
  const doing = h('div', { class: 'doing only-pc' }, mainButton(), roundButtons({ entry }, ['image', 'link']));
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
    entry.visual && block(names.visual, h('p', {}, entry.visual)),
    profilePosts(entry),
    entry.tools && block('Outils cités', h('p', {}, entry.tools)),
    !entry.described && block('Description', h('p', {}, "Pas encore décrit. Son texte est quand même cherchable.")),
    longText(transcriptTitle(entry), entry.transcript),
    longText(names.caption, entry.caption),
    longText('Texte', entry.text),
    longText(ORIGINS.screen, entry.statements.filter(({ origin }) => origin === 'screen').map(({ text }) => text).join('\n\n')),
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
  dialog.addEventListener('close', () => {
    viewing = null;
    dialog.remove();
  });
  viewing = entry;
  document.body.append(dialog);
  show(0);
  dialog.showModal();
};

/* Recherche */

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
  input.focus();
  input.select();
  if (!android) return;
  android.showKeyboard();
  setTimeout(() => document.activeElement === input && android.showKeyboard(), 120);
};

const closeFinder = (event) => {
  if (!openedFromTab) return;
  event.preventDefault();
  history.back();
};

const finder = () => {
  const results = h('div', { class: 'results' });
  const count = h('p', { class: 'sr', role: 'status' });
  const show = () => {
    const found = search(currentIndex(), ui.query, 20);
    count.textContent = ui.query.trim() ? plural(found.length, 'résultat') : '';
    results.replaceChildren(
      ...found.map(({ entry, match, why }) =>
        h(
          'a',
          { class: 'result', href: entryLink(entry), 'data-entry': entry.id, draggable: 'false' },
          thumbnail(entry),
          h(
            'span',
            {},
            h('strong', {}, entry.title),
            h('span', { class: 'extract' }, marked(excerpt(match.text, ui.query), ui.query)),
            h('span', { class: 'why' }, reason({ match, why })),
          ),
        ),
      ),
    );
    if (!ui.query.trim() && source.state.loaded && !source.state.entries.length) results.append(h('p', {}, "Rien à chercher pour l'instant : aucune fiche n'est arrivée ici."));
    else if (ui.query.trim() && !source.state.loaded) results.append(h('p', {}, LOADING));
    else if (ui.query.trim() && !found.length) {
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
  show();
  refreshResults = show;
  return h(
    'div',
    { class: 'panel' },
    h(
      'div',
      { class: 'scroll', 'data-scroll': 'search' },
      h(
        'div',
        { class: 'finder' },
        h(
          'div',
          { class: 'box' },
          h('div', { class: 'ask' }, icon('search', 17), h('label', { class: 'sr', for: 'query' }, 'Rechercher dans Mnésie'), input, h('a', { class: 'close', href: '#/bibliotheque', 'aria-label': 'Fermer', onclick: closeFinder }, icon('cross', 18))),
          count,
          results,
        ),
        suggestions().length > 0 &&
          strip('suggestions', {}, [
            ...suggestions().map((term) =>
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
          ]),
      ),
    ),
  );
};

/* Recherche du PC */

const seekTools = () => ({
  find: (query) => search(currentIndex(), query, 20),
  latest: () => source.state.entries.slice(0, 8),
  suggestions: () => suggestions().slice(0, 3),
  loading: () => (source.state.loaded ? null : LOADING),
  empty: () => "Rien à chercher pour l'instant : aucune fiche n'est arrivée ici.",
  thumbnail,
  noteOf,
  // Les images se choisissent dans la fiche.
  actions: (entry) => actionsFor({ entry }).filter(({ id }) => id !== 'pictures'),
  picks: () => pickedEntries().length,
  isPicked: (entry) => ui.picked.has(entry.id),
});

const openFinder = () => {
  if (compact.matches) {
    location.hash = '#/recherche';
    showRoute();
    document.getElementById('query')?.select();
    return;
  }
  if (seeking) return;
  document.querySelector('.viewer[open]')?.close();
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
    if (start && cover) fly(start, cover, document.body, OPENING_ENTRY);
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

/* Inspirations */

const inspirations = () => {
  const inspiring = source.state.entries.filter((entry) => INSPIRING.includes(entry.theme) && entry.has_thumbnail && kindOf(entry) !== 'profile');
  const categories = ['Tout', ...INSPIRING.filter((theme) => inspiring.some((entry) => entry.theme === theme))];
  if (!categories.includes(ui.category)) ui.category = 'Tout';
  const shown = inspiring.filter((entry) => ui.category === 'Tout' || entry.theme === ui.category);
  if (ui.oldest) shown.reverse();
  const choose = (change) => () => refine(change);
  return panel(
    'Inspirations',
    inspiring.length > 1 && h('button', { class: 'pill', type: 'button', onclick: choose({ oldest: !ui.oldest }) }, icon('clock'), ui.oldest ? 'Plus anciennes' : 'Plus récentes'),
    h(
      'div',
      { class: 'scroll', 'data-scroll': 'board' },
      inspiring.length
        ? h(
            'div',
            { class: 'board' },
            strip(
              'categories',
              { role: 'group', 'aria-label': "Type d'écran", 'data-move': 'chips' },
              categories.map((category) =>
                h('button', { class: 'chip', type: 'button', 'data-id': category, 'aria-pressed': String(category === ui.category), onclick: choose({ category }) }, category),
              ),
            ),
            h(
              'div',
              { class: 'tiles' },
              shown.map((entry) =>
                h(
                  'div',
                  { class: itemClass(entry), 'data-entry': entry.id, 'data-move': entry.id },
                  h('a', { class: 'tile', href: entryLink(entry), 'data-id': entry.id, draggable: 'false' }, thumbnail(entry), h('span', {}, h('strong', {}, entry.title), h('span', { class: 'meta' }, entry.visual ?? entry.summary ?? ''))),
                  quick({ entry }, ['image', 'claude']),
                ),
              ),
            ),
          )
        : empty("Pas encore d'inspiration", 'Les fiches qui montrent un dashboard, une liste ou une interface apparaîtront ici.'),
    ),
  );
};

/* Envois */

const CAPTURE_FAILURES = {
  web_private_target_refused: "Cette adresse n'est pas publique.",
  web_not_a_page: 'Cette adresse mène à un fichier, pas à une page web.',
  web_dns_resolution_failed: 'Le site est introuvable.',
  web_navigation_failed: "Le site n'a pas donné la page.",
};
// Le PC envoie déjà une phrase en français quand il connaît la cause.
const failureText = ({ error }) => {
  const message = error?.message ?? '';
  if (/^(Ce|Cet|Cette|Le|La|Les|Mnésie|Scriptor) .+\.$/.test(message)) return message;
  if (CAPTURE_FAILURES[error?.code]) return CAPTURE_FAILURES[error.code];
  if (/private|login|not available|unavailable|empty media response|404/i.test(message)) return 'Post privé ou supprimé.';
  if (/derive|remote model|description/i.test(`${error?.code ?? ''} ${message}`)) return "La description n'a pas abouti.";
  return "La capture n'a pas abouti.";
};

const entryOf = (send) =>
  source.state.entries.find((entry) => entry.id === send.entry_id || (send.capture_id && entry.capture_id === send.capture_id));

const retryButton = (send) => {
  const button = h(
    'button',
    {
      class: 'pill retry',
      type: 'button',
      onclick: async () => {
        button.disabled = true;
        await source.retry(send).catch((error) => {
          button.disabled = false;
          button.title = error.message;
        });
      },
    },
    icon('retry', 13),
    h('span', {}, 'Relancer'),
  );
  return button;
};

// « exemple.fr/page » est complété ; un texte sans adresse est refusé.
const typedLink = (text) => (/\s/.test(text) ? null : /^https?:/i.test(text) ? webLink(text) : /^[\w-]+(\.[\w-]+)+([/?#]|$)/.test(text) ? webLink(`https://${text}`) : null);

const adder = () => {
  const output = h('output', { class: 'failed', for: 'link' }, ui.linkError);
  const refuse = (message) => {
    ui.linkError = message;
    output.textContent = message;
  };
  const submit = async (input) => {
    refuse('');
    const link = typedLink(input.value.trim());
    if (!link) {
      refuse('Colle une adresse web, par exemple https://exemple.fr/article.');
      return;
    }
    try {
      await source.send(link);
      input.value = '';
      ui.link = '';
      // Le nouvel Envoi s'affiche dès que le champ n'est plus en cours de saisie.
      input.blur();
    } catch (error) {
      refuse(error.message);
    }
  };
  return h(
    'div',
    { class: 'adder' },
    entryBar({
      id: 'link',
      label: 'Ajouter un lien',
      placeholder: compact.matches ? 'Colle un lien' : 'Colle un lien : reel, article, page web',
      picture: 'link',
      action: 'Ajouter',
      value: ui.link,
      onsubmit: submit,
      oninput: (value) => {
        ui.link = value;
        refuse('');
      },
    }),
    output,
  );
};

const sendRow = (send) => {
  const entry = entryOf(send);
  const name = entry?.title ?? send.title ?? (send.url ?? '').replace(/^https?:\/\/(www\.)?/, '').replace(/[/?]*(\?.*)?$/, '');
  const [label, share] = SEND_STATES[send.state] ?? ['État inconnu', 0];
  const isFailed = send.state === 'failed';
  const isDone = send.state === 'done';
  const picture = isDone ? (entry ? thumbnail(entry) : h('span', { class: 'thumb missing' }, icon('check'))) : h('span', { class: 'thumb missing' }, isFailed ? icon('cross') : progress(share));
  const detail = isFailed ? failureText(send) : isDone ? (entry ? author(entry) : 'Fiche retirée ou pas encore reçue') : label;
  const content = [picture, h('span', { class: 'grow' }, h('strong', { title: name }, name), h('span', { class: 'meta' }, detail)), h('time', {}, moment(send.sent_at))];
  const id = send.id ?? send.job_id;
  const opens = isDone && entry;
  return h(
    'li',
    { class: `${isFailed ? 'failed' : ''} ${opens ? itemClass(entry) : 'item'}`, 'data-send': id, 'data-entry': opens && entry.id },
    opens
      ? [h('a', { class: 'row', href: entryLink(entry), 'data-id': id, draggable: 'false' }, content), quick({ entry }, ['claude', 'image', 'link'])]
      : h('div', { class: 'row', tabindex: 0, 'data-id': id }, content, isFailed && send.url && [h('span', { class: 'inline' }, roundButtons({ send }, ['open', 'link'])), retryButton(send)]),
  );
};

const sends = () => {
  const { sends: list, unreadable } = source.state;
  const groups = Map.groupBy(list, ({ state }) => (state === 'failed' ? 'Pas ajoutés' : state === 'done' ? 'Ajoutés' : 'En cours'));
  return panel(
    'Envois',
    null,
    h(
      'div',
      { class: 'scroll', 'data-scroll': 'sends' },
      h(
        'div',
        { class: 'sends' },
        adder(),
        modelNotice(),
        unreadable > 0 && h('p', { class: 'notice' }, `${plural(unreadable, 'message')} du PC illisible ici. Relie de nouveau ${DEVICE.this}.`),
        ['En cours', 'Pas ajoutés', 'Ajoutés']
          .filter((name) => groups.has(name))
          .map((name) => h('section', {}, h('h2', {}, name, h('small', {}, groups.get(name).length)), h('ul', {}, groups.get(name).map(sendRow)))),
        !list.length && empty("Aucun envoi pour l'instant", 'Colle un lien ici, ou partage depuis ton téléphone : un reel, une page web, un PDF ou un texte.'),
      ),
    ),
  );
};

/* Partage, sur le téléphone */

const shareSheet = (id) => {
  const send = source.state.sends.find((candidate) => candidate.id === id);
  let theme = null;
  const chips = source.state.themes
    .filter((name) => name !== 'Autre')
    .map((name) =>
      h(
        'button',
        {
          class: 'chip',
          type: 'button',
          'aria-pressed': 'false',
          onclick: () => {
            theme = theme === name ? null : name;
            chips.forEach((chip) => chip.setAttribute('aria-pressed', String(chip.textContent === theme)));
          },
        },
        name,
      ),
    );
  const note = h('textarea', { class: 'field', rows: 2, maxlength: 2000, placeholder: 'La courbe, pour mon dashboard' });
  const finish = async () => {
    const change = { ...(note.value.trim() && { note: note.value }), ...(theme && { theme }) };
    if (Object.keys(change).length) await source.annotateShare(id, change);
    location.replace('#/bibliotheque');
    android?.leave();
  };
  const later = send?.state === 'waiting_network' ? 'Il partira dès le retour du réseau.' : "La fiche sera prête dès que ton PC l'aura faite.";
  return h(
    'section',
    { class: 'sheet', 'aria-label': 'Partage vers Mnésie' },
    h('div', { class: 'shared' }, h('span', {}, icon('check', 22)), h('div', {}, h('h1', {}, 'Envoyé à Mnésie'), h('p', {}, later))),
    h('label', {}, h('span', {}, 'Pourquoi tu le gardes ? ', h('span', { class: 'muted' }, 'Facultatif')), note),
    h('div', { class: 'chips', role: 'group', 'aria-label': 'Thème' }, chips),
    h('button', { class: 'pill primary large', type: 'button', onclick: finish }, 'Terminé'),
  );
};

/* Appareils reliés, sur le PC */

let invitation = null;
let inviteError = '';

const phoneName = (name) => name.replace(/^appareil-(\d+)$/, 'Appareil $1').replace(/^./, (first) => first.toUpperCase());
const sentence = (text) => `${text.replace(/^./, (first) => first.toUpperCase()).replace(/\.$/, '')}.`;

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
        h('button', { class: 'pill', type: 'button', onclick: () => ((invitation = null), render()) }, 'Terminé'),
      ),
      h('p', { class: 'muted' }, 'Ce code ouvre ta bibliothèque à qui le scanne. Ne le partage pas.'),
    ),
  );

const inviter = () => {
  const { relay } = source.state.setup;
  const output = h('output', { class: 'failed' }, inviteError);
  const field = (label, name) => h('label', {}, h('span', {}, label), h('input', { class: 'field', name, autocomplete: 'off', spellcheck: 'false' }));
  const button = h('button', { class: 'pill primary large', type: 'submit' }, 'Afficher le QR code');
  const submit = async (event) => {
    event.preventDefault();
    const typed = Object.fromEntries([...new FormData(event.target)].map(([name, value]) => [name, value.trim() || null]));
    output.textContent = '';
    button.disabled = true;
    button.textContent = 'Un instant…';
    try {
      invitation = await source.invite(typed);
      inviteError = '';
      render();
    } catch (error) {
      inviteError = sentence(error.message);
      output.textContent = inviteError;
      button.disabled = false;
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
    h('p', { class: 'muted' }, `Les fiches passent, chiffrées, par ${relay ? new URL(relay).host : 'le relais du projet'}, qui ne peut pas les lire.`),
    !relay && h('details', {}, h('summary', {}, 'Utiliser un autre relais'), field('Adresse du relais', 'relay'), field("Code d'inscription, s'il en demande un", 'code')),
  );
};

const phoneRow = (name) => {
  const remove = h(
    'button',
    {
      class: 'pill',
      type: 'button',
      onclick: async () => {
        if (!remove.dataset.sure) {
          remove.dataset.sure = 'true';
          remove.textContent = 'Confirmer le retrait';
          return;
        }
        remove.disabled = true;
        try {
          await source.revoke(name);
          if (invitation?.name === name) invitation = null;
          toast(`${phoneName(name)} retiré`);
          render();
        } catch (error) {
          remove.disabled = false;
          toast(sentence(error.message), { failed: true });
        }
      },
    },
    'Retirer',
  );
  return h('li', {}, icon('phone'), h('span', { class: 'grow' }, phoneName(name)), remove);
};

const phonesScreen = () =>
  panel(
    'Appareils',
    null,
    h(
      'div',
      { class: 'scroll', 'data-scroll': 'phones' },
      h(
        'div',
        { class: 'phones' },
        source.state.setup && (invitation ? invited() : inviter()),
        phones().length > 0 && h('section', {}, h('h2', {}, 'Déjà reliés'), h('ul', {}, phones().map(phoneRow))),
      ),
    ),
  );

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
  inspirations,
  envois: sends,
  appareils: phonesScreen,
  appairer: pairScreen,
  partage: shareSheet,
  'partage-lecture': () => empty('Lecture du fichier…', 'Mnésie le copie sur cet appareil.'),
  'partage-refuse': (message) => empty('Ce partage n’a pas pu être gardé', message, h('a', { class: 'pill', href: '#/bibliotheque' }, 'Ouvrir la bibliothèque')),
};
const PLAIN = new Set(['recherche', 'recherche-rapide', 'reel', 'appairer', 'partage', 'partage-lecture', 'partage-refuse']);
const TABS = ['bibliotheque', 'inspirations', 'envois'];
const scrolls = new Map();
let shown = '';

const place = () => {
  const { name, id } = route();
  const screen = SCREENS[name] ? name : 'bibliotheque';
  return { screen, id, key: `${screen}/${id}` };
};

// Rend le mouvement qui mène d'un écran à l'autre, ou `null`.
const motionTo = (screen, leaving) => {
  const before = shown.split('/')[0];
  if (!leaving || !compact.matches || !wantsMotion() || before === screen) return null;
  if (screen === 'recherche' && TABS.includes(before)) return openSearch;
  if (before === 'recherche' && TABS.includes(screen)) return closeSearch;
  if (!TABS.includes(before) || !TABS.includes(screen)) return null;
  const marker = markerOf(leaving);
  return (from, to, _, steps) => slide(from, to, Math.sign(TABS.indexOf(screen) - TABS.indexOf(before)), marker, steps);
};

// Deux adresses demandent un geste plus qu'un écran.
const takeRequest = () => {
  const { name, id } = route();
  if (name === 'recherche' && !compact.matches) {
    history.replaceState(null, '', '#/bibliotheque');
    return openFinder;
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
    compact.matches && !PLAIN.has(screen) && tabs(screen),
  );
};

const render = () => {
  const request = takeRequest();
  const { screen, id, key } = place();
  const leaving = document.querySelector('.shell:not(.leaving)');
  const move = motionTo(screen, leaving);
  const scale = settle();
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
  for (const node of [...document.body.children]) if (!(move && node === leaving) && !node.matches('.toast, .flying, .over')) node.remove();
  shell.querySelector('.many')?.classList.add('still');
  document.body.append(shell);
  restoreScrolls(shell);
  if (key !== shown) showPressedChip('auto');
  if (focused) document.querySelector(`[data-id="${CSS.escape(focused)}"]`)?.focus({ preventScroll: true });
  if (key !== shown) {
    shell.querySelector('.row[aria-current]')?.scrollIntoView({ block: 'nearest' });
    if (screen === 'recherche') {
      openedFromTab = move === openSearch || (openedFromTab && shown.startsWith('reel/'));
      // Au retour d'une fiche, le clavier cacherait les résultats.
      if (!move && !(compact.matches && shown.startsWith('reel/'))) startTyping(shell.querySelector('#query'));
    }
    if (screen === 'envois' && id === 'ajouter') document.getElementById('link').focus();
  }
  if (key !== shown) {
    const before = shown.split('/')[0];
    if (screen !== 'reel') cameFrom = null;
    else if (['inspirations', 'envois'].includes(before)) cameFrom = `#/${before}`;
  }
  if (screen === 'recherche-rapide' && key !== shown) seeking.begin();
  shown = key;
  pending = false;
  move?.(leaving, shell, scale, {
    covered: () => startTyping(shell.querySelector('#query')),
    ended: () => pending && !isBusy() && render(),
  });
  request?.();
};

const canSwipe = () => compact.matches && TABS.includes(place().screen) && !document.querySelector('dialog[open], details[open]');

// La page voisine est dessinée dès que le doigt part de côté. L'adresse ne change que s'il va au bout.
const swipe = (step) => {
  settle();
  const page = document.querySelector('.shell');
  const name = TABS[TABS.indexOf(place().screen) + step];
  let neighbor = null;
  if (name) {
    keepScrolls();
    neighbor = makeShell(name, '');
    document.body.append(neighbor);
    restoreScrolls(neighbor);
    showPressedChip('auto', neighbor);
  }
  const { move, release } = drag(page, neighbor, step);
  return {
    move,
    release: (speed) => {
      const turned = release(speed, () => pending && !isBusy() && render());
      if (!turned) return;
      shown = `${name}/`;
      location.hash = `#/${name}`;
    },
  };
};

const showRoute = () => {
  if (place().key !== shown || route().name === 'noter' || (route().name === 'recherche' && !compact.matches)) render();
};

// Une mise à jour reçue n'interrompt ni une saisie ni un partage en cours.
const isBusy = () =>
  isMoving() ||
  isMenuOpen() ||
  isPackOpen() ||
  document.activeElement?.matches('input:not(#link:placeholder-shown), textarea, select') ||
  document.querySelector('dialog[open], details[open], .sheet') !== null;
const update = () => {
  if (!isBusy()) render();
  else {
    pending = true;
    refreshResults?.();
    seeking?.refresh();
  }
};

/* Déplacement au clavier */

/** Montre une autre fiche à droite de la liste, sans redessiner la liste. */
const follow = (entry, { keep = false } = {}) => {
  const rows = [...document.querySelectorAll('.split .row')];
  const next = rows.find((node) => node.dataset.id === entry.id);
  const before = rows.find((node) => node.hasAttribute('aria-current'));
  if (!next || next === before) return;
  history[keep ? 'replaceState' : 'pushState'](null, '', entryLink(entry));
  shown = place().key;
  before?.removeAttribute('aria-current');
  next.setAttribute('aria-current', 'true');
  if (before) glide(before.parentElement, next.parentElement);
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

const goBack = () => {
  const { id } = route();
  const from = cameFrom;
  location.hash = from;
  showRoute();
  document.querySelector(`.item[data-entry="${CSS.escape(id)}"] > :is(a, .row)`)?.focus();
};

const escape = () => {
  const menu = document.querySelector('.menu[open]');
  if (menu) menu.open = false;
  else if (closePack()) return;
  else if (document.activeElement?.matches('#note, #link, select')) {
    document.activeElement.blur();
    document.querySelector('.row[aria-current]')?.focus({ preventScroll: true });
  } else if (ui.picked.size) clearPicks();
  else if (route().name === 'recherche') location.hash = '#/bibliotheque';
  else if (cameFrom) goBack();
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
    const subject = currentSubject();
    if (event.key === ' ') {
      if (viewing || !subject?.entry || activeElement?.closest('button, summary')) return;
      event.preventDefault();
      const media = source.media(subject.entry);
      if (media.length) view(subject.entry, media);
      return;
    }
    const isAll = ui.picked.size > 0 && !viewing && (key === 'c' || key === 'l');
    const action = isAll ? ACTIONS.find((candidate) => candidate.key.toLowerCase() === key) : subject && actionsFor(subject).find((candidate) => candidate.key.toLowerCase() === key);
    if (!action || event.repeat || (viewing && ['note', 'pick', 'pictures'].includes(action.id))) return;
    event.preventDefault();
    const place = viewing ? document.querySelector('.viewer') : isAll ? document.querySelector('.many') : (activeElement?.closest('.item') ?? document.querySelector('.shell:not(.leaving) .card'));
    act(action.id, subject, { all: isAll, byKey: true, button: place?.querySelector(`[data-act="${action.id}"]`), from: place?.querySelector('img.thumb') });
  });
  document.addEventListener('click', (event) => {
    const menu = document.querySelector('.menu[open]');
    if (menu && !menu.contains(event.target)) menu.open = false;
    const button = event.target.closest('[data-act]');
    if (button && !button.closest('.seek')) {
      const node = button.closest('.item, .card, .deck');
      const subject = viewing ? { entry: viewing } : subjectOf(button);
      if (button.dataset.act === 'more') openMenu(menuItems(subject, node), button);
      else act(button.dataset.act, subject, { button, from: node?.querySelector('img.thumb'), all: Boolean(button.closest('.many')) });
      return;
    }
    if (event.ctrlKey || event.metaKey || event.shiftKey) return;
    const item = event.target.closest('.item');
    const entry = item && subjectOf(item)?.entry;
    if (!entry || compact.matches) return;
    if (ui.picked.size && event.target.closest('.thumb')) {
      event.preventDefault();
      togglePick(entry);
    } else if (item.closest('.split')) {
      event.preventDefault();
      follow(entry);
      item.querySelector('.row').focus({ preventScroll: true });
    }
  });
  document.addEventListener('contextmenu', (event) => {
    const node = event.target.closest('.item, .result');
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
  document.addEventListener('focusout', () => setTimeout(() => pending && !isBusy() && render()));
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
  listenToKeys();
  listenToSwipes(canSwipe, swipe);
  compact.addEventListener('change', render);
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
