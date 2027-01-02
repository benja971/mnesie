// Les Appareils reliés, et le QR code qui en relie un autre.
import { copyText, toast } from './actions.js';
import { render, source } from './app-state.js';
import { daysAgo } from './dates.js';
import { h, icon } from './dom.js';
import { morph } from './motion.js';

export const phones = () => source.state.setup?.devices ?? [];

/** @typedef {{ name: string, qr_code: string, link: string }} Invitation */
/** @type {Invitation | null} */
let invitation = null;
let inviteError = '';

/** @param {string} name */
const phoneName = (name) => name.replace(/^appareil-(\d+)$/, 'Appareil $1').replace(/^./, (first) => first.toUpperCase());
/** @param {string} text */
const sentence = (text) => `${text.replace(/^./, (first) => first.toUpperCase()).replace(/\.$/, '')}.`;

/** @param {Invitation | null} next */
const showInvitation = (next) => {
  invitation = next;
  const [button, code] = ['.inviter > .pill', '.invitation .code'];
  morph(render, next ? { from: button, to: code } : { from: code, to: button });
};

const invitedDevice = () => phones().find(({ id, seen_at: seen }) => id === /** @type {Invitation} */ (invitation).name && seen);

/** @param {Device} device */
const welcomed = (device) =>
  h(
    'section',
    { class: 'welcomed', role: 'status' },
    h('span', { class: 'badge on' }, icon('check', 17)),
    h('div', {}, h('h2', {}, `${device.name ?? phoneName(device.id)} est relié`), h('p', {}, 'Tes fiches y arrivent.'), h('button', { class: 'pill', type: 'button', onclick: () => showInvitation(null) }, 'Terminé')),
  );

const invited = () =>
  h(
    'section',
    { class: 'invitation' },
    h('img', { class: 'code', src: `data:image/svg+xml,${encodeURIComponent(/** @type {Invitation} */ (invitation).qr_code)}`, alt: "QR code d'appairage" }),
    h(
      'div',
      {},
      h('h2', {}, 'Scanne ce code'),
      h('p', {}, "Vise-le avec l'appareil photo de ton téléphone ou de ta tablette. Mnésie s'y ouvre, et tes fiches arrivent. Sans l'app, la page propose de l'installer."),
      h('p', {}, 'Pour un autre ordinateur, ouvre plutôt le lien dans son navigateur.'),
      h(
        'div',
        { class: 'invitation-acts' },
        h(
          'button',
          {
            class: 'pill',
            type: 'button',
            onclick: async () => {
              try {
                await copyText(/** @type {Invitation} */ (invitation).link);
                toast('Lien copié');
              } catch (error) {
                toast(`Le lien n'est pas copié : ${error.message}`, { failed: true });
              }
            },
          },
          icon('link', 13),
          'Copier le lien',
        ),
        h('button', { class: 'pill', type: 'button', onclick: () => showInvitation(null) }, 'Terminé'),
      ),
      h('p', { class: 'muted' }, 'Ce code ouvre ta bibliothèque à qui le scanne. Ne le partage pas.'),
    ),
  );

const inviter = () => {
  const { relay } = /** @type {Setup} */ (source.state.setup);
  const output = h('output', { class: 'failed' }, inviteError);
  const button = h('button', { class: 'pill primary large', type: 'submit' }, 'Afficher le QR code');
  const submit = /** @param {SubmitEvent} event */ async (event) => {
    event.preventDefault();
    output.textContent = '';
    button.disabled = true;
    button.ariaBusy = 'true';
    button.textContent = 'Un instant…';
    try {
      const received = await /** @type {LaptopSource} */ (source).invite();
      inviteError = '';
      showInvitation(received);
    } catch (error) {
      inviteError = sentence(error.message);
      output.textContent = inviteError;
      button.disabled = false;
      button.ariaBusy = null;
      button.textContent = 'Afficher le QR code';
    }
  };
  return h(
    'form',
    { class: 'inviter', onsubmit: submit },
    h('h2', {}, phones().length ? 'Relier un autre appareil' : 'Retrouve tes fiches sur tes autres appareils'),
    h('p', {}, 'Et envoie à Mnésie ce que tu croises, depuis le menu Partager.'),
    h('p', {}, 'Un téléphone, une tablette ou un autre ordinateur.'),
    button,
    output,
    h('p', { class: 'muted' }, `Les fiches passent, chiffrées, par ${relay.is_public ? 'le relais du projet' : new URL(relay.url).host}, qui ne peut pas les lire.`),
    h('a', { class: 'other', href: '#/parametres/relais' }, 'Voir ou changer le relais'),
  );
};

