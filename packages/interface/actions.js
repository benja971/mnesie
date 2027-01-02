// Copier, confirmer, proposer : ce que les actions rapides partagent sur tous les écrans.
import { h, icon, keys } from './dom.js';
import { fly, nudge, retreat, wantsMotion } from './motion.js';
import { android } from './phone.js';

const TOAST = 2200;
const UNDO = 7000;
const TICK = 1400;

// Une boîte de dialogue ouverte passe devant toute la page, et rend le reste inerte.
const front = () => [.../** @type {NodeListOf<HTMLElement>} */ (document.querySelectorAll('dialog[open]'))].at(-1) ?? document.body;

/** @type {number | undefined} */
let hiding;
/**
 * Dit en bas de l'écran ce qui vient de se passer. `from` : l'image qui part s'y ranger.
 * `undo` : ce que fait son bouton « Annuler ».
 * @param {string} text
 * @param {{ image?: string, from?: Element, failed?: boolean, undo?: () => void }} [options]
 */
export const toast = (text, { image, from, failed = false, undo } = {}) => {
  document.querySelector('.toast')?.remove();
  clearTimeout(hiding);
  const picture = image && h('img', { src: image, alt: '' });
  const node = h('div', { class: `toast ${failed ? 'failed' : ''}`, role: failed ? 'alert' : 'status' }, picture || icon(failed ? 'cross' : 'check', 16), h('span', {}, text), undo && h('button', { class: 'undo', type: 'button', onclick: () => (node.remove(), undo()) }, 'Annuler'));
  front().append(node);
  if (picture && from) fly(from, picture, front());
  hiding = setTimeout(() => {
    node.classList.add('gone');
    setTimeout(() => node.remove(), 200);
  }, undo ? UNDO : TOAST);
};

/**
 * Copie un texte. Rend `true` si Android le montre déjà lui-même.
 * @param {string} text
 */
export const copyText = async (text) => {
  // La WebView d'Android peut refuser le presse-papiers à une page.
  if (android) return android.copy(text);
  await navigator.clipboard.writeText(text);
  return false;
};

// La fenêtre du PC sait copier des fichiers, ce qu'une page ne peut pas faire.
const fileCopier = () => globalThis.webkit?.messageHandlers?.copy;

/**
 * Copie des Fiches et leurs images. `preparing` donne `text`, avec les chemins des images,
 * `attached`, sans eux, et `images`, ces chemins.
 * @param {Promise<{ text: string, attached: string, images: string[] }>} preparing
 */
export const copyWithPictures = async (preparing) => {
  if (fileCopier()) {
    await /** @type {NonNullable<ReturnType<typeof fileCopier>>} */ (fileCopier()).postMessage(await preparing);
    return;
  }
  // Un navigateur n'accepte la copie que demandée pendant le clic : le texte suit.
  await navigator.clipboard.write([new ClipboardItem({ 'text/plain': preparing.then(({ text }) => new Blob([text], { type: 'text/plain' })) })]);
};

/**
 * @param {CanvasImageSource} picture
 * @param {number} width
 * @param {number} height
 */
const toPng = async (picture, width, height) => {
  if (!width) throw new Error("la vidéo n'est pas encore affichée.");
  const canvas = h('canvas', { width, height });
  /** @type {CanvasRenderingContext2D} */ (canvas.getContext('2d')).drawImage(picture, 0, 0, width, height);
  return /** @type {Promise<Blob>} */ (new Promise((done, refused) => canvas.toBlob((blob) => (blob ? done(blob) : refused(new Error('elle est trop grande.'))), 'image/png')));
};
/** @param {string} url */
const download = async (url) => {
  const response = await fetch(url);
  if (!response.ok) throw new Error(`elle est illisible (${response.status}).`);
  const blob = await response.blob();
  if (blob.type === 'image/png') return blob;
  const picture = await createImageBitmap(blob);
  return toPng(picture, picture.width, picture.height);
};

/**
 * Copie une image : son adresse, ou la vidéo ouverte dont on garde l'image affichée.
 * @param {string | HTMLVideoElement} source
 */
export const copyImage = (source) =>
  // Les navigateurs n'acceptent une image que demandée pendant la touche ou le clic :
  // la promesse leur est donnée tout de suite, l'image suit.
  navigator.clipboard.write([new ClipboardItem({ 'image/png': source instanceof HTMLVideoElement ? toPng(source, source.videoWidth, source.videoHeight) : download(source) })]);

/**
 * L'icône d'un bouton devient une coche, puis revient.
 * @param {Element | null | undefined} button
 */
export const tick = (button) => {
  const before = button?.querySelector('.icon');
  if (!before || /** @type {Element} */ (button).querySelector('.tick')) return;
  const done = icon('check', /** @type {any} */ (before.getAttribute('width')));
  done.classList.add('tick');
  before.replaceWith(done);
  nudge(button);
  setTimeout(() => done.replaceWith(before), TICK);
};

