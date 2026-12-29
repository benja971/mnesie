import { h, icon, progress } from './dom.js';
import { isLaptop, openLaptop } from './laptop.js';
import { closeSearch, drag, isMoving, markerOf, openSearch, rearrange, settle, slide, wantsMotion } from './motion.js';
import { android, openPhone, pairFromLink, pairing, readAndroidShares } from './phone.js';
import { isPairingLink } from './relay.js';
import { scanPairing } from './scan.js';
import { buildIndex, excerpt, search } from './search.js';
import { listenToSwipes } from './swipe.js';

const INSPIRING = ['Dashboard', 'Liste', 'Interface', "Design avec l'IA"];
const VIEWS = {
  Dashboard: 'Dashboards',
  Liste: 'Listes et tableaux',
  Interface: 'Interfaces',
  "Design avec l'IA": "Design avec l'IA",
  'Conseil SaaS': 'Conseils SaaS',
};
const kindOf = (entry) => entry.kind ?? (entry.platform ? 'reel' : 'page');
const KINDS = {
  reel: { icon: 'image', open: 'Voir sur Instagram' },
  page: { icon: 'page', open: 'Ouvrir la page' },
  pdf: { icon: 'document', name: 'PDF' },
  text: { icon: 'document', name: 'Texte' },
};
const FILTERS = {
  Vidéos: (entry) => entry.media.some(({ mime }) => mime.startsWith('video/')),
  Images: (entry) => kindOf(entry) === 'reel' && entry.media.length > 0 && entry.media.every(({ mime }) => mime.startsWith('image/')),
  'Pages web': (entry) => kindOf(entry) === 'page',
  Documents: (entry) => ['pdf', 'text'].includes(kindOf(entry)),
  'Avec une note': (entry) => Boolean(entry.note),
  'Sans description': (entry) => !entry.described,
};
const ORIGINS = {
  summary: 'Résumé',
  point: 'À retenir',
  tools: 'Outils cités',
  visual: "Vu à l'écran",
  screen: "Texte à l'écran",
  caption: 'Légende',
  transcript: 'Dit dans la vidéo',
  text: 'Dans le texte',
  note: 'Ta note',
};
const SEND_STATES = {
  waiting_network: ['En attente du réseau', 0.05],
  waiting_laptop: ['En attente du PC', 0.1],
  queued: ["Dans la file d'attente", 0.1],
  capturing: ['Capture en cours', 0.35],
  describing: ['Description des images', 0.75],
};

const LOADING = 'Lecture de la bibliothèque…';

const compact = matchMedia('(max-width: 820px)');
const DEVICE = matchMedia('(hover: hover) and (pointer: fine)').matches
  ? { this: 'ce navigateur', This: 'Ce navigateur', name: 'navigateur', isBrowser: true }
  : { this: 'ce téléphone', This: 'Ce téléphone', name: 's22', isBrowser: false };
const ui = { theme: null, filter: null, query: '', category: 'Tout', oldest: false, link: '', linkError: '' };
const drafts = new Map();
let source;
let index;
let indexed;
let pending = false;
let refreshResults = null;
// La recherche ouverte depuis un onglet se referme vers cet onglet.
let openedFromTab = false;

