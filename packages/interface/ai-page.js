// Page IA des Paramètres : brancher l'IA de son choix, l'essayer, et voir ce qui part chez elle.
import { copyText, toast } from './actions.js';
import { h, icon } from './dom.js';
import { isAgentNote, plural, whyUndescribed } from './entry.js';

/**
 * @typedef {Ai['service']} Service
 * @typedef {{ name: string, picture: string, about: string, advised?: { id: string, name: string, cost: string }, hint?: string, keys?: string, note?: string }} ServiceText
 * @typedef {{ state: 'running' | 'works' | 'fails', cause?: string, detail?: string, seconds?: number }} Trial
 * @typedef {{ service: Service, address: string, model: string, typed: string, key: string, documents: boolean, trial: Trial | null, error: string | null }} Draft
 * @typedef {{ state: string, detail?: string, models?: { name: string, is_hosted?: boolean }[] }} LocalModels
 * @typedef {{ service?: string, host?: string | null }} Named
 */

/** @type {Record<Service, ServiceText>} */
const SERVICES = {
  openai: {
    name: 'OpenAI',
    picture: 'claude',
    about: 'Sur Internet, avec ta clé',
    advised: { id: 'gpt-6-luna', name: 'GPT-6 Luna', cost: 'Entre 0,3 et 2 centimes par fiche, environ' },
    hint: 'gpt-6-luna',
    keys: 'https://platform.openai.com/api-keys',
    note: "Un abonnement ChatGPT ne donne pas de clé. L'usage se paie à part.",
  },
  anthropic: {
    name: 'Anthropic',
    picture: 'claude',
    about: 'Sur Internet, avec ta clé',
    advised: { id: 'claude-haiku-5-5', name: 'Claude Haiku 5.5', cost: 'Entre 0,3 et 2 centimes par fiche, environ' },
    hint: 'claude-haiku-5-5',
    keys: 'https://platform.claude.com/settings/keys',
    note: "Un abonnement Claude ne donne pas de clé. L'usage se paie à part.",
  },
  ollama: { name: 'Ollama', picture: 'laptop', about: 'Sur ce PC, gratuit' },
  compatible: { name: 'Un autre serveur', picture: 'link', about: "Chez toi ou ailleurs, compatible avec l'API d'OpenAI" },
};
const ADVISED_LOCAL = 'qwen3-vl:8b';
const OTHER = 'other';

// Dernier essai de l'IA branchée, quand ses descriptions attendent.
/** @type {Trial | null} */
let checkup = null;
// Ce que la personne remplit. `null` : aucun service n'est ouvert.
/** @type {Draft | null} */
let draft = null;
let isChanging = false;
/** @type {LocalModels | null} */
let local = null;

/** @param {Named} ai */
const named = (ai) => (ai.service === 'compatible' ? ai.host : SERVICES[/** @type {Service} */ (ai.service)]?.name) ?? ai.host ?? 'Ton IA';
/** @param {Service} service */
const serviceName = (service) => (service === 'compatible' ? 'Ton serveur' : SERVICES[service].name);
/**
 * Un serveur de ce PC peut lui-même relayer ailleurs : Mnésie ne répond que d'elle.
 * @param {Named} ai
 * @param {string} pc
 */
const staysHere = (ai, pc) => (ai.service === 'compatible' ? `Ton serveur est sur ${pc} : Mnésie n'envoie rien ailleurs.` : `Le modèle tourne sur ${pc} : rien n'en sort.`);
/** @param {{ service?: string, model?: string }} ai */
const modelName = ({ service, model }) => (SERVICES[/** @type {Service} */ (service)]?.advised?.id === model ? /** @type {NonNullable<ServiceText['advised']>} */ (SERVICES[/** @type {Service} */ (service)].advised).name : model);
/** @param {string} address */
const isInsecure = (address) => /^http:\/\//i.test(address) && !/^http:\/\/(localhost|127\.0\.0\.1|\[::1\])([:/]|$)/i.test(address);

/**
 * @param {string} who
 * @param {Service} service
 * @returns {Record<string, string[]>}
 */
