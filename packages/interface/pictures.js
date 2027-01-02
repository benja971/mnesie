// Les images d'une Source que Claude reçoit avec sa Fiche. Un paquet à côté du bouton Copier
// s'ouvre en bulle : en haut celles qui partent, en bas celles qui restent.
import { h, icon } from './dom.js';
import { cited, length, plural } from './entry.js';
import { wantsMotion } from './motion.js';

/** @typedef {HTMLButtonElement & { toggle?: (byKey: boolean) => void }} PackButton */

// Images proposées d'office. Les autres restent à un clic.
const KEPT = 4;
// claude.ai prend vingt fichiers par conversation, et le texte en est un.
const MOST = 19;

// Une image dans la bulle, avant d'être réduite.
const WIDTH = 91;
const HEIGHT = 162;
const GAP = 9;
const PER_ROW = 6;
const LEFT = { width: 44, height: 78, step: 52, row: 86 };
// Le paquet fermé en montre quatre, de la hauteur d'une ligne.
const PACK = { shown: 4, x: 15, step: 9, scale: 0.13 };
const MARGIN = 12;
const DEALING = 1000;
const SENDING = 340;
const LANDING = 260;

// Ce qui est connu de chaque Capture : ses images, puis le rang de celles à joindre.
/** @typedef {{ images: KeyImage[], kept: Set<KeyImage> }} Pictures */

/** @type {Map<string, Pictures | Promise<Pictures>>} */
const known = new Map();
/** @type {{ close: () => void, send: () => void } | null} */
let opened = null;

/**
 * @param {Source} source
 * @param {Entry} entry
 */
const read = (source, entry) => {
  const id = entry.capture_id;
  if (!known.has(id)) {
    const reading = /** @type {NonNullable<Source['pictures']>} */ (source.pictures)(entry).then((images) => {
      const wanted = cited(entry);
      const proofs = images.filter(({ artifact_id: image }) => wanted.has(image));
      const pictures = { images, kept: new Set(proofs.length ? proofs : images.filter(({ rank }) => rank < KEPT)) };
      known.set(id, pictures);
      return pictures;
    });
    reading.catch(() => known.delete(id));
    known.set(id, reading);
  }
  return /** @type {Pictures | Promise<Pictures>} */ (known.get(id));
};

/**
 * Les images à joindre à chaque Fiche, dans l'ordre de la vidéo. Les moins utiles cèdent la place.
 * @param {Source} source
 * @param {Entry[]} entries
 */
export const attached = async (source, entries) => {
  if (!source.pictures) return entries.map(() => []);
  const all = await Promise.all(entries.map((entry) => read(source, entry)));
  const lists = all.map(({ images, kept }) => images.filter((image) => kept.has(image)));
  const total = () => lists.reduce((sum, list) => sum + list.length, 0);
  while (total() > MOST) {
    const longest = lists.reduce((left, right) => (right.length > left.length ? right : left));
    const last = longest.reduce((left, right) => (right.rank > left.rank ? right : left));
    longest.splice(longest.indexOf(last), 1);
  }
  return lists;
};

export const isPackOpen = () => opened !== null;
/** Referme la bulle. Rend `true` si elle était ouverte. */
export const closePack = () => {
  if (!opened) return false;
  opened.close();
  return true;
};
/** Les images filent dans le bouton Copier de la fiche. */
export const sendPack = () => opened?.send();

/**
 * Le paquet d'une fiche, à ranger dans `box` à côté du bouton Copier. `closed` est appelé
 * quand la bulle se referme.
 * @param {Source} source
 * @param {Entry} entry
 * @param {HTMLElement} box
 * @param {() => void} closed
 */
