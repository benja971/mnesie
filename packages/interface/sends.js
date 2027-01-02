// Les Envois : la fenêtre qui ajoute un lien et les suit, et les fichiers déposés.
import { openAdder } from './adder.js';
import { compact, seeking, showRoute, source, ui } from './app-state.js';
import { refusal } from './drop.js';
import { entryLink, thumbnail } from './parts.js';
import { REREAD_HINT, rereadOffer } from './reread.js';
import { additions } from './status.js';

// La fenêtre qui ajoute un lien, quand elle est ouverte.
/** @type {ReturnType<typeof openAdder> | null} */
export let adding = null;

/** @param {{ entry_id?: string | null, capture_id?: string | null }} send */
const entryOf = (send) =>
  source.state.entries.find((entry) => entry.id === send.entry_id || (send.capture_id && entry.capture_id === send.capture_id));

// Ce que les Envois ne disent pas d'un dépôt : fichiers refusés, déjà présents, ou en cours
// de copie. Ces lignes partent avec la fenêtre.
/** @type {Send[]} */
let aside = [];

/**
 * @param {string} name
 * @param {string} message
 * @returns {Send & { id: string }}
 */
const refusedFile = (name, message) => ({ id: crypto.randomUUID(), title: name, state: 'failed', error: { message } });

/** @param {{ name: string, size?: number, isFolder?: boolean }[]} files */
export const dropFiles = async (files) => {
  const messages = files.map(refusal);
  const ranks = messages.flatMap((message, rank) => (message ? [] : [rank]));
  /** @type {(Send & { id: string })[]} */
  const copying = ranks.map((rank) => ({ id: crypto.randomUUID(), title: files[rank].name, state: 'queued' }));
  aside = [...copying, ...files.flatMap(({ name }, rank) => (messages[rank] ? [refusedFile(name, /** @type {string} */ (messages[rank]))] : [])), ...aside];
  const show = () => (adding ? adding.refresh() : showAdder());
  show();
  if (!ranks.length) return;
  /** @type {(Send & { id: string })[]} */
  let news;
  try {
    const answers = await /** @type {Exclude<Source['sendFiles'], false | null | undefined>} */ (source.sendFiles)(ranks);
    aside = aside.filter((send) => !copying.includes(/** @type {Send & { id: string }} */ (send)));
    // La fiche d'un fichier déjà présent doit être lue avant d'y mener.
    await /** @type {() => Promise<void>} */ (source.reload)();
    news = answers.flatMap(({ name, state, entry_id: id, reason }) => {
      if (state === 'refused') return [refusedFile(name, /** @type {string} */ (reason))];
      return state === 'known' && entryOf({ entry_id: id }) ? [{ id: `known-${id}`, state, entry_id: id }] : [];
    });
  } catch (error) {
    aside = aside.filter((send) => !copying.includes(/** @type {Send & { id: string }} */ (send)));
    news = copying.map(({ title }) => refusedFile(/** @type {string} */ (title), error.message));
  }
  const ids = new Set(news.map(({ id }) => id));
  aside = [...new Map(news.map((send) => [send.id, send])).values(), ...aside.filter(({ id }) => !ids.has(/** @type {string} */ (id)))];
  // Refermée pendant la copie, la fenêtre ne revient que pour ce qui n'est pas ajouté.
  if (adding || news.length) show();
};

/** @param {string} link */
const sendLink = async (link) => {
  const known = await source.send(link);
  // Le téléphone, lui, le dit dans son Envoi.
  if (source.state.kind !== 'laptop' || !known || !entryOf({ entry_id: known })) return;
  const id = `known-${known}`;
  aside = [{ id, state: 'known', entry_id: known }, ...aside.filter((send) => send.id !== id)];
  adding?.refresh();
};

/** @param {{ typing?: boolean }} [options] */
export const showAdder = ({ typing = false } = {}) => {
  if (adding) return;
  seeking?.close?.(true);
  /** @type {HTMLDialogElement} */ (document.querySelector('.viewer[open]'))?.close();
  const isPhone = compact.matches;
  adding = openAdder(
    {
      takesFiles: Boolean(source.sendFiles),
      sends: () => [...aside, ...additions()],
      offer: /** @param {Entry} entry */ (entry) => rereadOffer(source, entry, REREAD_HINT),
      entryOf,
      thumbnail,
      send: sendLink,
      retry: /** @param {Send} send */ (send) => source.retry(send),
      forget: /** @param {Send} send */ async (send) => {
        if (!aside.includes(send)) return source.forget(send);
        aside = aside.filter((other) => other !== send);
        /** @type {NonNullable<typeof adding>} */ (adding).refresh();
      },
      open: /** @param {Entry} entry */ (entry) => {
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
      closed: /** @param {string} draft */ (draft) => {
        ui.link = draft;
        adding = null;
        aside = [];
      },
    },
  );
};
