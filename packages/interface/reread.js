// Relire une page web déjà gardée : la demander, suivre la lecture, retrouver l'ancienne version.
import { SEND_STATES, day, failureText } from './adder.js';
import { h, icon } from './dom.js';
import { kindOf, webLink } from './entry.js';

const fullDate = new Intl.DateTimeFormat('fr', { day: 'numeric', month: 'long', year: 'numeric' });
// L'année ne compte que pour une vieille version.
/** @param {number} seconds */
const date = (seconds) => {
  const at = new Date(seconds * 1000);
  return (at.getFullYear() === new Date().getFullYear() ? day : fullDate).format(at);
};

const time = new Intl.DateTimeFormat('fr', { hour: 'numeric', minute: '2-digit' });

/**
 * @param {Source} source
 * @param {Entry} entry
 */
export const canReread = (source, entry) => Boolean(/** @type {Source['reread'] | undefined} */ (source.reread) && kindOf(entry) === 'page' && webLink(entry.url));

/**
 * La dernière relecture demandée pour cette fiche.
 * @param {Source} source
 * @param {Entry} entry
 */
const lastReread = (source, entry) =>
  source.state.sends
    .filter((send) => send.is_reread && send.entry_id === entry.id)
    .reduce(/** @param {Send | null} last */ (last, send) => (last && /** @type {number} */ (last.sent_at) >= /** @type {number} */ (send.sent_at) ? last : send), null);

/** @type {Partial<Record<Send['state'], string>>} */
const WAITING = { waiting_network: 'La relecture partira dès le retour du réseau.', waiting_laptop: 'La relecture attend ton PC.' };

/**
 * @param {Source} source
 * @param {Entry} entry
 * @param {string} [hint]
 * @returns {{ text: string, isActive?: boolean, isFailed?: boolean }}
 */
const outcome = (source, entry, hint) => {
  const send = lastReread(source, entry);
  if (!send) return { text: hint ?? `Lue le ${date(entry.captured_at)}.` };
  if (SEND_STATES[send.state]) return { text: WAITING[send.state] ?? 'Relecture en cours…', isActive: true };
  if (send.state === 'failed') return { text: `Pas relue : ${failureText(send)} Ta fiche n'a pas changé.`, isFailed: true };
  if (send.capture_id && send.capture_id !== entry.capture_id) return { text: 'La page a changé. Sa nouvelle description arrive.' };
  if (/** @type {number} */ (send.sent_at) > entry.captured_at) return { text: `Relue le ${date(/** @type {number} */ (send.sent_at))} : le texte n'a pas changé.` };
  return { text: `Relue le ${date(entry.captured_at)} : le texte avait changé.` };
};

/**
 * Le bouton, et où en est la dernière demande. `hint` remplace la date tant que rien n'est demandé.
 * @param {Source} source
 * @param {Entry} entry
 * @param {string} [hint]
 */
export const rereadOffer = (source, entry, hint) => {
  if (!canReread(source, entry)) return null;
  const { text, isActive, isFailed } = outcome(source, entry, hint);
  const note = h('p', { class: 'muted', role: 'status' }, text);
  const button = h(
    'button',
    {
      class: 'pill',
      type: 'button',
      disabled: Boolean(isActive),
      'data-id': `reread-${entry.id}`,
      onclick: async () => {
        button.disabled = true;
        try {
          await source.reread(entry);
          note.textContent = outcome(source, entry, hint).text;
        } catch (error) {
          button.disabled = false;
          note.textContent = `Pas demandé : ${error.message}`;
        }
      },
    },
    icon('retry', 13),
    isFailed ? 'Réessayer' : 'Relire la page',
  );
  return h('div', { class: 'reread' }, button, note);
};

/** @param {NonNullable<Entry['earlier']>[number]} earlier */
const version = ({ captured_at: at, summary, points, text }) =>
  h(
    'details',
    { class: 'read' },
    h('summary', {}, icon('down', 12), `Version d'avant, lue le ${date(at)} à ${time.format(at * 1000)}`),
    summary && h('p', { class: 'strong' }, summary),
    points.length > 0 && h('ul', {}, points.map((point) => h('li', {}, point))),
    text && h('p', {}, text),
  );

/**
 * @param {Source} source
 * @param {Entry} entry
 */
export const versionsBlock = (source, entry) => {
  const offer = rereadOffer(source, entry);
  const earlier = entry.earlier ?? [];
  return (offer || earlier.length > 0) && h('section', { class: 'block versions' }, h('h3', {}, 'Version de la page'), offer, earlier.map(version));
};

export const REREAD_HINT = "Si elle a changé, l'ancienne version reste dans la fiche.";
