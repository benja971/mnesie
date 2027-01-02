// La note d'une fiche : ce qui est en cours de frappe, son enregistrement, et la dictée avant nettoyage.
import { toast } from './actions.js';
import { source } from './app-state.js';
import { h } from './dom.js';
import { keepShare } from './share-sheet.js';

/** @type {Map<string, string>} */
const drafts = new Map();

/** @param {Entry} entry */
export const noteOf = (entry) => drafts.get(entry.id) ?? entry.note;

/** @param {string} id */
const saveNote = async (id) => {
  const note = drafts.get(id);
  await source.annotate({ id }, { note });
  if (drafts.get(id) === note) drafts.delete(id);
};

const saveNotes = () => Promise.allSettled([...drafts.keys()].map(saveNote));

// Une note en cours de frappe part avant que la page s'efface. La fenêtre du PC attend `saveNotes`.
export const keepNotes = () => {
  globalThis.saveNotes = saveNotes;
  const keep = () => {
    saveNotes();
    keepShare();
  };
  window.addEventListener('pagehide', keep);
  document.addEventListener('visibilitychange', () => document.hidden && keep());
};

/**
 * Ce que la personne a dit, avant le nettoyage de sa note.
 * @param {Entry} entry
 */
const dictated = (entry) => {
  const { state, original } = /** @type {{ state?: string, original?: string }} */ (entry.dictation ?? {});
  if (state === 'waiting') return h('p', { class: 'muted' }, 'Ta dictée sera nettoyée par ton PC.');
  if (state !== 'tidied' || original === entry.note) return null;
  const restore = async () => {
    button.disabled = true;
    // Ouvert, ce bloc retiendrait la mise à jour de la fiche.
    /** @type {HTMLDetailsElement} */ (button.closest('details')).open = false;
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

/** @param {Entry} entry */
export const noteField = (entry) => {
  const saved = h('span', { class: 'saved', role: 'status' });
  const field = h('textarea', {
    class: 'field',
    id: 'note',
    rows: 2,
    maxlength: 2000,
    placeholder: 'Pourquoi tu le gardes ?',
    value: drafts.get(entry.id) ?? entry.note ?? '',
  });
  /** @type {number | undefined} */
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