/** @type {Record<string, string[]>} */
const DEVICE_KINDS = { phone: ['phone', 'Téléphone'], tablet: ['phone', 'Tablette'], browser: ['page', 'Navigateur'] };
const dayAndMonth = new Intl.DateTimeFormat('fr-FR', { day: 'numeric', month: 'long' });
const clockTime = new Intl.DateTimeFormat('fr-FR', { hour: '2-digit', minute: '2-digit' });
/** @param {Device} device */
const seenText = ({ seen_at: seen, added_at: added }) => {
  if (!seen) return added ? 'En attente du scan' : 'Dernier passage inconnu';
  const date = new Date(seen * 1000);
  const minutes = Math.floor((Date.now() - date.getTime()) / 60_000);
  // Un appareil ouvert se signale toutes les cinq minutes.
  if (minutes < 6) return "Actif à l'instant";
  if (minutes < 60) return `Vu il y a ${minutes} min`;
  const day = ["aujourd'hui", 'hier'][daysAgo(date)] ?? `le ${dayAndMonth.format(date)}`;
  return `Vu ${day} à ${clockTime.format(date)}`;
};

/** @type {string | null} */
let naming = null;
const stopNaming = () => {
  naming = null;
  render();
};

/**
 * @param {string} id
 * @param {string} name
 */
const deviceForm = (id, name) => {
  const keep = h('button', { class: 'pill primary', type: 'submit' }, 'Garder');
  const submit = /** @param {SubmitEvent} event */ async (event) => {
    event.preventDefault();
    const wanted = String(new FormData(/** @type {HTMLFormElement} */ (event.target)).get('name')).trim();
    if (!wanted || wanted === name) return stopNaming();
    keep.disabled = true;
    try {
      await /** @type {LaptopSource} */ (source).renameDevice(id, wanted);
      stopNaming();
    } catch (error) {
      keep.disabled = false;
      toast(sentence(error.message), { failed: true });
    }
  };
  const leave = /** @param {KeyboardEvent} event */ (event) => {
    if (event.key !== 'Escape') return;
    event.stopPropagation();
    stopNaming();
  };
  return h('form', { class: 'naming', onsubmit: submit, onkeydown: leave }, h('input', { class: 'field', name: 'name', value: name, 'aria-label': "Nom de l'appareil", maxlength: 40, autocomplete: 'off' }), keep);
};

/**
 * Une ligne de la liste. `about` : ce qu'on en sait, une ligne par texte.
 * @param {{ id: string, name: string, picture: string, about: string[], isHere?: boolean, act?: HTMLElement }} device
 */
const deviceRow = ({ id, name, picture, about, isHere, act }) => {
  const badge = h('span', { class: `badge ${isHere ? 'on' : ''}` }, icon(picture, 17));
  if (naming === id) return h('li', {}, badge, deviceForm(id, name));
  const rename = () => {
    naming = id;
    render();
    /** @type {HTMLInputElement} */ (document.querySelector('.naming input')).select();
  };
  return h(
    'li',
    {},
    badge,
    h('span', { class: 'grow' }, h('strong', {}, name, h('button', { class: 'rename', type: 'button', 'aria-label': `Renommer ${name}`, onclick: rename }, icon('note', 13))), about.map((line) => h('span', { class: 'meta' }, line))),
    act,
  );
};

const hereRow = () => deviceRow({ id: 'laptop', name: /** @type {Setup} */ (source.state.setup).here ?? 'Ce PC', picture: 'laptop', about: ['Cet appareil, qui garde ta bibliothèque'], isHere: true });

/** @param {Device} device */
const phoneRow = (device) => {
  const { id, kind, added_at: added } = device;
  const name = device.name ?? phoneName(id);
  const [picture, type] = DEVICE_KINDS[/** @type {string} */ (kind)] ?? ['phone'];
  const remove = h(
    'button',
    {
      class: 'pill',
      type: 'button',
      'data-id': `device-${id}`,
      onclick: async () => {
        if (!remove.dataset.sure) {
          remove.dataset.sure = 'true';
          remove.textContent = 'Confirmer le retrait';
          return;
        }
        remove.disabled = true;
        try {
          await /** @type {LaptopSource} */ (source).revoke(id);
          if (invitation?.name === id) invitation = null;
          toast(`${name} retiré`);
          render();
        } catch (error) {
          remove.disabled = false;
          toast(sentence(error.message), { failed: true });
        }
      },
    },
    'Retirer',
  );
  const about = [[type, seenText(device)].filter(Boolean).join(' · '), added ? `${device.seen_at ? 'Relié' : 'Ajouté'} le ${dayAndMonth.format(new Date(added * 1000))}` : "Date d'ajout inconnue"];
  return deviceRow({ id, name, picture, about, act: remove });
};

export const devicesPage = () =>
  h('div', { class: 'settings assistants' }, h('div', { class: 'phones' }, invitation ? (invitedDevice() ? welcomed(/** @type {Device} */ (invitedDevice())) : invited()) : inviter(), phones().length > 0 && h('section', { class: 'who' }, h('h2', {}, 'Tes appareils'), h('ul', {}, hereRow(), phones().map(phoneRow)))));

/** Un QR code ne vaut plus après un changement de relais. */
export const forgetInvitation = () => {
  invitation = null;
};