const causes = (who, service) => ({
  ai_key_missing: ['Il manque la clé', `Colle la clé que ${who} t'a donnée.`],
  ai_key_refused: ['Clé refusée', `${who} ne reconnaît pas cette clé. Copie-la de nouveau en entier, ou crée-en une autre.`],
  ai_keyring_locked: ['Trousseau fermé', 'Mnésie n\'a pas pu y lire ta clé. Ouvre le trousseau de ce PC, puis réessaie.'],
  ai_credit_exhausted: ['Crédit épuisé', "La clé est bonne, mais ton compte n'a plus de crédit. Ajoute-en, puis réessaie."],
  ai_rate_limited: ['Trop de demandes', `${who} demande d'attendre. Réessaie dans une minute.`],
  ai_model_unknown: ['Modèle introuvable', service === 'compatible' ? "Ton serveur ne connaît pas ce modèle, ou son adresse n'est pas complète : elle finit souvent par /v1." : `${who} ne connaît pas ce modèle, ou ta clé n'y a pas accès. Vérifie son nom.`],
  ai_images_unread: ['Il ne lit pas les images', "Ce modèle répond, mais n'a pas su lire l'image de test. Choisis-en un qui lit les images."],
  ai_answer_invalid: ['Réponse inattendue', "Ce modèle ne suit pas le format demandé. Ses descriptions seraient perdues : choisis-en un autre."],
  ai_answer_refused: ['Le modèle a refusé', 'Il a refusé de lire une simple image de test. Choisis-en un autre.'],
  ai_unreachable: ['Pas de réponse', "Rien ne répond à cette adresse. Vérifie que la machine est allumée et que ce PC peut la joindre."],
  ai_too_slow: ['Trop lent', "La réponse n'est pas arrivée à temps. Essaie un modèle plus petit."],
  ai_address_refused: ['Adresse non protégée', 'Sur Internet, une adresse doit commencer par https://. Sans le « s », elle n\'est permise que chez toi.'],
});
/**
 * @param {Trial} trial
 * @param {Service} service
 */
const explain = ({ cause, detail }, service) => causes(serviceName(service), service)[/** @type {string} */ (cause)] ?? ["L'essai a échoué", `Réessaie dans un moment, ou vérifie le service. Détail : ${detail}`];
// Brancher quand même n'aurait aucun sens : aucune demande ne partirait.
const HOPELESS = ['ai_key_missing', 'ai_address_refused'];

/**
 * @param {string} text
 * @param {(event: any) => unknown} onclick
 */
const pill = (text, onclick, kind = '') => h('button', { class: `pill ${kind}`, type: 'button', onclick }, text);
/**
 * @param {string} id
 * @param {string} label
 * @param {boolean} isOn
 * @param {(event: any) => unknown} change
 */
const switchFor = (id, label, isOn, change) =>
  h('button', { class: 'switch', type: 'button', role: 'switch', 'aria-checked': String(isOn), 'aria-label': label, 'data-id': id, onclick: change });
/**
 * @param {string} picture
 * @param {string} name
 * @param {any} about
 * @param {any[]} acts
 */
const row = (picture, name, about, ...acts) => h('li', {}, icon(picture, 17), h('span', { class: 'grow' }, h('strong', {}, name), h('span', { class: 'meta' }, about)), ...acts);

/**
 * @param {{ sends_documents?: boolean, is_on_this_pc?: boolean }} ai
 * @param {string} pc
 * @param {HTMLElement} [control]
 */
const leaves = (ai, pc, control) =>
  h(
    'ul',
    { class: 'leaves' },
    row('link', 'Posts, vidéos et pages', 'Légende, paroles, texte et images'),
    row('note', 'Notes dictées', 'Si tu as activé leur nettoyage'),
    row('document', 'Tes PDF et documents', ai.sends_documents ? 'Leur texte, pas le fichier' : ai.is_on_this_pc ? "Elle ne les lit pas" : `Restent sur ${pc}`, control),
  );

/**
 * Ce que dit un téléphone : l'IA se règle sur le PC.
 * @param {Ai | SharedAi | null | undefined} ai
 * @param {Source} source
 */
