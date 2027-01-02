// La recherche du PC : une boîte par-dessus l'écran en cours, ou seule dans sa petite
// fenêtre quand un raccourci du bureau l'ouvre. Le curseur ne quitte le champ
// que pour retirer le filtre en cours.
import { openMenu, leaveMenu, isMenuOpen, ticked } from './actions.js';
import { h, icon, keys } from './dom.js';
import { ORIGINS, author, joined, length, plural } from './entry.js';
import { glide, unroll, wantsMotion } from './motion.js';
import { excerpt, marks } from './search.js';

const MORE_ORIGINS = { ...ORIGINS, title: 'Titre', author: 'Auteur', terms: 'Mots associés' };
const HOW = { close: 'forme proche', related: 'terme associé' };
const CLOSING = 110;

/** Le texte, avec les mots de la Requête en évidence. */
export const marked = (text, query) => marks(text, query).map(([piece, found]) => (found ? h('mark', {}, piece) : piece));

/** Où le résultat a été trouvé, en un mot. */
export const reason = ({ match, why }) => ORIGINS[match?.origin] ?? MORE_ORIGINS[why?.words?.[0]?.origins?.[0]] ?? 'Fiche';

// Le détail du classement, mot par mot. Les champs viennent de `search`, qui peut en ajouter.
const explanation = ({ why }) => {
  if (!why?.words?.length && !why?.missing?.length) return null;
  const line = ({ query, found, how, origins = [] }) =>
    h(
      'li',
      {},
      h('mark', {}, query),
      h('span', {}, joined(origins.map((origin) => MORE_ORIGINS[origin]).filter(Boolean).join(', ') || 'Fiche', HOW[how] && `${HOW[how]}${found && found !== query ? ` : ${found}` : ''}`)),
    );
  return h(
    'section',
    { class: 'block reasons' },
    h('h3', {}, why.fallback ? 'Le plus proche, sans tout retrouver' : 'Pourquoi ce résultat'),
    h(
      'ul',
      {},
      (why.words ?? []).map(line),
      why.phrase?.found && h('li', {}, h('span', {}, 'Des mots se suivent, dans le même ordre')),
      why.missing?.length > 0 && h('li', { class: 'muted' }, `Pas trouvé : ${why.missing.join(', ')}`),
    ),
  );
};

/**
 * La boîte de recherche. `tools` donne les résultats et sait agir dessus :
 * `find`, `latest`, `suggestions`, `loading`, `empty`, `thumbnail`, `actions`, `run`, `open`,
 * `chip` (le filtre en cours, à retirer, ou `null`), `picks`, `isPicked`, `noteOf`, `leave`. `alone` : dans sa propre fenêtre, qui s'efface après une copie.
 */
