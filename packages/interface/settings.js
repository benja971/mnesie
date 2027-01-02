// Les Paramètres et leurs pages, et les sessions des assistants.
import { toast } from './actions.js';
import { aiAbout, aiOnPhone, aiPage } from './ai-page.js';
import { compact, render, source, update } from './app-state.js';
import { assistantParts } from './assistants.js';
import { dayGroup } from './dates.js';
import { devicesPage, forgetInvitation, phones } from './devices.js';
import { h, icon } from './dom.js';
import { plural } from './entry.js';
import { empty, entryLink, panel, thumbnail } from './parts.js';
import { relayPage } from './relay-page.js';
import { helpers, knownAi, laptopStatus, liveSessions } from './status.js';
import { tidySetting } from './tidy.js';

const startupSetting = () => {
  const isOn = /** @type {Setup} */ (source.state.setup).opens_with_session;
  const change = async () => {
    const wanted = toggle.getAttribute('aria-checked') !== 'true';
    toggle.setAttribute('aria-checked', String(wanted));
    try {
      await /** @type {LaptopSource} */ (source).openWithSession(wanted);
    } catch (error) {
      toggle.setAttribute('aria-checked', String(!wanted));
      toast(`Réglage pas enregistré : ${error.message}`, { failed: true });
    }
  };
  const toggle = h('button', { class: 'switch', type: 'button', role: 'switch', 'aria-checked': String(isOn), 'aria-labelledby': 'startup', 'aria-describedby': 'startup-more', 'data-id': 'startup', onclick: change });
  return h(
    'section',
    {},
    h('h2', {}, 'Démarrage'),
    h('div', { class: 'setting' }, h('div', { class: 'grow' }, h('strong', { id: 'startup' }, 'Ouvrir Mnésie au démarrage du PC'), h('p', { class: 'muted', id: 'startup-more' }, "La fenêtre s'ouvre avec ta session.")), toggle),
  );
};

/** @type {Set<string>} */
const openedSessions = new Set();
const assistants = () => assistantParts({ source, dayGroup, thumbnail, entryLink, laptopStatus, rerender: render, opened: openedSessions, isApart: !compact.matches });

const assistantsPage = () => {
  const { who, may, journal } = assistants();
  // Sur un téléphone il n'y a rien à régler : la page sert surtout à suivre les sessions.
  return h('div', { class: 'settings assistants' }, who(), compact.matches && journal({ isTitled: true }), may());
};

/** Ce qui se règle d'un geste : le démarrage sur le PC, la dictée sur le téléphone. */
const generalSettings = () =>
  source.state.setup
    ? // Absent si la fenêtre n'est pas installée : l'app est alors ouverte dans un navigateur.
      typeof source.state.setup.opens_with_session === 'boolean' && startupSetting()
    : compact.matches && h('section', {}, h('h2', {}, 'Partage'), tidySetting());

/** @returns {{ id: string, name: string, picture: string, about?: string, show: () => any }[]} */
const settingsPages = () =>
  /** @type {ReturnType<typeof settingsPages>} */ ([
    !compact.matches && generalSettings() && { id: 'general', name: 'Général', picture: 'settings', show: () => h('div', { class: 'settings' }, generalSettings()) },
    source.state.setup && { id: 'appareils', name: 'Appareils', picture: 'phone', about: phones().length ? `${plural(phones().length, 'appareil')} ${phones().length > 1 ? 'reliés' : 'relié'}` : 'Relier un téléphone ou une tablette', show: devicesPage },
    source.state.setup && { id: 'relais', name: 'Relais', picture: 'relay', about: source.state.setup.relay.is_public ? 'Celui du projet' : new URL(source.state.setup.relay.url).host, show: () => relayPage(/** @type {Parameters<typeof relayPage>[0]} */ ({ source, count: phones().length, rerender: render, update, moved: forgetInvitation })) },
    { id: 'ia', name: 'IA', picture: 'claude', about: aiAbout(knownAi()), show: () => (source.state.setup ? aiPage(/** @type {Parameters<typeof aiPage>[0]} */ ({ source, rerender: render, update })) : aiOnPhone(knownAi(), source)) },
    {
      id: 'assistants',
      name: 'Assistants',
      picture: 'assistant',
      about: helpers().length ? [helpers().map(({ name }) => name).join(', '), liveSessions().length && `${plural(liveSessions().length, 'session')} en cours`].filter(Boolean).join(' · ') : 'Aucun connecté',
      show: assistantsPage,
    },
  ].filter(Boolean));

/** @param {string} id */
export const settingsScreen = (id) => {
  const pages = settingsPages();
  const back = /** @param {string} href */ (href) => compact.matches && h('a', { class: 'round', href, 'aria-label': 'Retour' }, icon('back'));
  const chosen = pages.find((page) => page.id === id);
  if (compact.matches) {
    if (chosen) return panel([back('#/parametres'), chosen.name], null, h('div', { class: 'scroll', 'data-scroll': `settings-${id}` }, chosen.show()));
    return panel(
      [back('#/bibliotheque'), 'Paramètres'],
      null,
      h('div', { class: 'scroll', 'data-scroll': 'settings' }, h('div', { class: 'settings' }, generalSettings(), h('nav', { class: 'entries', 'aria-label': 'Pages des paramètres' }, pages.map((page) => h('a', { href: `#/parametres/${page.id}` }, icon(page.picture, 18), h('span', { class: 'grow' }, h('strong', {}, page.name), h('span', { class: 'meta' }, page.about)), icon('forward', 13)))))),
    );
  }
  const page = chosen ?? pages[0];
  return panel(
    'Paramètres',
    null,
    h(
      'div',
      { class: `pages ${pages.length > 1 ? '' : 'single'}` },
      pages.length > 1 && h('nav', { 'aria-label': 'Pages des paramètres' }, pages.map((other) => h('a', { class: 'nav', href: `#/parametres/${other.id}`, 'aria-current': other === page && 'page' }, icon(other.picture), other.name))),
      h('div', { class: 'scroll', 'data-scroll': `settings-${page.id}` }, page.show()),
    ),
  );
};

export const sessionsScreen = () => {
  const journal = assistants().journal({ isTitled: false });
  return panel(
    [compact.matches && h('a', { class: 'round', href: '#/parametres/assistants', 'aria-label': 'Retour' }, icon('back')), 'Sessions'],
    h('a', { class: 'pill', href: '#/parametres/assistants' }, 'Assistants'),
    journal ? h('div', { class: 'scroll', 'data-scroll': 'sessions' }, h('div', { class: 'settings assistants' }, journal)) : empty('Aucune session', "Connecte un assistant dans les Paramètres. Tu verras ici ce qu'il cherche et ce qu'il ajoute."),
  );
};