export const aiOnPhone = (ai, source) => {
  if (!ai) {
    return h('div', { class: 'settings assistants ai' }, h('section', {}, h('h2', {}, ai === null ? 'Aucune IA branchée' : 'Ton IA'), h('p', {}, 'Une IA se branche sur ton PC, dans les Paramètres de Mnésie.')));
  }
  return h(
    'div',
    { class: 'settings assistants ai' },
    h('section', {}, h('h2', {}, `${named(ai)} décrit tes fiches`), h('p', {}, ai.is_on_this_pc ? staysHere(ai, 'ton PC') : `Ce que tu partages part chez ${named(ai)}, depuis ton PC.`), ai.model && h('p', { class: 'muted' }, `Modèle : ${modelName(ai)}`)),
    h('section', {}, h('h3', {}, "Ce qu'elle lit"), leaves(ai, 'ton PC')),
    undescribed(source, 'blocked').length > 0 && h('p', { class: 'outcome bad', role: 'status' }, icon('cross'), h('span', {}, h('strong', {}, `${BLOCKED}. `), `${waitingFor(undescribed(source, 'blocked').length)}. Ouvre cette page sur ton PC pour savoir pourquoi.`)),
    h('p', { class: 'muted' }, 'Pour en changer, passe par le PC.'),
  );
};

const BLOCKED = 'Ton IA ne répond plus';
/** @param {number} count */
const waitingFor = (count) => `${plural(count, 'fiche')} ${count > 1 ? 'attendent leur' : 'attend sa'} description`;
/**
 * @param {Source} source
 * @param {Entry['undescribed'][]} reasons
 */
const undescribed = (source, ...reasons) => source.state.entries.filter((entry) => !entry.described && !isAgentNote(entry) && reasons.includes(entry.undescribed));
/**
 * Les fiches que la personne peut faire décrire. Un document gardé ici n'en est pas.
 * @param {Source} source
 */
const missing = (source) => {
  const ai = source.state.setup?.ai?.current;
  return ai && source.describe ? undescribed(source, 'failed', 'not_asked').filter((entry) => entry.capture_id && (entry.url || ai.sends_documents)) : [];
};

const DISMISSED_KEY = 'mnesie-ai-invitation';
let isDismissed = false;
try {
  isDismissed = localStorage.getItem(DISMISSED_KEY) === 'closed';
} catch {
  // Sans mémoire, l'invitation revient à l'ouverture suivante.
}
/**
 * @param {string} title
 * @param {string} text
 * @param {any[]} more
 */
const nudge = (title, text, ...more) =>
  h('div', { class: 'nudge' }, h('a', { href: '#/parametres/ia' }, icon('claude', 17), h('span', { class: 'grow' }, h('strong', {}, title), h('small', {}, text)), icon('forward', 13)), more);

/**
 * En tête de la bibliothèque : brancher une IA, ou débloquer la sienne.
 * @param {Source} source
 * @param {Ai | SharedAi | null | undefined} ai
 * @param {() => void} rerender
 */
export const aiInvitation = (source, ai, rerender) => {
  const blocked = undescribed(source, 'blocked').length;
  if (ai && blocked) return nudge(BLOCKED, waitingFor(blocked));
  if (ai !== null || isDismissed || !source.state.entries.length) return null;
  const dismiss = () => {
    isDismissed = true;
    try {
      localStorage.setItem(DISMISSED_KEY, 'closed');
    } catch {
      // Le choix vaut alors jusqu'à la fermeture.
    }
    rerender();
  };
  return nudge('Brancher une IA', "Et retrouver ce qu'on voit à l'image", h('button', { class: 'round', type: 'button', 'aria-label': "Fermer l'invitation", onclick: dismiss }, icon('cross', 13)));
};

/**
 * Dans une fiche sans description : pourquoi, et quoi faire.
 * @param {Source} source
 * @param {Entry} entry
 */
