// Les assistants branchés sur la bibliothèque, ce qu'ils ont le droit de faire, et leurs sessions.
import { copyText, toast } from './actions.js';
import { h, icon } from './dom.js';
import { plural } from './entry.js';

const COMMANDS = [
  ['Claude Code', 'claude mcp add --scope user mnesie -- mnesie mcp'],
  ['Codex', 'codex mcp add mnesie -- mnesie mcp'],
  ['Un autre assistant', 'mnesie mcp'],
];
const REMOVALS = { claude: 'claude mcp remove --scope user mnesie', codex: 'codex mcp remove mnesie' };
const RIGHTS = [
  ['search', 'Chercher et lire tes fiches', 'De lui-même'],
  ['plus', 'Ajouter une note ou un lien', 'De lui-même, signé de son nom'],
  ['note', 'Modifier une fiche', 'À ta demande'],
  ['remove', 'Supprimer une fiche', 'Après ta confirmation'],
];
const TRY = 'Retrouve dans Mnésie le reel avec un seul grand chiffre.';

const hour = new Intl.DateTimeFormat('fr', { hour: '2-digit', minute: '2-digit' });
/** @param {number} seconds */
const at = (seconds) => hour.format(seconds * 1000);
/** @param {Session} session */
const lasted = ({ started_at: from, ended_at: to }) => {
  const minutes = Math.max(1, Math.round((/** @type {number} */ (to) - from) / 60));
  return minutes < 60 ? `${minutes} min` : `${Math.floor(minutes / 60)} h ${String(minutes % 60).padStart(2, '0')}`;
};

const ACTIONS = [
  ['added', 'Ajoutée'],
  ['edited', 'Modifiée'],
  ['read', 'Lue'],
];
/**
 * @param {number} count
 * @param {string} singular
 */
const several = (count, singular) => `${plural(count, 'fiche')} ${singular}${count > 1 ? 's' : ''}`;

// Un client se présente sous son nom affiché ou son nom technique : « Claude Code », « claude-code ».
/** @param {string} name */
const plain = (name) => name.toLowerCase().replace(/[^a-z]/g, '');
/**
 * @param {Session} session
 * @param {{ name: string }} assistant
 */
const isFrom = (session, assistant) => plain(session.assistant).startsWith(plain(assistant.name));

/** @param {Session} session */
export const isLive = (session) => session.ended_at === null;

/**
 * @param {string} text
 * @param {string} said
 */
const copy = async (text, said) => {
  try {
    await copyText(text);
    toast(said);
  } catch (error) {
    toast(`Pas copié : ${error.message}`, { failed: true });
  }
};

/** @param {string[]} command */
const command = ([name, text]) =>
  h(
    'li',
    { class: 'command' },
    h('span', {}, name),
    h('div', {}, h('code', {}, text), h('button', { class: 'round', type: 'button', 'aria-label': `Copier la commande pour ${name}`, title: 'Copier', onclick: () => copy(text, 'Commande copiée') }, icon('copy', 14))),
  );

/**
 * Ce que l'écran prend à l'app : `source`, `dayGroup`, `thumbnail`, `entryLink`, `laptopStatus` et `rerender`.
 * @param {{
 *   source: Source,
 *   dayGroup: (seconds: number) => string,
 *   thumbnail: (entry: Entry) => HTMLElement,
 *   entryLink: (entry: Entry) => string,
 *   laptopStatus: () => string,
 *   rerender: () => void,
 *   opened: Set<string>,
 *   isApart: boolean,
 * }} app
 */