const route = () => {
  const [name = '', ...rest] = location.hash.replace(/^#\/?/, '').split('/');
  return { name: name || 'bibliotheque', id: decodeURIComponent(rest.join('/')) };
};

const plural = (count, one, many = `${one}s`) => `${count} ${count > 1 ? many : one}`;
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
const length = (seconds) => {
  if (!seconds) return '';
  const whole = Math.round(seconds);
  return `${Math.floor(whole / 60)}:${String(whole % 60).padStart(2, '0')}`;
};
const siteOf = (entry) => entry.site ?? (URL.canParse(entry.url) ? new URL(entry.url).hostname.replace(/^www\./, '') : null);
const author = (entry) => {
  const kind = kindOf(entry);
  if (kind === 'page') return entry.author ?? siteOf(entry) ?? 'Page web';
  if (kind !== 'reel') return joined(KINDS[kind].name, entry.page_count && plural(entry.page_count, 'page'), entry.file_name !== entry.title && entry.file_name);
  return entry.handle ? `@${entry.handle.replace(/^@/, '')}` : (entry.author ?? 'Auteur inconnu');
};
const openLabel = (entry) => (entry.platform && entry.platform !== 'instagram' ? "Voir l'original" : KINDS[kindOf(entry)].open);
const joined = (...parts) => parts.filter(Boolean).join(' · ');
const themeTag = (entry) => entry.theme !== 'Autre' && entry.theme;

// Un lien capté n'est ouvert que s'il mène à un site web.
const webLink = (value) => {
  try {
    const url = new URL(value);
    return url.protocol === 'https:' || url.protocol === 'http:' ? url.href : null;
  } catch {
    return null;
  }
};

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

const laptopStatus = () => {
  const { kind, online, revoked, heardAt, failure, receiving, entries } = source.state;
  if (kind === 'laptop') return online ? (failure ? 'Lecture impossible' : 'Tout est sur ce PC') : 'Scriptor est arrêté';
  if (revoked) return `${DEVICE.This} n'est plus appairé`;
  if (receiving) return `Réception : ${plural(entries.length, 'fiche')}`;
  const heard = heardAt ? `Reçu du PC : ${moment(heardAt).toLowerCase()}` : 'Aucune nouvelle du PC';
  return online ? heard : `Hors ligne. ${heard}`;
};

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
      h('img', { src: '/icons/icon.svg', alt: '' }),
      h('span', { class: 'grow' }, 'Scriptor'),
      h('a', { class: 'round', href: '#/envois/ajouter', 'aria-label': 'Ajouter un lien', title: 'Ajouter un lien' }, icon('plus', 14)),
    ),
    sideLink(screen, 'recherche', 'Rechercher', 'search', 'Ctrl K'),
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
    return empty('Rien pour le moment', 'Colle un premier lien, Scriptor en fera une fiche.', h('a', { class: 'pill primary', href: '#/envois/ajouter' }, 'Ajouter un lien'));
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
    'a',
    { class: 'row', href: entryLink(entry), 'aria-current': entry.id === current && 'true', 'data-id': entry.id, 'data-move': entry.id },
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
    summary && h('a', { class: 'banner only-phone', href: '#/envois' }, progress(0.6), h('span', {}, summary)),
    [...groups].map(([name, rows]) => [h('h2', { class: 'day', 'data-move': name }, name), rows.map((entry) => row(entry, !compact.matches && current?.id))]),
    !source.state.entries.length && emptyLibrary(),
    source.state.entries.length > 0 && !entries.length && empty('Rien ici', 'Aucune fiche ne correspond à ce filtre.'),
  );
  return panel(
    ui.theme ? VIEWS[ui.theme] : 'Bibliothèque',
    [
      source.state.entries.length > 0 && filterMenu(),
      h('a', { class: 'pill only-pc', href: '#/recherche' }, icon('search'), 'Rechercher'),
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
    source.state.themes.map((theme) => h('option', { value: theme, selected: theme === entry.theme }, theme)),
  );
  return select;
};

const cover = (entry) => {
  const media = source.media(entry);
  const video = media.some(({ mime }) => mime.startsWith('video/')) || (!media.length && FILTERS.Vidéos(entry));
  const content = [
    thumbnail(entry, 28),
    video && h('span', { class: 'play' }, compact.matches ? icon('play', 22) : icon(media.length ? 'play' : 'external', 14)),
    entry.media.length > 1 && h('span', { class: 'count' }, plural(entry.media.length, 'média')),
  ];
  if (media.length) {
    return h('button', { class: 'cover', type: 'button', 'aria-label': video ? 'Lire la vidéo' : "Agrandir l'image", onclick: () => view(entry, media) }, content);
  }
  const link = webLink(entry.url);
  return link
    ? h('a', { class: 'cover', href: link, target: '_blank', rel: 'noreferrer', 'aria-label': openLabel(entry) }, content)
    : h('div', { class: 'cover' }, content);
};