export const seekBox = (tools, { query = '', alone = false } = {}) => {
  let results = [];
  let position = 0;
  // La recherche précédente revient sélectionnée : écrire la remplace, mais Ctrl C copie la fiche.
  let fresh = true;
  const list = h('div', { class: 'found', role: 'listbox', id: 'found', 'aria-label': 'Résultats' });
  const preview = h('div', { class: 'preview' });
  const foot = h('div', { class: 'foot' });
  const tries = h('div', { class: 'tries' });
  const input = h('input', {
    id: 'seek',
    type: 'text',
    autocomplete: 'off',
    spellcheck: 'false',
    placeholder: 'Décris ce dont tu te souviens',
    role: 'combobox',
    'aria-expanded': 'true',
    'aria-controls': 'found',
    'aria-label': 'Rechercher dans Mnésie',
    value: query,
  });
  const chip = tools.chip();
  const asked = () => input.value.trim();
  const current = () => results[position]?.entry;
  const options = () => [...list.querySelectorAll('[role=option]')];

  const showPreview = () => {
    const result = results[position];
    preview.hidden = !result;
    if (!result) return;
    const { entry, match } = result;
    const block = (title, text, always) => text && (always || asked()) && h('section', { class: 'block' }, h('h3', {}, title), h('p', {}, marked(text, asked())));
    const note = tools.noteOf(entry);
    const passage = match && !['summary', 'point', 'note'].includes(match.origin) && block(reason(result), excerpt(match.text, asked(), 320));
    preview.replaceChildren(
      h(
        'div',
        {},
        entry.has_thumbnail && h('div', { class: 'picture' }, tools.thumbnail(entry)),
        h('h2', {}, marked(entry.title, asked())),
        h('p', { class: 'muted' }, joined(author(entry), length(entry.duration_secs), entry.theme !== 'Autre' && entry.theme)),
        passage,
        explanation(result),
        block('Ta note', note, true),
        block('Résumé', entry.summary, true),
        entry.points.length > 0 && h('section', { class: 'block' }, h('h3', {}, 'À retenir'), h('ul', {}, entry.points.map((point) => h('li', {}, marked(point, asked()))))),
        !entry.summary && !passage && block('Légende', entry.caption ?? entry.text, true),
      ),
    );
    preview.scrollTop = 0;
  };

  const showFoot = () => {
    const picked = tools.picks();
    const button = (label, name, run, extra = {}) => h('button', { type: 'button', tabindex: -1, onclick: run, ...extra }, label, keys(name));
    foot.replaceChildren(
      h('span', { class: 'grow', role: 'status' }, picked ? plural(picked, 'choisie') : asked() ? (results.length ? plural(results.length, 'résultat') : 'Aucun résultat') : ''),
      ...(current()
        ? [
            button('Ouvrir', '↵', () => tools.open(current(), preview)),
            button([icon('claude', 14), h('span', {}, picked ? `Copier ${plural(picked, 'fiche')}` : 'Copier pour Claude')], 'Ctrl C', () => run('claude'), { class: 'strong', 'data-act': 'claude' }),
            button('Actions', 'Ctrl K', () => showMenu(), { 'aria-haspopup': 'menu' }),
          ]
        : []),
    );
  };

  const choose = (next) => {
    const rows = options();
    const before = rows[position];
    position = next;
    before?.setAttribute('aria-selected', 'false');
    const row = rows[position];
    if (row) {
      row.setAttribute('aria-selected', 'true');
      input.setAttribute('aria-activedescendant', row.id);
      if (position === 0) list.scrollTop = 0;
      else row.scrollIntoView({ block: 'nearest' });
      if (before && before !== row) glide(before, row);
    } else input.removeAttribute('aria-activedescendant');
    showPreview();
    showFoot();
  };

  const row = (result, rank) => {
    const { entry, match } = result;
    const why = asked() && match;
    return h(
      'div',
      { class: `option ${tools.isPicked(entry) ? 'picked' : ''}`, role: 'option', id: `found-${rank}`, 'aria-selected': 'false', 'data-rank': rank },
      tools.thumbnail(entry),
      h('span', { class: 'grow' }, h('strong', {}, entry.title), h('span', { class: 'meta' }, why ? [h('i', {}, reason(result)), ' · ', marked(excerpt(match.text, asked(), 90), asked())] : joined(author(entry), length(entry.duration_secs)))),
    );
  };

  const show = () => {
    const kept = current()?.id;
    leaveMenu();
    results = asked() ? tools.find(asked()) : tools.latest().map((entry) => ({ entry }));
    const terms = asked() ? [] : tools.suggestions();
    tries.hidden = !terms.length;
    tries.replaceChildren(h('span', {}, 'Essaie'), ...terms.map((term) => h('button', { class: 'pill', type: 'button', tabindex: -1, onclick: () => ask(term) }, term)));
    const message = results.length ? null : tools.loading() ?? (asked() ? "Rien trouvé. Essaie un détail vu à l'écran, un mot lu ou entendu." : tools.empty());
    list.replaceChildren(
      ...(!asked() && results.length ? [h('h3', {}, 'Dernières fiches')] : []),
      ...results.map(row),
      ...(message ? [h('p', {}, message)] : []),
    );
    position = 0;
    return kept;
  };
  const ask = (text) => {
    input.value = text;
    fresh = false;
    show();
    choose(0);
  };
  // Des Fiches reçues pendant la recherche ne déplacent pas le choix.
  const refresh = () => {
    const kept = show();
    choose(Math.max(0, results.findIndex(({ entry }) => entry.id === kept)));
  };

  const run = async (id) => {
    const entry = current();
    if (!entry) return;
    const button = foot.querySelector(`[data-act="${id}"]`);
    const done = await tools.run(id, entry, { button, from: preview.querySelector('img') });
    if (id === 'pick') {
      options()[position].classList.toggle('picked', tools.isPicked(entry));
      showFoot();
    }
    // Copier ici sert à coller ailleurs : la fenêtre rend la main une fois la coche vue.
    if (alone && done && ['claude', 'image', 'link'].includes(id)) {
      await ticked();
      tools.leave();
    }
  };
  const showMenu = (at = foot.lastChild) => {
    const entry = current();
    if (!entry) return;
    openMenu(
      [
        { label: 'Ouvrir la fiche', picture: 'library', key: '↵', run: () => tools.open(entry, preview) },
        ...tools.actions(entry).map(({ id, label, icon: picture, key }) => ({ label, picture, key: id === 'note' ? null : `Ctrl ${key}`, run: () => run(id) })),
      ],
      at,
    );
  };

  input.addEventListener('input', () => {
    fresh = false;
    show();
    choose(0);
  });
  input.addEventListener('mousedown', () => (fresh = false));

  const box = h('div', { class: 'seek' }, h('div', { class: 'ask' }, icon('search', 18), input, chip), tries, h('div', { class: 'middle' }, list, preview), foot);
  // Un clic dans la boîte ne prend pas le curseur.
  box.addEventListener('mousedown', (event) => event.target !== input && event.preventDefault());
  list.addEventListener('click', (event) => {
    const option = event.target.closest('[data-rank]');
    if (!option) return;
    const rank = Number(option.dataset.rank);
    if (event.target.closest('.thumb') && tools.picks()) {
      choose(rank);
      run('pick');
    } else if (rank === position) tools.open(current(), preview);
    else choose(rank);
  });
  list.addEventListener('contextmenu', (event) => {
    const option = event.target.closest('[data-rank]');
    if (!option) return;
    event.preventDefault();
    choose(Number(option.dataset.rank));
    showMenu({ x: event.clientX, y: event.clientY });
  });
  box.addEventListener('keydown', (event) => {
    const key = event.key.toLowerCase();
    const control = (event.ctrlKey || event.metaKey) && !event.altKey;
    const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
    event.stopPropagation();
    if (event.shiftKey || (control && key === 'a')) fresh = false;
    if (event.key === 'Escape') {
      event.preventDefault();
      tools.leave();
    } else if (event.target === chip && [' ', 'Enter'].includes(event.key)) {
      // Le bouton répond lui-même.
    } else if (event.key === 'Enter' && !event.isComposing) {
      event.preventDefault();
      if (current()) tools.open(current(), preview);
    } else if (event.key === 'Tab') {
      event.preventDefault();
      (chip?.isConnected && event.target !== chip ? chip : input).focus();
    } else if (step) {
      event.preventDefault();
      if (results[position + step]) choose(position + step);
    } else if (control && !event.shiftKey && key === 'k') {
      event.preventDefault();
      showMenu();
    } else if (control && !event.shiftKey) {
      // Du texte choisi dans le champ se copie et se coupe comme partout.
      if (!fresh && 'cx'.includes(key) && input.selectionStart !== input.selectionEnd) return;
      const action = current() && tools.actions(current()).find((candidate) => candidate.key.toLowerCase() === key && candidate.id !== 'note');
      if (!action) return;
      event.preventDefault();
      run(action.id);
    }
  });

  const begin = () => {
    fresh = true;
    input.focus({ preventScroll: true });
    input.select();
  };
  refresh();
  return { box, begin, refresh, query: () => input.value };
};

/** La boîte par-dessus l'écran en cours. Rend de quoi la rafraîchir et la fermer. */
export const openSeek = (tools, query, closed) => {
  const dialog = h('dialog', { class: 'over', 'aria-label': 'Rechercher' });
  const close = (now = false) => {
    if (!dialog.open || dialog.classList.contains('leaving')) return;
    leaveMenu();
    dialog.classList.add('leaving');
    const end = () => {
      dialog.close();
      dialog.remove();
    };
    closed(seek.query());
    if (wantsMotion() && now !== true) setTimeout(end, CLOSING);
    else end();
  };
  const seek = seekBox({ ...tools, leave: close }, { query });
  dialog.append(seek.box);
  dialog.addEventListener('cancel', (event) => {
    event.preventDefault();
    if (isMenuOpen()) leaveMenu();
    else close();
  });
  dialog.addEventListener('mousedown', (event) => event.target === dialog && close());
  document.body.append(dialog);
  dialog.showModal();
  seek.begin();
  unroll(dialog);
  return { refresh: seek.refresh, begin: seek.begin, close };
};
