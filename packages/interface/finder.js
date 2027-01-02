// La recherche : la page du téléphone, la boîte du PC, et la petite fenêtre qu'un raccourci ouvre.
import { compact, render, seeking, setSeeking, showRoute, source, ui } from './app-state.js';
import { day } from './dates.js';
import { h, icon } from './dom.js';
import { author, joined, length, plural } from './entry.js';
import { byAdder, capital, isByChosen } from './filters.js';
import { fly } from './motion.js';
import { noteOf } from './notes.js';
import { entryLink, LOADING, strip, themeTag, thumbnail } from './parts.js';
import { android } from './phone.js';
import { act, actionsFor, pickedEntries } from './quick-actions.js';
import { isInLibrary } from './route.js';
import { buildIndex, excerpt, search } from './search.js';
import { marked, openSeek, reason, seekBox } from './seek.js';
import { adding } from './sends.js';

/** @type {ReturnType<typeof buildIndex>} */
let index;
/** @type {Entry[] | undefined} */
let indexed;
/** @type {(() => void) | null} */
export let refreshResults = null;
// La recherche ouverte depuis la bibliothèque s'y referme.
export let openedFromHome = false;

const MAX_FOUND = 20;
const MAX_LATEST = 8;
/**
 * La recherche garde le choix fait dans la bibliothèque, et le montre pour qu'on puisse le retirer.
 * @param {string} query
 */
const found = (query) => search(currentIndex(), query, MAX_FOUND, isByChosen);
const latest = () => source.state.entries.filter(isByChosen).slice(0, MAX_LATEST);
/** @param {() => void} removed */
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
  /** @type {Map<string, number>} */
  const counts = new Map();
  for (const entry of source.state.entries) {
    for (const term of new Set(entry.search_terms.map((value) => value.toLowerCase()))) {
      if (term.includes(' ') && term.length < 28) counts.set(term, (counts.get(term) ?? 0) + 1);
    }
  }
  return [...counts].sort((left, right) => right[1] - left[1]).slice(0, 4).map(([term]) => term);
};

/**
 * Android n'ouvre pas le clavier quand la page choisit elle-même le champ. La seconde
 * demande sert si le champ n'était pas encore prêt à la première.
 * @param {HTMLInputElement} input
 */
export const startTyping = (input) => {
  input.focus({ preventScroll: true });
  input.select();
  if (!android) return;
  android.showKeyboard();
  setTimeout(() => document.activeElement === input && /** @type {AndroidBridge} */ (android).showKeyboard(), 120);
};

/** @param {MouseEvent} event */
const closeFinder = (event) => {
  if (!openedFromHome) return;
  event.preventDefault();
  history.back();
};

export const finder = () => {
  const results = h('div', { class: 'results' });
  const count = h('p', { class: 'sr', role: 'status' });
  const show = () => {
    const asked = ui.query.trim();
    /** @type {(Partial<ReturnType<typeof found>[number]> & { entry: Entry })[]} */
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
    onkeydown: /** @param {KeyboardEvent} event */ (event) => {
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
  actions: /** @param {Entry} entry */ (entry) => actionsFor({ entry }).filter(({ id, key }) => key && id !== 'pictures'),
  picks: () => pickedEntries().length,
  isPicked: /** @param {Entry} entry */ (entry) => ui.picked.has(entry.id),
});

export const openFinder = () => {
  adding?.close();
  if (compact.matches) {
    location.hash = '#/recherche';
    showRoute();
    return;
  }
  if (seeking) return;
  /** @type {HTMLDialogElement} */ (document.querySelector('.viewer[open]'))?.close();
  const closed = (/** @type {string} */ query) => {
    ui.query = query;
    setSeeking(null);
  };
  /**
   * @param {Entry} entry
   * @param {HTMLElement} preview
   */
  const open = async (entry, preview) => {
    const start = preview.querySelector('.picture img')?.getBoundingClientRect();
    /** @type {ReturnType<typeof openSeek> | null} */ (seeking)?.close();
    location.hash = entryLink(entry);
    showRoute();
    // L'image de l'aperçu rejoint la fiche, une fois son adresse connue.
    await source.thumbnail(entry);
    const cover = /** @type {HTMLImageElement | null} */ (document.querySelector('.card .cover img.thumb'));
    if (start && cover) fly(start, cover);
  };
  /**
   * @param {string} id
   * @param {Entry} entry
   * @param {{ button: HTMLElement | null, from: Element | null }} options
   */
  const run = (id, entry, options) => {
    if (id === 'note') /** @type {ReturnType<typeof openSeek> | null} */ (seeking)?.close(true);
    return act(id, { entry }, /** @type {Parameters<typeof act>[2]} */ ({ ...options, all: true }));
  };
  setSeeking(openSeek({ ...seekTools(), open, run }, ui.query, closed));
};

// La recherche seule, dans la petite fenêtre qu'un raccourci du bureau ouvre. Sans cette
// fenêtre, dans un navigateur, elle reste une page.
const smallWindow = () => globalThis.webkit?.messageHandlers?.mnesie;
export const aloneFinder = () => {
  const goTo = (/** @type {string} */ address) => (smallWindow() ? /** @type {NonNullable<ReturnType<typeof smallWindow>>} */ (smallWindow()).postMessage(address) : (location.hash = address));
  const leave = () => {
    ui.picked.clear();
    // Sans adresse à montrer, la fenêtre s'efface.
    smallWindow()?.postMessage('');
  };
  /**
   * @param {string} id
   * @param {Entry} entry
   * @param {{ button: HTMLElement | null, from: Element | null }} options
   */
  const run = (id, entry, options) => (id === 'note' ? goTo(`#/noter/${entry.id}`) : act(id, { entry }, /** @type {Parameters<typeof act>[2]} */ ({ ...options, all: true })));
  setSeeking(seekBox({ ...seekTools(), open: /** @param {Entry} entry */ (entry) => goTo(entryLink(entry)), run, leave }, { query: ui.query, alone: true }));
  return /** @type {ReturnType<typeof seekBox>} */ (seeking).box;
};

export const forgetResults = () => {
  refreshResults = null;
};

/** @param {boolean} isFromHome */
export const setOpenedFromHome = (isFromHome) => {
  openedFromHome = isFromHome;
};
