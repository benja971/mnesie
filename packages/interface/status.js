// Où en est Mnésie, en quelques mots : le PC, les Envois, les assistants, l'IA et le modèle de transcription.
import { SEND_STATES } from './adder.js';
import { DEVICE, source } from './app-state.js';
import { isLive } from './assistants.js';
import { moment } from './dates.js';
import { h, icon, progress } from './dom.js';
import { plural } from './entry.js';

// Une relecture se suit dans sa fiche : elle n'ajoute rien à la bibliothèque.
export const additions = () => source.state.sends.filter((send) => !send.is_reread);
export const inProgress = () => additions().filter((send) => SEND_STATES[send.state]);
// Un lien illisible ne se relance pas : il ne reste pas « à revoir ».
export const failed = () => additions().filter((send) => send.state === 'failed' && send.url);
export const sendSummary = () =>
  [
    inProgress().length && `${inProgress().length} en cours`,
    failed().length && `${failed().length} à revoir`,
  ]
    .filter(Boolean)
    .join(', ');

export const helpers = () => source.state.assistants.known.filter((assistant) => assistant.is_connected);
export const liveSessions = () => source.state.assistants.sessions.filter(isLive);

export const laptopStatus = () => {
  const { kind, online, revoked, heardAt, failure, receiving, entries } = source.state;
  if (kind === 'laptop') return online ? (failure ? 'Lecture impossible' : 'Tout est sur ce PC') : 'Mnésie est arrêtée';
  if (revoked) return `${DEVICE.This} n'est plus appairé`;
  if (receiving) return `Réception : ${plural(entries.length, 'fiche')}`;
  const heard = heardAt ? `Reçu du PC : ${moment(heardAt).toLowerCase()}` : 'Aucune nouvelle du PC';
  return online ? heard : `Hors ligne. ${heard}`;
};

// Ce que Mnésie prépare toute seule après l'installation, sans rien bloquer.
export const modelNotice = () => {
  const model = source.state.setup?.model;
  if (!model || model.state === 'ready') return null;
  const [picture, text] =
    model.state === 'failed'
      ? [icon('clock'), `Les vidéos attendent leur transcription : ${model.message}. Mnésie réessaie toute seule.`]
      : [progress(model.percent / 100), `Mnésie télécharge de quoi transcrire les vidéos : ${model.percent} % de ${Math.round(model.total_bytes / 1e6)} Mo. Tu peux déjà t'en servir, leurs paroles arriveront ensuite.`];
  return h('p', { class: 'banner', role: 'status' }, picture, h('span', {}, text));
};

/** `undefined` : le PC ne l'a pas encore dit à ce téléphone. */
export const knownAi = () => (source.state.setup ? source.state.setup.ai.current : source.state.ai);
