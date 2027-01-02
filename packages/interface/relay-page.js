// Page Relais des Paramètres : le relais de ce PC, en changer, héberger le sien.
import { toast } from './actions.js';
import { h, icon } from './dom.js';

const GUIDE = 'https://github.com/benja971/mnesie/blob/develop/apps/relay/host/README.md';
/** @type {Record<string, string>} */
const HEALTH = { up: 'répond', down: 'ne répond pas', forgotten: 'ne connaît plus ce PC' };
/** @type {Record<string, string>} */
const PROBLEMS = {
  down: "Tes appareils ne reçoivent plus rien pour l'instant. Tout repart dès que le relais répond.",
  forgotten: 'Inscris ce PC de nouveau, ici ou sur un autre relais, puis relie tes appareils.',
};
const SIGHTS = [
  ['document', 'Tes fiches, images et notes', 'Jamais, elles sont chiffrées'],
  ['phone', 'Le nombre de tes appareils', 'Oui, sans leur nom'],
  ['clock', "L'heure et la taille des envois", 'Oui'],
];
// Un relais qui revient se voit sans recharger la page.
const HEALTH_MS = 15_000;

/** @param {string} url */
const host = (url) => new URL(url).host;
/** @param {string} text */
const sentence = (text) => `${text.replace(/^./, (first) => first.toUpperCase()).replace(/\.$/, '')}.`;

// Ce que la personne est en train de choisir : `step` vaut `choice`, puis `consent`.
/** @typedef {{ step: 'choice' | 'consent', kind: string, url?: string, code?: string, checked?: string, error?: string | null }} Draft */
/** @type {Draft | null} */
let draft = null;
/** @type {{ url: string | null, value: string | null, at: number }} */
let health = { url: null, value: null, at: 0 };
/** @type {number | undefined} */
let timer;

/**
 * Dessine la page. `source` : le PC. `count` : ses appareils reliés. `update` redessine sans couper
 * une saisie. `moved` : le relais a changé.
 * @param {{ source: LaptopSource, count: number, rerender: () => void, update: () => void, moved: () => void }} page
 */
