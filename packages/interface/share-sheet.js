// La feuille qui s'ouvre après un partage sur le téléphone : la note, le thème, puis « Terminé ».
import { toast } from './actions.js';
import { day as fullDay } from './adder.js';
import { source } from './app-state.js';
import { h, icon } from './dom.js';
import { entryLink } from './parts.js';
import { android } from './phone.js';
import { REREAD_HINT, rereadOffer } from './reread.js';
import { tidySetting, wantsTidy } from './tidy.js';

// Envoie ce qui a changé sur la feuille de partage ouverte, si elle l'est.
let saveShare = async () => {};

// Sans « Terminé », la note part quand même : app quittée, geste retour, autre partage.
export const keepShare = () => saveShare().catch((error) => toast(`Note pas enregistrée : ${error.message}`, { failed: true }));

/** @param {string} id */
export const shareSheet = (id) => {
  const send = source.state.sends.find((candidate) => candidate.id === id);
  const kept = /** @type {Entry | undefined} */ (send?.known && source.state.entries.find((entry) => entry.id === send.entry_id));
  /** @type {string | null} */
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
  /** @type {{ note: string, theme: string | null, dictated?: boolean }} */
  let saved = { note: kept?.note ?? '', theme: kept?.theme ?? null };
  saveShare = async () => {
    const before = saved;
    const written = { note: note.value.trim(), theme: theme ?? before.theme, dictated: wantsTidy() };
    const isNewNote = written.note !== before.note || (before.dictated ?? written.dictated) !== written.dictated;
    const change = /** @type {Change} */ ({ ...(isNewNote && { note: written.note, ...(written.note && written.dictated && { dictated: true }) }), ...(written.theme !== before.theme && { theme: written.theme }) });
    if (!Object.keys(change).length) return;
    saved = { ...written, dictated: isNewNote ? written.dictated : before.dictated };
    try {
      await (kept ? source.annotate(kept, change, id) : /** @type {NonNullable<Source['annotateShare']>} */ (source.annotateShare)(id, change));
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