/** @typedef {{ label: string, picture: string, key?: string | null, main?: boolean, run: () => void }} Item */

/** @type {(() => void) | null} */
let closeMenu = null;
export const isMenuOpen = () => closeMenu !== null;
export const leaveMenu = () => closeMenu?.();

/**
 * @param {Item} item
 * @param {() => void} close
 */
const itemButton = ({ label, picture, key, main, run }, close) =>
  h(
    'button',
    { type: 'button', role: 'menuitem', class: main && 'main', 'data-key': key, onclick: () => (close(), run()) },
    icon(picture, 16),
    h('span', { class: 'grow' }, label),
    key && keys(key),
  );

/**
 * Menu de toutes les actions, avec leurs touches. `at` : un point, ou le bouton cliqué.
 * @param {Item[]} items
 * @param {Element | { x: number, y: number }} at
 */
export const openMenu = (items, at) => {
  leaveMenu();
  const before = document.activeElement;
  const close = () => {
    if (closeMenu !== close) return;
    closeMenu = null;
    listening.abort();
    menu.remove();
    before?.focus({ preventScroll: true });
  };
  const listening = new AbortController();
  const menu = h('div', { class: 'actions', role: 'menu', 'aria-label': 'Actions' }, items.map((item) => itemButton(item, close)));
  closeMenu = close;
  front().append(menu);
  const box = at instanceof Element ? at.getBoundingClientRect() : { left: at.x, right: at.x, top: at.y, bottom: at.y };
  const { offsetWidth: width, offsetHeight: height } = menu;
  const left = at instanceof Element ? box.right - width : box.left;
  const below = box.bottom + height + 14 <= innerHeight;
  const top = below ? box.bottom + 6 : box.top - height - 6;
  Object.assign(menu.style, {
    left: `${Math.max(8, Math.min(left, innerWidth - width - 8))}px`,
    top: `${Math.max(8, Math.min(top, innerHeight - height - 8))}px`,
    transformOrigin: `${at instanceof Element ? 'right' : 'left'} ${below ? 'top' : 'bottom'}`,
  });
  /** @type {HTMLElement} */ (menu.firstChild).focus({ preventScroll: true });
  menu.addEventListener('keydown', (event) => {
    event.stopPropagation();
    if (event.key === 'Escape' || event.key === 'Tab') {
      event.preventDefault();
      close();
      return;
    }
    const step = /** @type {Record<string, number>} */ ({ ArrowDown: 1, ArrowUp: -1 })[event.key];
    const buttons = /** @type {HTMLElement[]} */ ([...menu.children]);
    if (step) {
      event.preventDefault();
      /** @type {HTMLElement} */ (buttons.at((buttons.indexOf(/** @type {HTMLElement} */ (document.activeElement)) + step) % buttons.length)).focus();
    } else if (!event.ctrlKey && !event.metaKey && !event.altKey) {
      const wanted = buttons.find((button) => button.dataset.key?.split(' ').at(-1) === event.key.toUpperCase());
      if (wanted) {
        event.preventDefault();
        wanted.click();
      }
    }
  });
  const { signal } = listening;
  document.addEventListener('pointerdown', (event) => menu.contains(/** @type {Node} */ (event.target)) || close(), { signal, capture: true });
  document.addEventListener('scroll', close, { signal, capture: true });
  window.addEventListener('resize', close, { signal });
  window.addEventListener('blur', close, { signal });
};

/**
 * Le geste retour d'Android referme `dialog` au lieu de quitter l'écran. `keep` garde l'étape ajoutée.
 * @param {HTMLDialogElement} dialog
 */
export const closeOnBack = (dialog) => {
  let left = false;
  const back = () => {
    left = true;
    dialog.close();
  };
  history.pushState(null, '', location.href);
  window.addEventListener('popstate', back, { once: true });
  dialog.addEventListener('close', () => {
    window.removeEventListener('popstate', back);
    if (!left) history.back();
  });
  return { keep: () => (left = true) };
};

/**
 * Les mêmes actions au doigt : elles montent du bas de l'écran.
 * @param {Item[]} items
 * @param {any} heading
 */
export const openSheet = (items, heading) => {
  const sheet = h('dialog', { class: 'choices', 'aria-label': 'Actions' }, h('div', { class: 'about' }, heading), items.map((item) => itemButton(item, () => sheet.close())));
  sheet.addEventListener('click', (event) => event.target === sheet && sheet.close());
  closeOnBack(sheet);
  sheet.addEventListener('close', () => retreat(sheet, () => [{ transform: 'none', opacity: 1 }, { transform: 'translateY(105%)', opacity: 0 }]));
  document.body.append(sheet);
  // Au doigt, aucun bouton n'a à montrer le contour du clavier.
  sheet.setAttribute('tabindex', '-1');
  sheet.showModal();
  sheet.focus();
  android?.tap();
};

/** Attend que la coche soit dessinée. */
export const ticked = () => new Promise((done) => setTimeout(done, wantsMotion() ? 260 : 120));
