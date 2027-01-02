// Ajouter un lien : une fenêtre sur le PC, une feuille qui sort du bouton + sur le téléphone.
// Elle montre ce qui est en cours et ce qui a échoué, jamais d'historique.
import { closeOnBack } from './actions.js';
import { h, icon, keys, progress } from './dom.js';
import { webLink } from './entry.js';
import { fold, resettle, swellFrom, unroll, wantsMotion } from './motion.js';
import { android } from './phone.js';

const CLOSING = 110;
const KNOWN = 'Déjà dans ta bibliothèque';
const GROUPS = /** @type {const} */ (['En cours', 'Ajoutés', KNOWN, 'Pas ajoutés']);
export const day = new Intl.DateTimeFormat('fr', { day: 'numeric', month: 'long' });

/** @type {Partial<Record<Send['state'], [string, number]>>} */
export const SEND_STATES = {
  waiting_network: ['En attente du réseau', 0.05],
  waiting_laptop: ['En attente du PC', 0.1],
  queued: ["Dans la file d'attente", 0.1],
  capturing: ['Capture en cours', 0.35],
  describing: ['Description des images', 0.75],
};

/** @type {Record<string, string>} */
const CAPTURE_FAILURES = {
  web_private_target_refused: "Cette adresse n'est pas publique.",
  web_not_a_page: 'Cette adresse mène à un fichier, pas à une page web.',
  web_dns_resolution_failed: 'Le site est introuvable.',
  web_navigation_failed: "Le site n'a pas donné la page.",
};
/**
 * Le PC envoie déjà une phrase en français quand il connaît la cause.
 * @param {Pick<Send, 'error'>} send
 */
export const failureText = ({ error }) => {
  // Entre parenthèses, l'erreur de l'outil sert au diagnostic.
  const message = (error?.message ?? '').replace(/ \(ERROR:.*\)$/s, '');
  if (/^(YouTube|Sur YouTube,|Ce|Ces|Cet|Cette|Le|La|Les|Mnésie|Scriptor) .+\.$/.test(message)) return message;
  if (CAPTURE_FAILURES[/** @type {string} */ (error?.code)]) return CAPTURE_FAILURES[/** @type {string} */ (/** @type {NonNullable<Send['error']>} */ (error).code)];
  if (/private|login|not available|unavailable|empty media response|404/i.test(message)) return 'Post privé ou supprimé.';
  if (/derive|remote model|description/i.test(`${error?.code ?? ''} ${message}`)) return "La description n'a pas abouti.";
  return "La capture n'a pas abouti.";
};

/**
 * « exemple.fr/page » est complété ; un texte sans adresse est refusé.
 * @param {string} text
 */