export const missingDescription = (source, entry) => {
  const act = () => {
    if (entry.undescribed === 'no_model') return h('a', { class: 'by', href: '#/parametres/ia' }, 'Brancher une IA');
    if (entry.undescribed === 'blocked') return h('a', { class: 'by', href: '#/parametres/ia' }, 'Voir pourquoi');
    if (entry.undescribed === 'failed' && !source.describe) return entry.url && 'Pour réessayer, enregistre son lien à nouveau.';
    if (!missing(source).some(({ id }) => id === entry.id)) return null;
    const ask = /** @param {{ currentTarget: HTMLButtonElement }} event */ ({ currentTarget: button }) => {
      button.disabled = true;
      /** @type {NonNullable<Source['describe']>} */ (source.describe)([entry]).catch((error) => {
        button.disabled = false;
        toast(`Pas demandé : ${error.message}`, { failed: true });
      });
    };
    return h('button', { class: 'by', type: 'button', onclick: ask }, `${entry.undescribed === 'failed' ? 'Réessayer' : 'La décrire'} avec ${named(/** @type {Ai} */ (/** @type {Setup} */ (source.state.setup).ai.current))}`);
  };
  return h('p', {}, whyUndescribed(entry), ' ', act());
};

/** @param {Ai | SharedAi | null | undefined} ai */
export const aiAbout = (ai) => (ai ? named(ai) : ai === null ? 'Aucune branchée' : 'Ce qui décrit tes fiches');

/**
 * La page du PC. `update` redessine sans couper une saisie.
 * @param {{ source: LaptopSource, rerender: () => void, update: () => void }} page
 */