export const assistantParts = ({ source, dayGroup, thumbnail, entryLink, laptopStatus, rerender, opened, isApart }) => {
  const { known, sessions } = source.state.assistants;
  const isPc = source.state.kind === 'laptop';
  const connected = known.filter((assistant) => assistant.is_connected);
  const live = sessions.filter(isLive);
  const past = sessions.filter((session) => !isLive(session));
  const latest = /** @param {Session} session */ (session) => `${dayGroup(session.started_at).toLowerCase()}, ${at(session.started_at)}`;

  // `change` rend une promesse. Le bouton reprend son texte si elle échoue.
  /** @type {(button: HTMLButtonElement, change: () => Promise<unknown>, words: { said: string, failure: string, advice: string }) => Promise<void>} */
  const act = async (button, change, { said, failure, advice }) => {
    const text = button.textContent;
    button.disabled = true;
    button.ariaBusy = 'true';
    button.textContent = 'Un instant…';
    try {
      await change();
      toast(said);
      rerender();
    } catch (error) {
      button.disabled = false;
      button.ariaBusy = null;
      button.textContent = text;
      toast(`${failure} : ${error.message}. ${advice}`, { failed: true });
    }
  };
  const connect = /** @param {{ id: string, name: string }} assistant */ ({ id, name }) => /** @param {{ currentTarget: HTMLButtonElement }} event */ (event) => act(event.currentTarget, () => /** @type {LaptopSource} */ (source).connectAssistant(id), { said: `${name} est connecté`, failure: 'Pas connecté', advice: 'Essaie avec la commande, plus bas.' });
  const disconnect = /** @param {{ id: string, name: string }} assistant */ ({ id, name }) => /** @param {{ currentTarget: HTMLButtonElement }} event */ ({ currentTarget: button }) => {
    if (button.dataset.sure) {
      // Un serveur MCP déjà lancé reste à la session qui l'a ouvert.
      const said = `${name} est déconnecté. Une session déjà ouverte garde l'accès jusqu'à sa fermeture.`;
      return act(button, () => /** @type {LaptopSource} */ (source).disconnectAssistant(id), { said, failure: 'Pas déconnecté', advice: `Essaie « ${REMOVALS[/** @type {keyof typeof REMOVALS} */ (id)]} ».` });
    }
    button.dataset.sure = 'true';
    button.textContent = 'Confirmer';
  };

  const stateOf = /** @param {Assistants['known'][number]} assistant */ (assistant) => {
    const count = live.filter((session) => isFrom(session, assistant)).length;
    const place = assistant.is_connected ? 'Connecté' : assistant.is_installed ? 'Installé sur ce PC' : 'Pas installé sur ce PC';
    return count ? `${place} · ${plural(count, 'session')} en cours` : place;
  };

  const assistantRow = /** @param {Assistants['known'][number]} assistant */ (assistant) => {
    // Un seul bouton plein à l'écran : le premier assistant à brancher.
    const isFirst = !connected.length && known.find((other) => other.is_installed) === assistant;
    const button = assistant.is_connected
      ? h('button', { class: 'pill', type: 'button', 'data-id': `assistant-${assistant.id}`, onclick: disconnect(assistant) }, 'Déconnecter')
      : assistant.is_installed && h('button', { class: `pill ${isFirst ? 'primary' : ''}`, type: 'button', 'data-id': `assistant-${assistant.id}`, onclick: connect(assistant) }, 'Connecter');
    return h(
      'li',
      {},
      h('span', { class: `badge ${assistant.is_connected ? 'on' : ''}` }, icon('assistant', 17)),
      h('span', { class: 'grow' }, h('strong', {}, assistant.name), h('span', { class: 'meta' }, stateOf(assistant))),
      isPc && button,
    );
  };

  const traces = /** @param {Session} session */ (session) =>
    ACTIONS.flatMap(([action, label]) =>
      session.records
        .filter((record) => record.action === action)
        .map(({ entry_id: id }) => ({ label, isNew: action === 'added', entry: source.state.entries.find((entry) => entry.id === id) })),
    );

  const sessionRow = /** @param {Session} session */ (session) => {
    const { id, folder, assistant, started_at: from, searches, records } = session;
    const count = /** @param {string} action */ (action) => records.filter((record) => record.action === action).length;
    const did = [searches.length && plural(searches.length, 'recherche'), count('read') && several(count('read'), 'lue'), count('edited') && several(count('edited'), 'modifiée')].filter(Boolean).join(', ');
    const isIdle = !searches.length && !records.length;
    const when = isLive(session) ? `depuis ${at(from)}` : `${at(from)}, ${lasted(session)}`;
    const line = [
      h('i', { class: `pulse ${isLive(session) ? 'live' : ''}` }),
      h('span', { class: 'grow' }, h('strong', {}, folder ?? assistant), h('span', { class: 'meta' }, folder ? `${assistant} · ${when}` : when), (did || isIdle) && h('span', { class: 'meta' }, did || "Rien demandé pour l'instant")),
      count('added') > 0 && h('span', { class: 'tag new' }, plural(count('added'), 'ajout')),
    ];
    if (isIdle) return h('div', { class: 'session' }, h('div', { class: 'line' }, line));
    const found = traces(session);
    const missing = found.filter(({ entry }) => !entry).length;
    const node = h(
      'details',
      { class: 'session', open: opened.has(id), ontoggle: () => (/** @type {HTMLDetailsElement} */ (node).open ? opened.add(id) : opened.delete(id)) },
      h('summary', { class: 'line' }, line, icon('down', 13)),
      h(
        'div',
        { class: 'traces' },
        searches.length > 0 && h('p', {}, h('span', {}, 'A cherché '), searches.map((words, rank) => [rank > 0 && ', ', h('q', {}, words)])),
        h('ul', {}, found.filter(({ entry }) => entry).map(({ entry, label, isNew }) => h('li', {}, h('a', { href: entryLink(/** @type {Entry} */ (entry)) }, thumbnail(/** @type {Entry} */ (entry)), h('span', { class: 'grow' }, /** @type {Entry} */ (entry).title), h('span', { class: `tag ${isNew ? 'new' : ''}` }, label))))),
        // Un lien ajouté se lit en quelques minutes ; une fiche peut aussi être retirée depuis.
        missing > 0 && h('p', { class: 'muted' }, `${plural(missing, 'fiche')} ${missing > 1 ? 'absentes' : 'absente'} de la bibliothèque.`),
      ),
    );
    return node;
  };

  const groups = /** @type {[string, Session[]][]} */ ([...(live.length ? [['En ce moment', live]] : []), ...Map.groupBy(past, (session) => dayGroup(session.started_at))]);
  const noSession = h('div', { class: 'none' }, h('p', {}, 'Aucune session pour le moment. Ouvre-en une nouvelle, puis demande par exemple :'), h('button', { class: 'try', type: 'button', onclick: () => copy(TRY, 'Phrase copiée') }, h('span', {}, `«\u00a0${TRY}\u00a0»`), icon('copy', 14)));

  const isAway = !isPc && !connected.length;
  const hasAny = connected.length > 0 || sessions.length > 0;
  const who = () =>
    h(
      'section',
      { class: 'who' },
      h('h2', { class: hasAny && 'only-pc' }, connected.length ? 'Tes assistants' : 'Partage ta mémoire avec ton assistant'),
      h('p', {}, connected.length ? 'Ils cherchent dans tes fiches, et y ajoutent ce qui te resservira.' : 'Il cherche dans ce que tu as gardé, et y ajoute ce qui te resservira.'),
      isAway
        ? h('p', { class: 'where' }, icon('laptop', 18), h('span', {}, 'Ça se branche sur ton PC, là où sont tes fiches. Ouvre-y les Paramètres de Mnésie, puis «\u00a0Assistants\u00a0». Tu suivras ses sessions ici.'))
        : h('ul', {}, (isPc ? known : connected).map(assistantRow)),
      // Une session se suit, elle ne se règle pas : ici, seulement le chemin qui y mène.
      isApart &&
        hasAny &&
        h(
          'a',
          { class: 'toward', href: '#/sessions' },
          h('i', { class: `pulse ${live.length ? 'live' : ''}` }),
          h('span', { class: 'grow' }, live.length ? `${plural(live.length, 'session')} en cours` : past.length ? `Dernière session : ${latest(past[0])}` : 'Aucune session pour le moment'),
          h('span', { class: 'see' }, 'Voir les sessions'),
          icon('forward', 13),
        ),
      !isPc && !isAway && h('p', { class: 'muted' }, `${laptopStatus()}. Pour connecter ou déconnecter un assistant, passe par le PC.`),
      isPc &&
        h(
          'details',
          { class: 'byhand', open: opened.has('commands'), ontoggle: /** @param {{ target: HTMLDetailsElement }} event */ (event) => (event.target.open ? opened.add('commands') : opened.delete('commands')) },
          h('summary', {}, 'Connecter avec une commande'),
          h('ul', {}, COMMANDS.map(command)),
        ),
    );
  const may = () =>
    h(
      'section',
      { class: 'may' },
      h('h3', {}, "Ce qu'un assistant peut faire"),
      h('ul', {}, RIGHTS.map(([picture, what, when]) => h('li', {}, icon(picture), h('span', { class: 'grow' }, what), h('span', { class: 'when' }, when)))),
      h('p', { class: 'muted' }, "Les fiches et les images qu'il lit partent vers son modèle, chez Anthropic pour Claude Code. Il ne reçoit rien d'autre."),
    );
  const journal = /** @param {{ isTitled: boolean }} options */ ({ isTitled }) =>
    hasAny && h('section', { class: 'sessions' }, isTitled && h('h2', {}, 'Sessions'), !groups.length && noSession, groups.map(([name, list]) => [h('h3', {}, name), list.map(sessionRow)]));
  return { who, may, journal };
};