const typedLink = (text) => (/\s/.test(text) ? null : /^https?:/i.test(text) ? webLink(text) : /^[\w-]+(\.[\w-]+)+([/?#]|$)/.test(text) ? webLink(`https://${text}`) : null);

/**
 * Envoyé de nouveau : sa fiche est là, même avant la réponse du PC.
 * @param {Send} send
 * @param {Entry | undefined} entry
 */
const isKept = (send, entry) => send.state === 'known' || Boolean(send.known && entry && send.state !== 'failed');

/**
 * Un dépôt de plusieurs fichiers ne fait qu'un job.
 * @param {Send} send
 */
const idOf = (send) => send.id ?? `${send.job_id}-${send.position}`;

/**
 * Ouvre la fenêtre. `tools` : `sends`, `entryOf`, `thumbnail`, `send`, `retry`, `forget`, `open`, `offer`,
 * et `takesFiles` quand la fenêtre reçoit des fichiers.
 * `isPhone` : en feuille, depuis `button`. `typing` : prêt à écrire. `closed` reçoit le texte en cours.
 * @param {{
 *   sends: () => Send[],
 *   entryOf: (send: Send) => Entry | undefined,
 *   thumbnail: (entry: Entry) => HTMLElement,
 *   send: (link: string) => Promise<unknown>,
 *   retry: (send: Send) => Promise<unknown>,
 *   forget: (send: Send) => Promise<unknown>,
 *   open: (entry: Entry) => void,
 *   offer: (entry: Entry) => any,
 *   takesFiles?: boolean,
 * }} tools
 * @param {{ isPhone: boolean, button?: () => HTMLElement | null, typing?: boolean, draft?: string, closed: (draft: string) => void }} options
 */
export const openAdder = (tools, { isPhone, button, typing, draft = '', closed }) => {
  // Ce qui aboutit pendant que la fenêtre est ouverte y reste, à portée de clic.
  /** @type {Set<string>} */
  const watched = new Set();
  const output = h('output', { class: 'failed', for: 'link' });
  const input = h('input', {
    id: 'link',
    type: 'text',
    inputmode: 'url',
    enterkeyhint: 'go',
    autocomplete: 'off',
    autocapitalize: 'off',
    spellcheck: 'false',
    placeholder: isPhone ? 'Colle un lien' : 'Colle un lien : reel, YouTube, page web',
    'aria-label': 'Ajouter un lien',
    value: draft,
  });
  const submit = h('button', { class: isPhone ? 'pill primary' : 'flat', type: 'submit', disabled: !draft.trim() }, 'Ajouter', !isPhone && keys('↵'));
  const list = h('div', { class: 'sentlist' });

  const showError = /** @param {string} text */ (text) => {
    output.textContent = text;
  };
  const add = /** @param {SubmitEvent} event */ async (event) => {
    event.preventDefault();
    const link = typedLink(input.value.trim());
    if (!link) {
      showError(input.value.trim() ? 'Colle une adresse web, par exemple https://exemple.fr/article.' : '');
      return;
    }
    submit.disabled = true;
    try {
      await tools.send(link);
      input.value = '';
    } catch (error) {
      showError(error.message);
      submit.disabled = false;
    }
  };
  input.addEventListener('input', () => {
    submit.disabled = !input.value.trim();
    showError('');
  });

  const act = /** @param {string} label @param {string} picture @param {() => Promise<unknown>} run @param {boolean} [text] */ (label, picture, run, text = false) => {
    const node = h(
      'button',
      {
        class: `flat ${text ? '' : 'only'}`,
        type: 'button',
        'aria-label': label,
        title: label,
        onclick: () => {
          node.disabled = true;
          run().catch((error) => {
            node.disabled = false;
            showError(error.message);
          });
        },
      },
      icon(picture, 14),
      text && h('span', {}, label),
    );
    return node;
  };
  const row = /** @param {Send} send */ (send) => {
    const entry = tools.entryOf(send);
    const name = entry?.title ?? send.title ?? (send.url ?? '').replace(/^https?:\/\/(www\.)?/, '').replace(/[/?]*(\?.*)?$/, '');
    const isFailed = send.state === 'failed';
    // Ce qui est envoyé deux fois mène à la fiche qu'il a déjà.
    const isKnown = isKept(send, entry);
    const isDone = isKnown || send.state === 'done';
    const [label, share] = isKnown ? [`Ajouté le ${day.format(/** @type {Entry} */ (entry).added_at * 1000)}`, 1] : (SEND_STATES[send.state] ?? ['Ajouté à ta bibliothèque', 1]);
    const content = [
      isDone && entry ? tools.thumbnail(entry) : h('span', { class: 'thumb missing' }, isFailed ? icon('cross') : isDone ? icon('check') : progress(share)),
      h('span', { class: 'grow' }, h('strong', { title: name }, name), h('span', { class: 'meta' }, isFailed ? failureText(send) : label)),
    ];
    const attributes = { 'data-move': idOf(send), 'data-state': send.state };
    if (isDone && entry) {
      return h('li', attributes, h('a', { class: 'sent', href: `#/reel/${entry.id}`, onclick: /** @param {MouseEvent} event */ (event) => (event.preventDefault(), leave(), tools.open(entry)) }, content, icon('forward', 13)), isKnown && tools.offer(entry));
    }
    return h(
      'li',
      attributes,
      h('div', { class: `sent ${isFailed ? 'bad' : ''}` }, content, isFailed && [send.url && act('Relancer', 'retry', () => tools.retry(send), !isPhone), act('Oublier cet envoi', 'cross', () => tools.forget(send))]),
    );
  };
  const draw = () => {
    const groups = Map.groupBy(tools.sends(), (send) => {
      if (SEND_STATES[send.state]) watched.add(idOf(send));
      if (isKept(send, tools.entryOf(send)) && (send.state === 'known' || watched.has(idOf(send)))) return KNOWN;
      return send.state === 'failed' ? 'Pas ajoutés' : SEND_STATES[send.state] ? 'En cours' : watched.has(idOf(send)) ? 'Ajoutés' : null;
    });
    const names = GROUPS.filter((name) => groups.has(name));
    list.replaceChildren(
      ...names.map((name) => h('section', {}, h('h3', { 'data-move': name }, name), h('ul', {}, /** @type {Send[]} */ (groups.get(name)).map(row)))),
      ...(isPhone && !names.length ? [h('p', { class: 'none', 'data-move': 'none' }, 'Tu peux aussi envoyer à Mnésie depuis le menu Partager.')] : []),
      ...(isPhone || !tools.takesFiles ? [] : [h('p', { class: 'none', 'data-move': 'none' }, icon('document', 14), "Tu peux aussi déposer des PDF, du Markdown ou du texte n'importe où dans la fenêtre.")]),
    );
  };

  const dialog = h(
    'dialog',
    { class: `adding ${isPhone ? 'choices' : 'over'}`, 'aria-label': 'Ajouter un lien' },
    h('form', { class: isPhone ? 'bar' : 'ask', novalidate: true, onsubmit: add }, icon('link', isPhone ? 17 : 18), input, submit),
    output,
    list,
  );
  let isClosed = false;
  const finish = () => {
    if (isClosed) return false;
    isClosed = true;
    closed(input.value);
    return true;
  };
  const back = isPhone ? closeOnBack(dialog) : null;
  // La fiche ouverte prend la place de l'étape que le geste retour aurait refermée.
  const leave = () => {
    back?.keep();
    dialog.close();
  };
  dialog.addEventListener('close', () => {
    if (finish() || isPhone) fold(dialog, isPhone ? button?.() : null);
    else dialog.remove();
  });
  const close = () => {
    if (isPhone || !wantsMotion()) {
      dialog.close();
      return;
    }
    if (!finish()) return;
    dialog.classList.add('leaving');
    setTimeout(() => dialog.close(), CLOSING);
  };
  dialog.addEventListener('cancel', (event) => {
    event.preventDefault();
    close();
  });
  dialog.addEventListener('click', (event) => event.target === dialog && close());
  draw();
  document.body.append(dialog);
  // Ouverte pour regarder, elle n'appelle pas le clavier.
  dialog.setAttribute('tabindex', '-1');
  dialog.showModal();
  if (!typing) dialog.focus();
  if (typing) {
    input.focus({ preventScroll: true });
    input.select();
    android?.showKeyboard();
  }
  if (isPhone) swellFrom(dialog, button?.());
  else unroll(dialog);
  return { close, refresh: () => resettle(dialog, draw) };
};
