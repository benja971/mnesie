// Relier cet appareil à un PC : proposer l'app Android, puis lire le QR code ou le lien.
import { DEVICE } from './app-state.js';
import { h, icon } from './dom.js';
import { android } from './phone.js';
import { isPairingLink } from './relay.js';
import { scanPairing } from './scan.js';

/**
 * Un champ et son bouton, d'un seul tenant.
 * @param {{ id: string, label: string, placeholder: string, picture: string, action: string, value?: string, onsubmit: (input: HTMLInputElement) => unknown, oninput?: (value: string) => void }} bar
 */
const entryBar = ({ id, label, placeholder, picture, action, value = '', onsubmit, oninput }) => {
  const button = h('button', { class: 'pill primary', type: 'submit', disabled: !value }, action);
  const input = h('input', {
    id,
    type: 'text',
    inputmode: 'url',
    autocomplete: 'off',
    autocapitalize: 'off',
    spellcheck: 'false',
    placeholder,
    value,
    'data-id': id,
    oninput: () => {
      button.disabled = !input.value.trim();
      oninput?.(input.value);
    },
  });
  const submit = /** @param {SubmitEvent} event */ async (event) => {
    event.preventDefault();
    button.disabled = true;
    await onsubmit(input);
    button.disabled = !input.value.trim();
  };
  return h('form', { class: 'bar', novalidate: true, onsubmit: submit }, icon(picture, 17), h('label', { class: 'sr', for: id }, label), input, button);
};

const APP_PACKAGE = 'dev.niddam.mnesie';
const APP_FILE = 'https://github.com/benja971/mnesie/releases/latest/download/mnesie.apk';
const APP_MISSING = 'app=absente';

// Le nom du paquet réserve ce lien à Mnésie : une autre app ne peut pas recevoir la clé.
const appLink = () => {
  const here = `${location.origin}/${location.hash}`;
  const missing = `${location.origin}/?${APP_MISSING}${location.hash}`;
  const extra = /** @param {string} name @param {string} value */ (name, value) => `S.${name}=${encodeURIComponent(value)}`;
  return `intent://relier/#Intent;scheme=mnesie;package=${APP_PACKAGE};${extra('link', here)};${extra('browser_fallback_url', missing)};end`;
};

/** Rend la main si la personne préfère ce navigateur à l'app. */
export const offerApp = () =>
  new Promise((stay) => {
    const isMissing = location.search.includes(APP_MISSING);
    const open = h('a', { class: `pill large ${isMissing ? '' : 'primary'}`, href: appLink() }, "Ouvrir dans l'app");
    const install = h('a', { class: `pill large ${isMissing ? 'primary' : ''}`, href: APP_FILE }, "Installer l'app");
    document.body.replaceChildren(
      h(
        'main',
        { class: 'gate' },
        h(
          'div',
          { class: 'pairing offer' },
          h('img', { src: '/icons/icon.svg', alt: '' }),
          h('h1', {}, 'Relie cet appareil à ton PC'),
          isMissing && h('p', { role: 'status' }, "L'app n'est pas encore sur cet appareil."),
          isMissing ? [install, open] : [open, install],
          h('p', {}, "Une fois l'app installée, reviens ici et touche «\u00a0Ouvrir dans l'app\u00a0», ou scanne de nouveau le code."),
          h('button', { class: 'plain', type: 'button', onclick: stay }, 'Continuer dans ce navigateur'),
        ),
      ),
    );
  });

export const pairScreen = () => {
  const output = h('output', { class: 'failed', role: 'status' });
  const open = /** @param {string} link */ (link) => {
    // Un autre relais a son propre site : son lien ne marche pas ici.
    if (android ? !android.pair(link) : !isPairingLink(link) || new URL(link).origin !== location.origin) return false;
    location.href = link;
    // Même adresse qu'avant : seul le fragment change, la page ne se rechargerait pas.
    if (new URL(link).origin === location.origin) location.reload();
    return true;
  };
  const camera = h('video', { class: 'scanner', muted: true, playsinline: true, hidden: true });
  const start = h(
    'button',
    {
      class: 'pill primary large',
      type: 'button',
      onclick: async () => {
        output.textContent = '';
        start.hidden = true;
        camera.hidden = false;
        try {
          await scanPairing(camera, open);
        } catch {
          camera.hidden = true;
          start.hidden = false;
          output.textContent = "La caméra n'est pas accessible. Autorise-la, ou colle le lien.";
        }
      },
    },
    'Scanner le QR code',
  );
  const connect = /** @param {HTMLInputElement} input */ (input) => {
    output.textContent = open(input.value.trim()) ? '' : "Ce lien n'est pas un lien d'appairage de Mnésie.";
  };
  const link = entryBar({ id: 'pairing', label: DEVICE.isBrowser ? "Lien d'appairage" : 'Ou colle le lien', placeholder: DEVICE.isBrowser ? 'Colle le lien affiché' : 'Ou colle le lien', picture: 'link', action: 'Relier', onsubmit: connect, oninput: () => (output.textContent = '') });
  return h(
    'div',
    { class: 'pairing' },
    h('img', { src: '/icons/mnesie.svg', alt: '' }),
    h('h1', {}, DEVICE.isBrowser ? 'Connecte ce navigateur' : 'Relie cet appareil à ton PC'),
    h(
      'ol',
      {},
      h('li', {}, h('p', {}, h('span', {}, 'Sur ton PC, ouvre Mnésie et clique sur « Relier un appareil ». Sans la fenêtre : ', h('code', {}, `mnesie device pair ${DEVICE.name}`)))),
      h('li', {}, h('p', {}, DEVICE.isBrowser ? 'Copie le lien, et colle-le ici.' : 'Scanne le QR code affiché.'), !DEVICE.isBrowser && [camera, start], link, output),
    ),
    DEVICE.isBrowser && h('p', { class: 'aside' }, 'Tu es sur ce PC ? ', h('a', { href: 'http://localhost:8420' }, 'localhost:8420'), ' marche sans connexion, et lit les vidéos.'),
  );
};