export const pack = (source, entry, box, closed) => {
  if (!source.pictures || !entry.has_thumbnail) return null;
  const word = h('span', {});
  const button = h('button', { class: 'pack waiting', type: 'button', 'aria-expanded': 'false', 'data-act': 'pictures' }, word, icon('down', 12));

  /** @param {Pictures} pictures */
  const fill = ({ images, kept }) => {
    if (!images.length) {
      button.remove();
      return;
    }
    const bubble = h('div', { class: 'bubble', 'aria-hidden': 'true' });
    const seen = h('div', { class: 'told' });
    const unseen = h('div', { class: 'told apart' });
    const nodes = images.map((image) => {
      const node = h('button', { class: 'shot', type: 'button' }, h('img', { src: image.url, alt: '', draggable: 'false' }));
      node.addEventListener('click', () => {
        if (!kept.delete(image)) kept.add(image);
        show();
      });
      return node;
    });
    const sorting = h('div', { class: 'sorting', role: 'group', 'aria-label': 'Images à joindre' }, seen, nodes, unseen);
    let isOpen = false;
    /** @type {number | undefined} */
    let timer;
    /** @type {AbortController | undefined} */
    let listening;
    /** @type {boolean | undefined} */
    let byKeyboard;

    /**
     * @param {HTMLElement} node
     * @param {number} x
     * @param {number} y
     * @param {number} scale
     * @param {number} turn
     * @param {number} [wait]
     */
    const put = (node, x, y, scale, turn, wait = 0) => {
      node.style.transform = `translate(${x - WIDTH / 2}px, ${y - HEIGHT / 2}px) scale(${scale}) rotate(calc(${turn}deg * var(--fan, 1)))`;
      node.style.transitionDelay = `${wait}ms`;
    };

    /** @param {HTMLElement[]} within */
    const showPack = (within) => {
      const { offsetLeft: left, offsetTop: top, offsetWidth: width, offsetHeight: height } = button;
      Object.assign(bubble.style, { left: `${left}px`, top: `${top}px`, width: `${width}px`, height: `${height}px` });
      const middle = (Math.min(within.length, PACK.shown) - 1) / 2;
      nodes.forEach((node, index) => {
        const place = within.indexOf(node);
        const spot = Math.min(Math.max(place, 0), PACK.shown - 1);
        put(node, left + PACK.x + spot * PACK.step, top + height / 2, PACK.scale, place < 0 ? 0 : (spot - middle) * 7);
        node.style.zIndex = /** @type {any} */ (index);
        node.style.opacity = /** @type {any} */ (place >= 0 && place < PACK.shown ? 1 : 0);
      });
    };

    /**
     * @param {HTMLElement[]} within
     * @param {HTMLElement[]} without
     * @param {boolean} dealt
     */
    const showBubble = (within, without, dealt) => {
      const width = box.clientWidth;
      const columns = within.length > PER_ROW ? Math.ceil(within.length / 2) : within.length;
      const wide = Math.min(WIDTH, (width - GAP * (columns - 1)) / Math.max(columns, 1));
      const tall = (wide * HEIGHT) / WIDTH;
      const rows = Math.ceil(within.length / Math.max(columns, 1));
      const high = Math.max(HEIGHT, rows * tall + (rows - 1) * GAP);
      /** @param {number} order */
      const wait = (order) => (dealt ? 40 + order * 32 : 0);
      let y = box.offsetHeight + 12;
      seen.style.top = `${y}px`;
      y += seen.offsetHeight + 14;
      within.forEach((node, place) => {
        const row = Math.floor(place / columns);
        const inRow = row === rows - 1 ? within.length - row * columns : columns;
        const x = width / 2 + ((place % columns) - (inRow - 1) / 2) * (wide + GAP);
        const top = y + (high - rows * tall - (rows - 1) * GAP) / 2 + row * (tall + GAP);
        put(node, x, top + tall / 2, wide / WIDTH, place % 2 ? 1.2 : -1.2, wait(place));
        node.style.opacity = /** @type {any} */ (1);
      });
      y += high + 16;
      unseen.style.top = `${y}px`;
      y += unseen.offsetHeight + 10;
      const perRow = Math.floor((width - LEFT.width) / LEFT.step) + 1;
      without.forEach((node, place) => {
        put(node, LEFT.width / 2 + (place % perRow) * LEFT.step, y + LEFT.height / 2 + Math.floor(place / perRow) * LEFT.row, LEFT.width / WIDTH, 0, wait(within.length + place));
        node.style.opacity = /** @type {any} */ (0.6);
      });
      if (without.length) y += Math.ceil(without.length / perRow) * LEFT.row;
      Object.assign(bubble.style, { left: `${-MARGIN}px`, top: '-9px', width: `${width + 2 * MARGIN}px`, height: `${y + 15}px` });
    };

    const show = (dealt = false) => {
      const count = kept.size;
      const within = nodes.filter((_, index) => kept.has(images[index]));
      const without = nodes.filter((_, index) => !kept.has(images[index]));
      word.replaceChildren(...(isOpen ? ['Fermer'] : count ? [String(count), h('span', { class: 'unit' }, count > 1 ? ' images' : ' image')] : ['Sans image']));
      button.setAttribute('aria-label', isOpen ? 'Fermer le choix des images' : `Choisir les images à joindre : ${count ? plural(count, 'image') : 'aucune'}`);
      button.setAttribute('aria-expanded', String(isOpen));
      button.style.setProperty('--shown', /** @type {any} */ (Math.min(count, PACK.shown)));
      seen.replaceChildren(
        h('strong', { role: 'status' }, count === 0 ? 'Claude ne verra aucune image' : count === 1 ? 'Claude verra cette image' : `Claude verra ces ${count} images`),
        count === 0 ? 'Il recevra seulement le texte de la fiche.' : `${count === 1 ? 'Elle part' : 'Elles partent'} avec le texte quand tu copies. Clique pour en retirer.`,
      );
      unseen.replaceChildren(h('strong', {}, without.length ? 'Il ne verra pas celles-ci' : 'Toutes les images partent'), without.length ? ' · clique pour en ajouter' : '');
      nodes.forEach((node, index) => {
        const { time_secs: at } = images[index];
        const name = `Image ${index + 1}${at === undefined ? '' : `, à ${length(at) || '0:00'}`}`;
        const isKept = kept.has(images[index]);
        node.setAttribute('aria-label', name);
        node.setAttribute('aria-pressed', String(isKept));
        node.title = isKept ? 'Retirer' : 'Ajouter';
        node.style.zIndex = '';
      });
      sorting.inert = !isOpen;
      if (isOpen) showBubble(within, without, dealt);
      else showPack(within);
    };

    /**
     * @param {string | null} name
     * @param {number} [duration]
     */
    const pose = (name, duration) => {
      clearTimeout(timer);
      box.classList.remove('sending', 'landing');
      if (name) box.classList.add(name);
      if (duration) timer = setTimeout(() => box.classList.remove(/** @type {string} */ (name)), duration);
    };
    const close = () => {
      if (!isOpen) return;
      isOpen = false;
      opened = null;
      /** @type {AbortController} */ (listening).abort();
      if (sorting.contains(document.activeElement)) {
        if (byKeyboard) button.focus({ preventScroll: true });
        else /** @type {Element} */ (document.activeElement).blur();
      }
      box.classList.remove('open');
      button.style.width = '';
      show();
      closed();
    };
    /** @param {boolean} byKey */
    const open = (byKey) => {
      closePack();
      isOpen = true;
      byKeyboard = byKey;
      // « Fermer » est plus court : le paquet garde sa place dans la ligne.
      button.style.width = `${button.offsetWidth}px`;
      opened = { close, send };
      pose(null);
      box.classList.add('open');
      show(true);
      // Les retards ne valent que pour l'arrivée : ensuite chaque image répond tout de suite.
      timer = setTimeout(() => nodes.forEach((node) => (node.style.transitionDelay = '')), DEALING);
      listening = new AbortController();
      const { signal } = listening;
      document.addEventListener('pointerdown', (event) => box.contains(/** @type {Node} */ (event.target)) || close(), { signal });
      window.addEventListener('resize', () => show(), { signal });
      if (byKey) nodes[0].focus({ preventScroll: true });
      const card = /** @type {HTMLElement} */ (box.closest('.card'));
      const hidden = card.getBoundingClientRect().top + box.offsetTop - card.scrollTop + parseFloat(bubble.style.height) + MARGIN - card.getBoundingClientRect().bottom;
      if (hidden > 0) card.scrollBy({ top: hidden, behavior: wantsMotion() ? 'smooth' : 'auto' });
    };
    const send = () => {
      if (!wantsMotion()) {
        close();
        return;
      }
      const main = /** @type {HTMLElement} */ (box.querySelector('.main'));
      const within = nodes.filter((_, index) => kept.has(images[index]));
      pose('sending');
      within.forEach((node, place) => {
        put(node, main.offsetLeft + main.offsetWidth / 2, main.offsetTop + main.offsetHeight / 2, 0.06, 0, place * 35);
        node.style.opacity = /** @type {any} */ (0);
      });
      timer = setTimeout(() => {
        close();
        pose('landing', LANDING);
      }, SENDING + within.length * 35);
    };

    sorting.addEventListener('keydown', (event) => {
      const step = /** @type {Record<string, number>} */ ({ ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 })[event.key];
      if (!step) return;
      event.preventDefault();
      /** @type {HTMLElement} */ (nodes.at((nodes.indexOf(/** @type {HTMLButtonElement} */ (document.activeElement)) + step) % nodes.length)).focus({ preventScroll: true });
    });
    /** @type {PackButton} */ (button).toggle = (byKey) => (isOpen ? close() : open(byKey));
    button.classList.remove('waiting');
    box.prepend(bubble);
    box.append(sorting);
    // Un paquet pas encore dans la page n'a pas de place : elle est prise à son arrivée.
    const arrived = new ResizeObserver(() => {
      if (!box.isConnected) arrived.disconnect();
      else if (!isOpen) {
        box.classList.add('still');
        show();
        requestAnimationFrame(() => box.classList.remove('still'));
      }
    });
    arrived.observe(box);
    show();
  };

  const pictures = read(source, entry);
  if (pictures instanceof Promise) pictures.then(fill, () => button.remove());
  else queueMicrotask(() => fill(pictures));
  return button;
};