export const relayPage = ({ source, count, rerender, update, moved }) => {
  const { relay } = /** @type {Setup} */ (source.state.setup);
  const known = health.url === relay.url ? health.value : null;
  const isForgotten = known === 'forgotten';

  const ask = async () => {
    if (/** @type {Setup} */ (source.state.setup).relay.url !== relay.url) return;
    const known = health.url === relay.url ? health.value : null;
    health = { url: relay.url, value: known, at: Date.now() };
    const value = await source.relayHealth().catch(() => null);
    if (health.url !== relay.url) return;
    health.value = value;
    if (location.hash !== '#/parametres/relais') return;
    clearTimeout(timer);
    timer = setTimeout(ask, HEALTH_MS);
    if (value !== known) update();
  };
  if (relay.origin && (health.url !== relay.url || Date.now() - health.at > HEALTH_MS)) ask();

  const setDraft = /** @param {Draft | null} next */ (next) => {
    draft = next;
    rerender();
  };
  const cancel = () => h('button', { class: 'pill', type: 'button', onclick: () => setDraft(null) }, 'Annuler');
  const wait = /** @param {HTMLButtonElement} button */ (button) => {
    button.disabled = true;
    button.ariaBusy = 'true';
    button.textContent = 'Un instant…';
  };

  const options = /** @type {[string, string, string][]} */ ([
    (!relay.is_public || isForgotten) && ['project', 'Celui du projet', 'Rien à installer.'],
    relay.configured_url && ['config', 'Celui de config.toml', host(relay.configured_url)],
    ['other', 'Un autre', "Sur ton serveur, ou celui de quelqu'un en qui tu as confiance."],
  ].filter(Boolean));

  const wanted = () => {
    if (/** @type {Draft} */ (draft).kind === 'project') return { url: null, code: null };
    if (/** @type {Draft} */ (draft).kind === 'config') return { url: relay.configured_url, code: null };
    return { url: /** @type {Draft} */ (draft).url?.trim() ?? '', code: /** @type {Draft} */ (draft).code?.trim() || null };
  };

  const choice = () => {
    const option = /** @param {[string, string, string]} choice */ ([kind, name, about]) =>
      h('label', { class: 'option-row' }, h('input', { type: 'radio', name: 'kind', value: kind, checked: /** @type {Draft} */ (draft).kind === kind, onchange: () => setDraft({ .../** @type {Draft} */ (draft), kind, error: null }) }), h('span', { class: 'grow' }, h('strong', {}, name), h('span', { class: 'meta' }, about)));
    const field = /** @param {string} label @param {'url' | 'code'} name @param {string} hint */ (label, name, hint) => h('label', { class: 'typed' }, h('span', {}, label), h('input', { class: 'field', name, value: /** @type {Draft} */ (draft)[name] ?? '', placeholder: hint, autocomplete: 'off', spellcheck: 'false', oninput: /** @param {{ target: HTMLInputElement }} event */ ({ target }) => (/** @type {Draft} */ (draft)[name] = target.value) }));
    const button = h('button', { class: 'pill primary', type: 'submit' }, 'Vérifier ce relais');
    const submit = /** @param {SubmitEvent} event */ async (event) => {
      event.preventDefault();
      wait(button);
      const asked = /** @type {Draft} */ (draft);
      const { url, code } = wanted();
      /** @type {Draft} */
      let next;
      try {
        if (url === '') throw new Error("écris l'adresse du relais, par exemple relais.exemple.fr");
        next = { ...asked, step: 'consent', checked: await source.checkRelay({ url, code }), error: null };
      } catch (error) {
        next = { ...asked, error: sentence(error.message) };
      }
      document.activeElement?.blur();
      // Annulé entre-temps.
      if (draft === asked) setDraft(next);
    };
    return h(
      'form',
      { class: 'relay-form', onsubmit: submit },
      h('h3', {}, 'Nouveau relais'),
      options.length > 1 && h('div', {}, options.map(option)),
      /** @type {Draft} */ (draft).kind === 'other' && [field('Adresse', 'url', 'relais.exemple.fr'), field("Code d'inscription, s'il en demande un", 'code', '')],
      /** @type {Draft} */ (draft).error && h('p', { class: 'failed', role: 'alert' }, /** @type {Draft} */ (draft).error),
      h('div', { class: 'acts' }, button, cancel()),
    );
  };

  const consent = () => {
    const change = /** @param {{ currentTarget: HTMLButtonElement }} event */ async ({ currentTarget: button }) => {
      wait(button);
      const asked = /** @type {Draft} */ (draft);
      const { code } = wanted();
      try {
        const { is_old_erased: isErased } = await source.changeRelay({ url: /** @type {string} */ (asked.checked), code });
        draft = null;
        health = { url: null, value: null, at: 0 };
        moved();
        toast(isErased ? 'Relais changé' : `Relais changé. ${host(relay.url)} n'a pas répondu : il garde encore tes derniers messages, chiffrés.`);
        if (count) location.hash = '#/parametres/appareils';
        else rerender();
      } catch (error) {
        setDraft({ ...asked, step: 'choice', error: sentence(error.message) });
      }
    };
    const line = /** @param {string} picture @param {string} name @param {string} about */ (picture, name, about) => h('li', {}, icon(picture, 17), h('span', { class: 'grow' }, h('strong', {}, name), h('span', { class: 'meta' }, about)));
    return h(
      'section',
      { class: 'relay-form' },
      h('h3', {}, `${host(/** @type {string} */ (/** @type {Draft} */ (draft).checked))} répond`),
      h(
        'ul',
        {},
        line('check', 'Tes fiches restent sur ce PC', 'Rien ne bouge dans ta bibliothèque.'),
        count > 0 && line('phone', ...(/** @type {[string, string]} */ (count > 1 ? [`Tes ${count} appareils seront à relier de nouveau`, 'Un QR code à scanner sur chacun. En attendant, ils gardent leur copie.'] : ['Ton appareil sera à relier de nouveau', 'Un QR code à scanner. En attendant, il garde sa copie.']))),
        count > 0 && !isForgotten && line('remove', `${host(relay.url)} efface ce qu'il garde`, "Ce PC reçoit d'abord ce qui l'y attend. Un partage resté dans un appareil hors ligne serait perdu : ouvre-le avant."),
        relay.origin === 'config' && line('document', 'Ce choix passe avant config.toml', 'Le fichier reste comme il est, et tu pourras y revenir ici.'),
      ),
      h('div', { class: 'acts' }, h('button', { class: 'pill primary', type: 'button', onclick: change }, 'Changer de relais'), cancel()),
    );
  };

  const about = [relay.is_public ? 'Relais du projet' : 'Ton relais', relay.origin ? HEALTH[/** @type {string} */ (known)] : 'pas encore utilisé', relay.origin === 'config' && 'réglé dans config.toml'].filter(Boolean).join(' · ');
  const begin = () => setDraft({ step: 'choice', kind: options[0][0] });
  return h(
    'div',
    { class: 'settings assistants relay' },
    h(
      'section',
      { class: 'who' },
      h('h2', {}, 'Ton relais'),
      h('p', {}, 'Il fait passer tes fiches, chiffrées, entre ce PC et tes autres appareils. Il ne peut pas les lire.'),
      h('ul', {}, h('li', {}, h('span', { class: 'badge on' }, icon('relay', 17)), h('span', { class: 'grow' }, h('strong', {}, host(relay.url)), h('span', { class: 'meta' }, about)), !draft && h('button', { class: 'pill', type: 'button', onclick: begin }, 'Changer de relais'))),
      count > 0 && PROBLEMS[/** @type {string} */ (known)] && h('p', { class: 'failed' }, PROBLEMS[/** @type {string} */ (known)]),
      draft && (draft.step === 'choice' ? choice() : consent()),
    ),
    h('section', { class: 'may' }, h('h3', {}, 'Ce que le relais voit'), h('ul', {}, SIGHTS.map(([picture, name, when]) => h('li', {}, icon(picture, 16), h('span', { class: 'grow' }, name), h('span', { class: 'when' }, when))))),
    h('section', {}, h('h3', {}, 'Héberger le tien'), h('p', {}, 'Il faut un petit serveur toujours allumé, avec Docker, et un nom de domaine.'), h('a', { class: 'pill guide', href: GUIDE, target: '_blank', rel: 'noreferrer' }, icon('external', 13), "Ouvrir le guide d'installation")),
  );
};