export const aiPage = ({ source, rerender, update }) => {
  const { current, configured } = /** @type {Setup} */ (source.state.setup).ai;

  const open = /** @param {Service} service */ (service) => {
    const known = current?.service === service ? current : null;
    const { advised } = SERVICES[service];
    const isOther = advised && known && known.model !== advised.id;
    draft = { service, address: known?.base_url ?? '', model: isOther ? OTHER : (known?.model ?? advised?.id ?? ''), typed: isOther ? known.model : '', key: '', documents: current?.sends_documents ?? true, trial: null, error: null };
    if (service === 'ollama') findLocal();
    rerender();
  };
  const close = () => {
    draft = null;
    rerender();
  };
  const findLocal = async () => {
    local = null;
    try {
      local = await source.localModels();
    } catch (error) {
      local = { state: 'failed', detail: error.message };
    }
    if (draft?.service !== 'ollama') return;
    const names = (/** @type {LocalModels} */ (local).models ?? []).map(/** @param {{ name: string }} model */ ({ name }) => name);
    if (!names.includes(draft.model)) draft.model = names[0] ?? '';
    update();
  };

  // Un essai ne vaut que pour ce qui a été essayé.
  const edit = /** @param {'address' | 'model' | 'typed' | 'key'} field */ (field) => /** @param {{ target: HTMLInputElement }} event */ ({ target }) => {
    /** @type {Draft} */ (draft)[field] = target.value;
    const warning = document.getElementById('ai-insecure');
    if (warning) warning.hidden = !isInsecure(/** @type {Draft} */ (draft).address);
    if (!/** @type {Draft} */ (draft).trial && !/** @type {Draft} */ (draft).error) return;
    Object.assign(/** @type {Draft} */ (draft), { trial: null, error: null });
    const end = /** @type {number} */ (target.selectionStart);
    rerender();
    const again = /** @type {HTMLInputElement} */ (document.getElementById(target.id));
    again?.focus();
    if (again?.type !== 'radio') again?.setSelectionRange(end, end);
  };
  const wanted = () => ({
    service: /** @type {Draft} */ (draft).service,
    base_url: /** @type {Draft} */ (draft).service === 'compatible' ? /** @type {Draft} */ (draft).address.trim() : null,
    model: (/** @type {Draft} */ (draft).model === OTHER ? /** @type {Draft} */ (draft).typed : /** @type {Draft} */ (draft).model).trim(),
    key: /** @type {Draft} */ (draft).key.trim() || null,
  });
  const hasKey = () => Boolean(current?.key) && /** @type {Ai} */ (current).service === /** @type {Draft} */ (draft).service && (/** @type {Draft} */ (draft).service !== 'compatible' || /** @type {Draft} */ (draft).address.trim() === /** @type {Ai} */ (current).base_url);

  const attempt = async () => {
    const asked = /** @type {Draft} */ (draft);
    if (asked.trial?.state === 'running') return;
    /** @type {Trial} */
    const running = { state: 'running' };
    Object.assign(asked, { trial: running, error: null });
    document.activeElement?.blur();
    rerender();
    const found = await source.checkAi(wanted()).then(/** @param {Trial} trial */ (trial) => ({ trial }), /** @param {Error} error */ (error) => ({ trial: null, error: error.message }));
    // Un champ changé entre-temps a déjà effacé cet essai.
    if (asked.trial !== running) return;
    Object.assign(asked, found);
    if (draft === asked) rerender();
  };
  const connect = async () => {
    const asked = /** @type {Draft} */ (draft);
    try {
      await source.connectAi({ ...wanted(), sends_documents: asked.documents, has_failed_trial: asked.trial?.state === 'fails' });
      draft = null;
      checkup = null;
      isChanging = false;
      toast(`${serviceName(asked.service)} est branché`);
    } catch (error) {
      Object.assign(asked, { trial: null, error: error.message });
    }
    rerender();
  };
  const shareDocuments = /** @param {{ currentTarget: HTMLElement }} event */ async ({ currentTarget: control }) => {
    const wanted = !/** @type {Ai} */ (current).sends_documents;
    control.setAttribute('aria-checked', String(wanted));
    try {
      await source.sendDocuments(wanted);
    } catch (error) {
      toast(`Réglage pas enregistré : ${error.message}`, { failed: true });
    }
    rerender();
  };
  const documents = () => {
    const change = /** @param {{ currentTarget: HTMLElement }} event */ ({ currentTarget: control }) => {
      /** @type {Draft} */ (draft).documents = !/** @type {Draft} */ (draft).documents;
      control.setAttribute('aria-checked', String(/** @type {Draft} */ (draft).documents));
    };
    const label = 'Lui confier aussi tes PDF et documents';
    return h('div', { class: 'setting' }, h('div', { class: 'grow' }, h('strong', {}, label), h('p', { class: 'muted' }, 'Leur texte seulement, pour les prochains que tu gardes.')), switchFor('ai-with-documents', label, /** @type {Draft} */ (draft).documents, change));
  };
  const settle = /** @param {() => Promise<unknown>} work @param {string} done */ (work, done) => async () => {
    try {
      await work();
      isChanging = false;
      draft = null;
      toast(done);
    } catch (error) {
      toast(error.message);
    }
    rerender();
  };

  const field = /** @param {string} id @param {string} label @param {'address' | 'model' | 'typed' | 'key'} name @param {Record<string, any>} [attributes] @param {any[]} more */ (id, label, name, attributes = {}, ...more) => h('div', { class: 'asked' }, h('label', { for: id }, label), h('input', { id, class: 'field', value: /** @type {Draft} */ (draft)[name], autocomplete: 'off', spellcheck: 'false', oninput: edit(name), ...attributes }), ...more);
  const keyField = () => {
    const { name, keys, note } = SERVICES[/** @type {Draft} */ (draft).service];
    return field(
      'ai-key',
      keys ? `Ta clé ${name}` : 'Une clé, si ton serveur en demande une',
      'key',
      { type: 'password', autocomplete: 'new-password', placeholder: hasKey() ? 'Déjà gardée. Colle-en une autre pour la changer.' : 'Colle ta clé ici' },
      keys && h('p', { class: 'muted' }, 'Crée-la sur ', h('a', { class: 'by', href: keys, target: '_blank', rel: 'noopener' }, new URL(keys).host), '. Elle est gardée sur ce PC et ne se réaffiche jamais.'),
      note && h('p', { class: 'muted' }, note),
    );
  };
  const option = /** @param {string} value @param {string} name @param {string} about @param {string} [tag] */ (value, name, about, tag) =>
    h('label', { class: 'model' }, h('input', { id: `ai-model-${value}`, 'data-id': `ai-model-${value}`, type: 'radio', name: 'ai-model', value, checked: /** @type {Draft} */ (draft).model === value, onchange: () => { Object.assign(/** @type {Draft} */ (draft), { model: value, trial: null, error: null }); rerender(); } }), h('span', { class: 'grow' }, h('strong', {}, name), about && h('span', { class: 'meta' }, about)), tag && h('span', { class: 'tag' }, tag));
  const models = /** @param {any[]} options */ (...options) => h('fieldset', { class: 'asked' }, h('legend', {}, 'Le modèle'), ...options);

  const hosted = () => {
    const { advised, hint } = /** @type {Required<ServiceText>} */ (SERVICES[/** @type {Draft} */ (draft).service]);
    return [
      keyField(),
      models(option(advised.id, advised.name, advised.cost, 'conseillé'), option(OTHER, 'Un autre modèle', "Son nom exact, tel que le service l'écrit")),
      /** @type {Draft} */ (draft).model === OTHER && field('ai-typed', 'Nom du modèle', 'typed', { placeholder: hint }),
    ];
  };
  const onThisPc = () => {
    if (!local) return h('p', { class: 'muted', role: 'status' }, 'Je cherche Ollama sur ce PC…');
    const retry = pill('Chercher de nouveau', findLocal);
    if (local.state === 'failed') return [h('p', {}, `Mnésie n'a pas pu lire la liste des modèles d'Ollama. Cherche de nouveau. Détail : ${local.detail}`), h('div', { class: 'ends' }, retry)];
    if (local.state === 'absent') {
      return [h('p', {}, 'Ollama ne répond pas sur ce PC. Installe-le depuis ', h('a', { class: 'by', href: 'https://ollama.com/download', target: '_blank', rel: 'noopener' }, 'ollama.com'), ', ou lance-le, puis cherche de nouveau.'), h('div', { class: 'ends' }, retry)];
    }
    if (!/** @type {NonNullable<LocalModels['models']>} */ (local.models).length) {
      const command = `ollama pull ${ADVISED_LOCAL}`;
      return [
        h('p', {}, "Ollama répond, mais aucun de ses modèles ne lit les images. Installe celui-ci, environ 6 Go, puis cherche de nouveau :"),
        h('div', { class: 'commandline' }, h('code', {}, command), h('button', { class: 'round', type: 'button', 'aria-label': 'Copier la commande', onclick: () => copyText(command) }, icon('copy', 14))),
        h('div', { class: 'ends' }, retry),
      ];
    }
    return models(.../** @type {NonNullable<LocalModels['models']>} */ (local.models).map(({ name, is_hosted: isHosted }) => option(name, name, isHosted ? 'Hébergé par Ollama : tes contenus quittent ce PC' : 'Sur ce PC : rien ne part ailleurs')));
  };
  const elsewhere = () => [
    field('ai-address', 'Son adresse', 'address', { placeholder: 'https://llm.exemple.fr/v1' }),
    h('p', { id: 'ai-insecure', class: 'warned', hidden: !isInsecure(/** @type {Draft} */ (draft).address) }, icon('link'), h('span', {}, "Cette adresse n'est pas chiffrée : une personne sur ce réseau peut lire tes contenus et ta clé. Mnésie ne l'accepte que chez toi, jamais sur Internet.")),
    field('ai-typed-model', 'Nom du modèle', 'model', { placeholder: 'qwen3-vl' }),
    keyField(),
  ];

  const outcome = () => {
    if (/** @type {Draft} */ (draft).error) return h('p', { class: 'outcome bad', role: 'alert' }, icon('cross'), h('span', {}, /** @type {Draft} */ (draft).error));
    const { trial } = /** @type {Draft} */ (draft);
    if (!trial) return null;
    if (trial.state === 'running') return h('p', { class: 'outcome', role: 'status' }, h('i', { class: 'pulse live' }), h('span', {}, "J'envoie une image de test, rien de toi.", /** @type {Draft} */ (draft).service === 'ollama' && ' Le premier essai charge le modèle : compte quelques minutes.'));
    if (trial.state === 'works') return h('p', { class: 'outcome good', role: 'status' }, icon('check'), h('span', {}, h('strong', {}, 'Ça marche.'), ` Image bien lue, réponse en ${/** @type {number} */ (trial.seconds) < 2 ? 'une seconde' : `${trial.seconds} secondes`}.`));
    const [title, text] = explain(trial, /** @type {Draft} */ (draft).service);
    return h('p', { class: 'outcome bad', role: 'alert' }, icon('cross'), h('span', {}, h('strong', {}, `${title}. `), text));
  };
  const ends = () => {
    const { trial } = /** @type {Draft} */ (draft);
    if (/** @type {Draft} */ (draft).service === 'ollama' && !local?.models?.length) return null;
    const isRunning = trial?.state === 'running';
    const works = trial?.state === 'works';
    const again = pill(trial?.state === 'fails' ? 'Réessayer' : 'Tester', attempt, works ? '' : 'primary');
    again.disabled = isRunning;
    return h('div', { class: 'ends' }, again, works && pill('Brancher', connect, 'primary'), trial?.state === 'fails' && !HOPELESS.includes(/** @type {string} */ (trial.cause)) && pill('Brancher quand même', connect));
  };
  const inside = () => h('form', { class: 'inside', onsubmit: /** @param {SubmitEvent} event */ (event) => { event.preventDefault(); attempt(); } }, /** @type {Draft} */ (draft).service === 'ollama' ? onThisPc() : /** @type {Draft} */ (draft).service === 'compatible' ? elsewhere() : hosted(), (/** @type {Draft} */ (draft).service !== 'ollama' || /** @type {number} */ (local?.models?.length) > 0) && documents(), outcome(), ends(), h('button', { type: 'submit', hidden: true }));

  const choices = () =>
    h(
      'ul',
      { class: 'services' },
      /** @type {[Service, ServiceText][]} */ (Object.entries(SERVICES)).map(([id, { name, picture, about }]) => {
        const isOpen = draft?.service === id;
        return h('li', {}, h('div', { class: 'service' }, h('span', { class: `badge ${isOpen ? 'on' : ''}` }, icon(picture, 17)), h('span', { class: 'grow' }, h('strong', {}, name), h('span', { class: 'meta' }, about)), isOpen ? pill('Fermer', close) : h('button', { class: 'pill', type: 'button', 'aria-label': `Choisir ${name}`, onclick: () => open(id) }, 'Choisir')), isOpen && inside());
      }),
    );

  const KEPT = {
    keyring: 'Sa clé est dans le trousseau de ce PC.',
    private_file: "Ce PC n'a pas de trousseau : sa clé est dans un fichier que toi seul peux lire.",
    config_file: 'Sa clé est dans le fichier indiqué par config.toml.',
  };
  const waiting = undescribed(source, 'waiting', 'blocked').length;
  const retry = async () => {
    checkup = { state: 'running' };
    rerender();
    const { service, base_url: address, model } = /** @type {Ai} */ (current);
    checkup = await source.checkAi({ service, base_url: address, model }).catch(/** @param {Error} error */ (error) => ({ state: 'fails', detail: error.message }));
    if (/** @type {Trial} */ (checkup).state === 'works') {
      checkup = null;
      toast('Ton IA répond. Les descriptions reprennent.');
      await source.reload();
    }
    rerender();
  };
  const blockedNotice = () => {
    const count = undescribed(source, 'blocked').length;
    if (!count) {
      checkup = null;
      return null;
    }
    const isRunning = checkup?.state === 'running';
    const [title, text] = checkup?.state === 'fails' ? explain(checkup, /** @type {Ai} */ (current).service) : [BLOCKED, `${waitingFor(count)}. Rien n'est perdu.`];
    const again = pill(isRunning ? 'Essai en cours…' : 'Essayer de nouveau', retry);
    again.disabled = isRunning;
    return [h('p', { class: 'outcome bad', role: 'status' }, icon('cross'), h('span', {}, h('strong', {}, `${title}. `), text)), h('div', { class: 'ends' }, again)];
  };
  const offer = () => {
    const entries = missing(source);
    if (!entries.length) return null;
    const isMany = entries.length > 1;
    const where = /** @type {Ai} */ (current).is_on_this_pc ? staysHere(/** @type {Ai} */ (current), 'ce PC') : `${isMany ? 'Elles partiront' : 'Elle partira'} chez ${named(/** @type {Ai} */ (current))}${SERVICES[/** @type {Ai} */ (current).service].keys ? `, qui te facturera ${isMany ? 'leur' : 'sa'} description` : ''}.`;
    const ask = /** @param {{ currentTarget: HTMLButtonElement }} event */ async ({ currentTarget: button }) => {
      button.disabled = true;
      try {
        await source.describe(entries);
        toast(isMany ? 'Tes fiches seront décrites une par une' : 'Ta fiche va être décrite');
      } catch (error) {
        toast(`Pas demandé : ${error.message}`, { failed: true });
      }
      rerender();
    };
    return h('section', {}, h('h3', {}, `${plural(entries.length, 'fiche')} sans description`), h('p', {}, where), h('div', { class: 'ends' }, pill(isMany ? 'Les décrire' : 'La décrire', ask)));
  };
  const connected = () => [
    h(
      'section',
      { class: 'who' },
      h('h2', {}, 'Ton IA'),
      h('p', {}, 'Elle décrit ce que tu gardes, pour que tu le retrouves avec tes mots.'),
      h(
        'ul',
        {},
        h('li', {}, h('span', { class: 'badge on' }, icon(SERVICES[/** @type {Ai} */ (current).service].picture, 17)), h('span', { class: 'grow' }, h('strong', {}, named(/** @type {Ai} */ (current))), h('span', { class: 'meta' }, `${modelName(/** @type {Ai} */ (current))} · ${/** @type {Ai} */ (current).is_on_this_pc ? 'sur ce PC' : /** @type {Ai} */ (current).host}`)), pill('Changer', () => { isChanging = true; open(/** @type {Ai} */ (current).service); }), pill('Débrancher', settle(source.unplugAi, 'IA débranchée'))),
      ),
      blockedNotice(),
      /** @type {Ai} */ (current).has_failed_trial && h('p', { class: 'warned' }, icon('cross'), h('span', {}, "Son essai avait échoué : tes fiches resteront peut-être sans description. Passe par « Changer » pour l'essayer de nouveau.")),
      /** @type {Ai} */ (current).key && h('p', { class: 'muted' }, KEPT[/** @type {NonNullable<Ai['key']>} */ (/** @type {Ai} */ (current).key)]),
    ),
    h('section', {}, h('h3', {}, /** @type {Ai} */ (current).is_on_this_pc ? "Ce qu'elle lit" : 'Ce qui part, et vers qui'), h('p', {}, /** @type {Ai} */ (current).is_on_this_pc ? staysHere(/** @type {Ai} */ (current), 'ce PC') : `Mnésie envoie ceci à ${named(/** @type {Ai} */ (current))}, et à personne d'autre.`), leaves(/** @type {Ai} */ (current), 'ce PC', switchFor('ai-documents', 'Envoyer tes PDF et documents', /** @type {Ai} */ (current).sends_documents, shareDocuments))),
    offer(),
  ];
  const choosing = () => [
    h(
      'section',
      { class: 'who' },
      h('h2', {}, current ? 'Changer d\'IA' : 'Branche ton IA'),
      h('p', {}, current ? `Celle d'aujourd'hui, ${named(current)}, sert jusqu'à ce que tu en branches une autre.` : 'Elle décrit ce que tu gardes, images comprises. Tu le retrouves ensuite avec tes mots.'),
      current && waiting > 0 && h('p', { class: 'muted' }, `${plural(waiting, 'fiche')} en attente de description ${waiting > 1 ? 'partiront' : 'partira'} chez celle que tu branches.`),
      choices(),
      configured && h('p', { class: 'muted' }, `config.toml en règle une autre : ${named(configured)}. `, h('button', { class: 'by', type: 'button', onclick: settle(source.restoreAi, 'IA de config.toml reprise') }, 'La reprendre')),
      current && h('div', { class: 'ends' }, pill('Annuler', () => { isChanging = false; close(); })),
    ),
    !current && h('section', {}, h('h3', {}, 'Sans IA, Mnésie marche aussi'), h('p', {}, 'Tu gardes et tu cherches dans les légendes, les paroles et le texte. Il manque la description des images, le résumé et les synonymes.')),
  ];

  return h('div', { class: 'settings assistants ai' }, current && !isChanging ? connected() : choosing());
};
