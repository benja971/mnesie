import { SEND_STATES } from './adder.js';
import { aiInvitation, missingDescription } from './ai-page.js';
import { detailBlock } from './detail.js';
import { listenToDrops } from './drop.js';
import { isMenuOpen, leaveMenu, openMenu, toast } from './actions.js';
import { closePack, isPackOpen, pack } from './pictures.js';
import { h, icon, keys, progress } from './dom.js';
import { addedBy, isAgentNote, ORIGINS, author, headings, postName, joined, kindOf, length, noise, plural, transcriptTitle, webLink } from './entry.js';
import { isLaptop, openLaptop } from './laptop.js';
import { closeEntry, closeSearch, glide, isMoving, openEntry, openSearch, rearrange, settle, wantsMotion } from './motion.js';
import { android, openPhone, pairFromLink, pairing, readAndroidShares } from './phone.js';
import { isPairingLink } from './relay.js';
import { versionsBlock } from './reread.js';
import { compact, DEVICE, setSource, source, setDrawing, saveView, seeking, ui } from './app-state.js';
import { day, dayGroup } from './dates.js';
import { phones } from './devices.js';
import { offerApp, pairScreen } from './pairing.js';
import { empty, entryLink, LOADING, openLabel, panel, themeTag, thumbnail, showPressedChip, strip } from './parts.js';
import { sessionsScreen, settingsScreen } from './settings.js';
import { failed, helpers, inProgress, knownAi, laptopStatus, liveSessions, modelNotice, sendSummary } from './status.js';
import { refreshTidy } from './tidy.js';
import { adding, dropFiles, showAdder } from './sends.js';
import { keepShare, shareSheet } from './share-sheet.js';
import { ADDERS, byAdder, capital, FILTERS, knownThemes, offersAdders, usefulFilters, VIEWS, visibleEntries } from './filters.js';
import { aloneFinder, finder, forgetResults, openedFromHome, openFinder, refreshResults, setOpenedFromHome, startTyping } from './finder.js';
import { keepNotes, noteField } from './notes.js';
import { act, ACTIONS, actionsFor, clearPicks, currentSubject, itemClass, mainButton, menuItems, moreButton, pickBar, quick, showSheet, subjectOf, togglePick } from './quick-actions.js';
import { isInLibrary, route } from './route.js';
import { view, viewing } from './viewer.js';

let pending = false;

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

/* Bibliothèque */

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
  forgetResults();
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
      setOpenedFromHome(move === openSearch || (openedFromHome && shown.startsWith('reel/')));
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
  setDrawing({ render, update, showRoute });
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
    setSource(openPhone());
    registerWorker();
  } else if (!android && (await isLaptop())) {
    setSource(openLaptop());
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