const card = (entry) => {
  const link = webLink(entry.url);
  return h(
    'article',
    { class: 'card', 'aria-label': 'Fiche', 'data-scroll': `card-${entry.id}` },
    h(
      'div',
      { class: 'lead' },
      cover(entry),
      h(
        'div',
        {},
        h('h2', {}, entry.title),
        h('p', { class: 'muted' }, joined(author(entry), length(entry.duration_secs))),
        themeField(entry),
        link && h('a', { class: 'pill', href: link, target: '_blank', rel: 'noreferrer' }, icon('external', 13), openLabel(entry)),
      ),
    ),
    entry.summary && block('Résumé', h('p', { class: 'strong' }, entry.summary)),
    entry.points.length > 0 && block('À retenir', h('ul', {}, entry.points.map((point) => h('li', {}, point)))),
    entry.visual && block("À l'écran", h('p', {}, entry.visual)),
    entry.tools && block('Outils cités', h('p', {}, entry.tools)),
    !entry.described && block('Description', h('p', {}, "Pas encore décrit. Son texte est quand même cherchable.")),
    longText('Transcription', entry.transcript),
    longText('Légende', entry.caption),
    longText('Texte', entry.text),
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
    link && h('a', { class: 'float right', href: link, target: '_blank', rel: 'noreferrer', 'aria-label': openLabel(entry) }, icon('external', 18)),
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
    h('button', { class: 'round', type: 'button', 'aria-label': 'Fermer', onclick: () => dialog.close() }, icon('cross')),
  );
  dialog.addEventListener('click', (event) => event.target === dialog && dialog.close());
  dialog.addEventListener('keydown', (event) => {
    if (event.target.tagName === 'VIDEO') return;
    if (event.key === 'ArrowLeft') show(-1);
    if (event.key === 'ArrowRight') show(1);
  });
  dialog.addEventListener('close', () => dialog.remove());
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
    const found = search(currentIndex(), ui.query, compact.matches ? 20 : 10);
    count.textContent = ui.query.trim() ? plural(found.length, 'résultat') : '';
    results.replaceChildren(
      ...found.map(({ entry, match }) =>
        h(
          'a',
          { class: 'result', href: entryLink(entry) },
          thumbnail(entry),
          h(
            'span',
            {},
            h('strong', {}, entry.title),
            h('span', { class: 'extract' }, excerpt(match.text, ui.query)),
            h('span', { class: 'why' }, ORIGINS[match.origin] ?? 'Fiche', h('span', { class: 'muted only-pc' }, ` · ${joined(author(entry), length(entry.duration_secs))}`)),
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
      if (event.key === 'Enter') compact.matches ? input.blur() : results.querySelector('a')?.click();
    },
  });
  show();
  refreshResults = show;
  return h(
    'div',
    { class: 'panel' },
    h('header', { class: 'head only-pc' }, h('h1', {}, 'Rechercher')),
    h(
      'div',
      { class: 'scroll', 'data-scroll': 'search' },
      h(
        'div',
        { class: 'finder' },
        h(
          'div',
          { class: 'box' },
          h('div', { class: 'ask' }, icon('search', 17), h('label', { class: 'sr', for: 'query' }, 'Rechercher dans Scriptor'), input, h('a', { class: 'close only-phone', href: '#/bibliotheque', 'aria-label': 'Fermer', onclick: closeFinder }, icon('cross', 18))),
          count,
          results,
        ),
        suggestions().length > 0 &&
          strip('suggestions', {}, [
            h('span', { class: 'only-pc' }, 'Essaie'),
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

/* Inspirations */

const inspirations = () => {
  const inspiring = source.state.entries.filter((entry) => INSPIRING.includes(entry.theme) && entry.has_thumbnail);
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
                h('a', { class: 'tile', href: entryLink(entry), 'data-move': entry.id }, thumbnail(entry), h('span', {}, h('strong', {}, entry.title), h('span', { class: 'meta' }, entry.visual ?? entry.summary ?? ''))),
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
  if (/^(Ce|Cet|Cette|Le|La|Les|Scriptor) .+\.$/.test(message)) return message;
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
  return h(
    'li',
    { class: isFailed && 'failed' },
    isDone && entry ? h('a', { class: 'row', href: entryLink(entry), 'data-id': send.id ?? send.job_id }, content) : h('div', { class: 'row' }, content, isFailed && send.url && retryButton(send)),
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
    { class: 'sheet', 'aria-label': 'Partage vers Scriptor' },
    h('div', { class: 'shared' }, h('span', {}, icon('check', 22)), h('div', {}, h('h1', {}, 'Envoyé à Scriptor'), h('p', {}, later))),
    h('label', {}, h('span', {}, 'Pourquoi tu le gardes ? ', h('span', { class: 'muted' }, 'Facultatif')), note),
    h('div', { class: 'chips', role: 'group', 'aria-label': 'Thème' }, chips),
    h('button', { class: 'pill primary large', type: 'button', onclick: finish }, 'Terminé'),
  );
};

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
    output.textContent = open(input.value.trim()) ? '' : "Ce lien n'est pas un lien d'appairage de Scriptor.";
  };
  const command = `scriptor device pair ${DEVICE.name}`;
  const copy = h(
    'button',
    {
      class: 'pill',
      type: 'button',
      onclick: async () => {
        await navigator.clipboard.writeText(command);
        copy.replaceChildren(icon('check', 13), 'Copié');
        setTimeout(() => copy.replaceChildren(icon('copy', 13), 'Copier'), 2000);
      },
    },
    icon('copy', 13),
    'Copier',
  );
  const link = entryBar({ id: 'pairing', label: DEVICE.isBrowser ? "Lien d'appairage" : 'Ou colle le lien', placeholder: DEVICE.isBrowser ? 'Colle le lien affiché' : 'Ou colle le lien', picture: 'link', action: 'Relier', onsubmit: connect, oninput: () => (output.textContent = '') });
  return h(
    'div',
    { class: 'pairing' },
    h('img', { src: '/icons/icon.svg', alt: '' }),
    h('h1', {}, DEVICE.isBrowser ? 'Connecte ce navigateur' : 'Relie ce téléphone à ton PC'),
    h(
      'ol',
      {},
      h('li', {}, h('p', {}, DEVICE.isBrowser ? 'Sur le PC où Scriptor est installé, lance cette commande.' : 'Sur ton PC, lance cette commande.'), h('div', { class: 'command' }, h('code', {}, command), DEVICE.isBrowser && copy)),
      h('li', {}, h('p', {}, DEVICE.isBrowser ? "Colle ici le lien qu'elle affiche." : "Scanne le QR code qu'elle affiche."), !DEVICE.isBrowser && [camera, start], link, output),
    ),
    DEVICE.isBrowser && h('p', { class: 'aside' }, 'Tu es sur ce PC ? ', h('a', { href: 'http://localhost:8420' }, 'localhost:8420'), ' marche sans connexion, et lit les vidéos.'),
  );
};

/* Affichage */

const SCREENS = {
  bibliotheque: () => library(),
  reel: (id) => (compact.matches ? detail(id) : library(id)),
  recherche: finder,
  inspirations,
  envois: sends,
  appairer: pairScreen,
  partage: shareSheet,
  'partage-lecture': () => empty('Lecture du fichier…', 'Scriptor le copie sur ce téléphone.'),
  'partage-refuse': (message) => empty('Ce partage n’a pas pu être gardé', message, h('a', { class: 'pill', href: '#/bibliotheque' }, 'Ouvrir la bibliothèque')),
};
const PLAIN = new Set(['recherche', 'reel', 'appairer', 'partage', 'partage-lecture', 'partage-refuse']);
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

const keepScrolls = () => {
  for (const node of document.querySelectorAll('[data-scroll]')) scrolls.set(node.dataset.scroll, node.scrollTop);
  for (const node of document.querySelectorAll('.shell:not(.leaving) [data-strip]')) scrolls.set(node.dataset.strip, node.scrollLeft);
};

const restoreScrolls = (shell) => {
  for (const node of shell.querySelectorAll('[data-scroll]')) node.scrollTop = scrolls.get(node.dataset.scroll) ?? 0;
  for (const node of shell.querySelectorAll('[data-strip]')) node.scrollLeft = scrolls.get(node.dataset.strip) ?? 0;
};

const makeShell = (screen, id) => {
  const waits = !source.state.loaded && screen !== 'partage-lecture' && screen !== 'recherche' && screen !== 'reel';
  return h(
    'div',
    { class: 'shell' },
    side(screen),
    h('main', {}, waits ? h('div', { class: 'panel' }, empty(LOADING)) : SCREENS[screen](id)),
    compact.matches && !PLAIN.has(screen) && tabs(screen),
  );
};

const render = () => {
  const { screen, id, key } = place();
  const leaving = document.querySelector('.shell:not(.leaving)');
  const move = motionTo(screen, leaving);
  const scale = settle();
  refreshResults = null;
  // Une fiche rouverte repart du haut ; les listes gardent leur place.
  for (const name of scrolls.keys()) if (name.startsWith('card-')) scrolls.delete(name);
  keepScrolls();
  // Une puce touchée du doigt n'a pas à montrer le contour du clavier.
  const focused = document.activeElement?.closest?.('[data-id]:not(.chip), .chip[data-id]:focus-visible')?.dataset.id;
  const shell = makeShell(screen, id);
  // L'écran quitté reste dans la page sans en sortir : il perdrait sa position.
  for (const node of [...document.body.children]) if (!move || node !== leaving) node.remove();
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
  shown = key;
  pending = false;
  move?.(leaving, shell, scale, {
    covered: () => startTyping(shell.querySelector('#query')),
    ended: () => pending && !isBusy() && render(),
  });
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
  if (place().key !== shown) render();
};

// Une mise à jour reçue n'interrompt ni une saisie ni un partage en cours.
const isBusy = () =>
  isMoving() ||
  document.activeElement?.matches('input:not(#link:placeholder-shown), textarea, select') ||
  document.querySelector('dialog[open], details[open], .sheet') !== null;
const update = () => {
  if (!isBusy()) render();
  else {
    pending = true;
    refreshResults?.();
  }
};

const moveFocus = (step) => {
  const links = [...document.querySelectorAll('.row, .result')];
  const position = links.indexOf(document.activeElement);
  const next = links[position < 0 && step < 0 ? links.length - 1 : position + step];
  next?.focus();
  return Boolean(next);
};

const listenToKeys = () => {
  document.addEventListener('keydown', (event) => {
    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'k') {
      event.preventDefault();
      location.hash = '#/recherche';
      showRoute();
      document.getElementById('query').select();
      return;
    }
    if (document.querySelector('dialog[open]')) return;
    const typing = document.activeElement?.matches('textarea, select, input:not(#query)');
    if (!typing && (event.key === 'ArrowDown' || event.key === 'ArrowUp') && moveFocus(event.key === 'ArrowDown' ? 1 : -1)) {
      event.preventDefault();
    }
    if (event.key === 'Escape') {
      const menu = document.querySelector('details[open]');
      if (menu) menu.open = false;
      else if (route().name === 'recherche') location.hash = '#/bibliotheque';
    }
  });
  document.addEventListener('click', (event) => {
    const menu = document.querySelector('details[open]');
    if (menu && !menu.contains(event.target)) menu.open = false;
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
  window.addEventListener('scriptor-insets', apply);
  apply();
};

const start = async () => {
  if (android) followAndroidBars();
  // Un lien d'appairage collé dans l'adresse d'une page déjà ouverte ne la recharge pas.
  window.addEventListener('hashchange', () => location.hash.startsWith('#pair=') && location.reload());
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
  window.addEventListener('hashchange', showRoute);
  render();
  await source.start(update);
  if (android) {
    window.addEventListener('scriptor-share', openShares);
    await openShares();
  }
};

start();
