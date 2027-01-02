// Transitions. Entre deux écrans du téléphone, celui qu'on quitte reste affiché, inerte, le
// temps du mouvement. Seuls `transform` et `opacity` bougent, sauf la couleur des puces :
// le processeur graphique s'en charge seul.
import { h, icon } from './dom.js';

const SMOOTH = 'cubic-bezier(0.2, 0, 0, 1)';
const OPENING = 460;
const REARRANGING = 300;
const GLIDING = 140;
const HIDDEN = { opacity: 0 };
const VISIBLE = { opacity: 1 };

/** @typedef {{ leaving: HTMLElement | null, arriving: HTMLElement | null, added: HTMLElement[], animations: Animation[] }} Motion */
/** @typedef {(leaving: HTMLElement, arriving: HTMLElement, stages: { ready: () => void, ended: () => void }) => void} Transition */

const calm = matchMedia('(prefers-reduced-motion: reduce)');
/** @type {Motion | null} */
let current = null;

export const isMoving = () => current !== null;
export const wantsMotion = () => !calm.matches;

/**
 * @param {Element} node
 * @param {Keyframe} from
 * @param {Keyframe} to
 * @param {number} duration
 * @param {number} [delay]
 */
const play = (node, from, to, duration, delay = 0) =>
  node.animate([from, to], { duration, delay, easing: SMOOTH, fill: 'both' });

/**
 * `swell` gonfle, `land` se pose, `fold` se referme. Durées et courbes : `:root` de `app.css`.
 * @param {string} name
 */
const timing = (name) => {
  const [, duration, easing] = /** @type {RegExpExecArray} */ (/^([\d.]+)ms\s+(.*)$/s.exec(getComputedStyle(document.documentElement).getPropertyValue(`--${name}`).trim()));
  return { duration: Number(duration), easing };
};
/**
 * @param {Element} node
 * @param {Keyframe[]} frames
 * @param {string} name
 * @param {KeyframeAnimationOptions} [options]
 */
const spring = (node, frames, name, options = {}) => node.animate(frames, { ...timing(name), fill: 'backwards', ...options });

/**
 * @param {number} x
 * @param {number} [y]
 */
const shift = (x, y = 0) => ({ transform: `translate(${x}px, ${y}px)` });

/** Termine le mouvement en cours. */
export const settle = () => {
  if (!current) return;
  const { leaving, arriving, added, animations } = current;
  current = null;
  animations.forEach((animation) => animation.cancel());
  [leaving, ...added].forEach((node) => node?.remove());
  arriving?.classList.remove('arriving', 'above');
};

/**
 * @param {HTMLElement} leaving
 * @param {HTMLElement} arriving
 * @param {HTMLElement} above
 * @param {HTMLElement[]} [added]
 */
const begin = (leaving, arriving, above, added = []) => {
  leaving.inert = true;
  leaving.classList.add('leaving');
  arriving.classList.add('arriving');
  above.classList.add('above');
  document.body.append(...added);
  /** @type {Motion} */
  const motion = { leaving, arriving, added, animations: [] };
  current = motion;
  return motion;
};

/**
 * @param {Motion} motion
 * @param {Animation[]} animations
 * @param {() => void} ended
 */
const run = (motion, animations, ended) => {
  motion.animations = animations;
  Promise.all(animations.map((animation) => animation.finished)).then(
    () => {
      settle();
      ended();
    },
    () => {},
  );
};

/** @param {Element} node */
const place = (node) => {
  const { x, y, width, height } = node.getBoundingClientRect();
  return { x, y, width, height };
};
// Tout l'écran de recherche, découpé à la forme du champ. Mesuré depuis le bas : le clavier
// peut changer la hauteur de la page pendant le mouvement.
/** @param {ReturnType<typeof place>} box */
const asField = ({ x, y, width, height }) => {
  const below = innerHeight - y - height;
  return `inset(calc(100% - ${below + height}px) ${innerWidth - x - width}px ${below}px ${x}px round ${height / 2}px)`;
};

/**
 * Sur le téléphone, le champ flottant gonfle jusqu'à remplir l'écran. Il ne quitte jamais sa place.
 * @type {Transition}
 */
export const openSearch = (leaving, arriving, { ready, ended }) => {
  const from = place(/** @type {HTMLElement} */ (leaving.querySelector('.dock .find')));
  const plus = /** @type {HTMLElement} */ (leaving.querySelector('.dock .plus'));
  const button = /** @type {HTMLElement} */ (plus.cloneNode(true));
  const spot = place(plus);
  button.classList.add('travelling');
  Object.assign(button.style, { left: `${spot.x}px`, top: `${spot.y}px` });
  const motion = begin(leaving, arriving, arriving, [button]);
  /** @type {HTMLElement} */ (leaving.querySelector('.dock')).style.visibility = 'hidden';
  // Le clavier ne s'ouvre que si le champ est choisi pendant le geste.
  ready();
  const page = /** @type {HTMLElement} */ (arriving.querySelector('.finding'));
  const thumbs = [...page.querySelectorAll('.result > .thumb')].filter((node) => node.getBoundingClientRect().top < innerHeight).slice(0, 9).reverse();
  run(
    motion,
    [
      page.animate(
        [
          { clipPath: asField(from), easing: 'cubic-bezier(0.3, 0, 0.5, 1)' },
          { clipPath: 'inset(46% 0px 0px 0px round 46% 54% 0% 0% / 30% 18% 0% 0%)', offset: 0.36, easing: 'cubic-bezier(0.2, 0, 0.2, 1)' },
          { clipPath: 'inset(0% 0px 0px 0px round 0% 0% 0% 0% / 0% 0% 0% 0%)' },
        ],
        { duration: OPENING },
      ),
      spring(/** @type {HTMLElement} */ (page.querySelector('.ask')), [{ marginRight: `${innerWidth - from.x - from.width}px` }, { marginRight: `${from.x}px` }], 'swell'),
      button.animate([{ transform: 'none' }, { transform: 'translateX(-40px) scale(0)' }], { ...timing('fold'), fill: 'forwards' }),
      ...thumbs.map((node, rank) => spring(node, [{ scale: 0.2 }, { scale: 1 }], 'land', { delay: 60 + rank * 28 })),
    ],
    ended,
  );
};

/**
 * L'écran de recherche rentre dans son champ, puis le bouton + revient.
 * @type {Transition}
 */
export const closeSearch = (leaving, arriving, { ended }) => {
  const motion = begin(leaving, arriving, leaving);
  const to = place(/** @type {HTMLElement} */ (arriving.querySelector('.dock .find')));
  const page = /** @type {HTMLElement} */ (leaving.querySelector('.finding'));
  const { duration, easing } = timing('fold');
  run(
    motion,
    [
      page.animate([{ clipPath: 'inset(0px 0px 0px 0px round 0px)' }, { clipPath: asField(to) }], { duration: duration * 1.2, easing, fill: 'forwards' }),
      play(page, VISIBLE, HIDDEN, 90, duration * 1.2),
      play(/** @type {HTMLElement} */ (page.querySelector('.ask')), { marginRight: `${to.x}px` }, { marginRight: `${innerWidth - to.x - to.width}px` }, duration * 1.2),
      spring(/** @type {HTMLElement} */ (arriving.querySelector('.dock .plus')), [{ scale: 0 }, { scale: 1 }], 'land', { delay: duration * 0.7 }),
    ],
    ended,
  );
};

const LIST = '[data-scroll="list"]';
const looks = () => new Map([...document.querySelectorAll(':is(.chip, .kind, .nav)[data-id]')].map((chip) => [chip.dataset.id, chip]));
/** @param {{ backgroundColor: string, color: string }} style */
const colors = ({ backgroundColor, color }) => ({ backgroundColor, color });

/**
 * Retient la place de chaque fiche affichée. La fonction rendue s'appelle une fois la liste
 * filtrée ou triée : les fiches gardées glissent, les autres apparaissent ou s'effacent.
 * @param {{ arrival?: boolean }} [options]
 * @returns {((ended: () => void) => void) | null}
 */
export const rearrange = ({ arrival = false } = {}) => {
  const list = document.querySelector(LIST);
  if (!list) return null;
  const area = list.getBoundingClientRect();
  /** @param {DOMRect} box */
  const isSeen = ({ top, bottom }) => bottom > area.top && top < area.bottom;
  /** @param {HTMLElement} node */
  const measure = (node) => {
    const box = node.getBoundingClientRect();
    const { font, color } = getComputedStyle(node);
    return { node, box, seen: isSeen(box), font, color };
  };
  const before = new Map([.../** @type {NodeListOf<HTMLElement>} */ (list.querySelectorAll('[data-move]'))].map((node) => [node.dataset.move, measure(node)]));
  const chips = new Map([...looks()].map(([id, chip]) => [id, { pressed: chip.ariaPressed ?? chip.ariaCurrent, ...colors(getComputedStyle(chip)) }]));
  const card = document.querySelector('.split > .card')?.dataset.scroll;

  return (ended) => {
    const main = /** @type {HTMLElement} */ (document.querySelector('main'));
    const fresh = [.../** @type {NodeListOf<HTMLElement>} */ (/** @type {HTMLElement} */ (main.querySelector(LIST)).querySelectorAll('[data-move], .empty'))].map(measure);
    /** @type {Animation[]} */
    const animations = [];
    for (const { node, box, seen } of fresh) {
      const old = before.get(node.dataset.move);
      if (old && (seen || !old.seen)) {
        before.delete(node.dataset.move);
        // L'image déjà décodée : la nouvelle clignoterait.
        const image = old.node.querySelector('img.thumb[src]');
        if (image) node.querySelector('img.thumb')?.replaceWith(image);
      }
      if (!seen) continue;
      if (old?.seen) {
        const [x, y] = [old.box.x - box.x, old.box.y - box.y];
        if (x || y) animations.push(arrival ? spring(node, [shift(x, y), shift(0)], 'land') : play(node, shift(x, y), shift(0), REARRANGING));
      } else if (arrival) {
        // Ce qui arrive sort du haut de la liste.
        animations.push(spring(node, [{ transform: `translateY(${-box.height}px) scale(0.7)` }, { transform: 'none' }], 'land'), play(node, HIDDEN, VISIBLE, 160));
      } else {
        animations.push(play(node, { ...HIDDEN, transform: 'scale(0.96)' }, { ...VISIBLE, transform: 'none' }, REARRANGING * 0.7, REARRANGING * 0.15));
      }
    }
    const ghosts = h('div', { class: 'ghosts', 'aria-hidden': 'true' });
    ghosts.inert = true;
    Object.assign(ghosts.style, { left: `${area.x}px`, top: `${area.y}px`, width: `${area.width}px`, height: `${area.height}px` });
    for (const { node, box, seen, font, color } of before.values()) {
      if (!seen) continue;
      Object.assign(node.style, { position: 'absolute', margin: 0, font, color, left: `${box.x - area.x}px`, top: `${box.y - area.y}px`, width: `${box.width}px`, height: `${box.height}px` });
      ghosts.append(node);
      animations.push(play(node, VISIBLE, HIDDEN, REARRANGING * 0.6));
    }
    main.append(ghosts);
    for (const [id, chip] of looks()) {
      const old = chips.get(id);
      if (old && old.pressed !== (chip.ariaPressed ?? chip.ariaCurrent)) animations.push(play(chip, colors(old), colors(getComputedStyle(chip)), REARRANGING * 0.7));
    }
    const shownCard = main.querySelector('.split > .card');
    if (card && shownCard && shownCard.dataset.scroll !== card) animations.push(play(shownCard, HIDDEN, VISIBLE, REARRANGING * 0.7));
    const motion = { leaving: null, arriving: null, added: [ghosts], animations: [] };
    current = motion;
    run(motion, animations, ended);
  };
};

/** @typedef {{ list: HTMLElement, box: HTMLElement, stop: () => void }} Glide */

/** @type {Glide | null} */
let gliding = null;
/**
 * Le fond de la sélection passe d'une ligne à l'autre. Touche maintenue, il repart d'où il est.
 * @param {HTMLElement} from
 * @param {HTMLElement} to
 */
export const glide = (from, to) => {
  const list = /** @type {HTMLElement} */ (to.parentElement);
  const start = gliding?.list === list ? gliding.box.offsetTop + new DOMMatrix(getComputedStyle(gliding.box).transform).f : from.offsetTop;
  gliding?.stop();
  if (!wantsMotion() || from.parentElement !== list) return;
  const box = h('div', { class: 'glide', 'aria-hidden': 'true' });
  Object.assign(box.style, { top: `${to.offsetTop}px`, left: `${to.offsetLeft}px`, width: `${to.offsetWidth}px`, height: `${to.offsetHeight}px` });
  list.prepend(box);
  list.classList.add('gliding');
  const motion = {
    list,
    box,
    stop: () => {
      gliding = null;
      box.remove();
      list.classList.remove('gliding');
    },
  };
  gliding = motion;
  play(box, shift(0, start - to.offsetTop), shift(0), GLIDING).finished.then(() => gliding === motion && motion.stop(), () => {});
};

/**
 * L'image cliquée part se ranger à sa nouvelle place. `layer` : ce qui est au premier plan.
 * @param {Element | DOMRect} from
 * @param {HTMLImageElement} target
 * @param {Element} [layer]
 */
export const fly = (from, target, layer = document.body) => {
  const start = from instanceof Element ? from.getBoundingClientRect() : from;
  const end = target.getBoundingClientRect();
  if (!wantsMotion() || !start.width || !end.width) return;
  const image = h('img', { class: 'flying', src: target.currentSrc || target.src, alt: '' });
  Object.assign(image.style, { left: `${end.x}px`, top: `${end.y}px`, width: `${end.width}px`, height: `${end.height}px`, borderRadius: getComputedStyle(target).borderRadius });
  layer.append(image);
  target.style.visibility = 'hidden';
  const land = () => {
    image.remove();
    target.style.visibility = '';
  };
  spring(image, [{ transform: `translate(${start.x - end.x}px, ${start.y - end.y}px) scale(${start.width / end.width}, ${start.height / end.height})` }, { transform: 'none' }], 'land').finished.then(land, land);
};

/** @type {KeyframeAnimationOptions} */
const RETURNING = { duration: 240, easing: 'cubic-bezier(0.3, 0, 0.1, 1)', fill: 'forwards' };

/**
 * Un petit rebond, quand quelque chose arrive dans `node`.
 * @param {Element | null | undefined} node
 */
export const nudge = (node) => {
  if (node && wantsMotion()) node.animate([{ scale: 1 }, { scale: 0.95, offset: 0.3 }, { scale: 1.07, offset: 0.62 }, { scale: 0.99, offset: 0.85 }, { scale: 1 }], { duration: 460, easing: 'ease-in-out' });
};

/**
 * Ce qui quitte l'écran descend et s'efface, puis disparaît de la page.
 * @param {HTMLElement} node
 */
export const sink = (node) => {
  if (!wantsMotion()) {
    node.remove();
    return;
  }
  node.inert = true;
  const ended = () => node.remove();
  node.animate([{ opacity: 1, translate: '0 0', scale: 1 }, { opacity: 0, translate: '0 40px', scale: 0.7 }], RETURNING).finished.then(ended, ended);
};

const WOBBLE = [
  { borderRadius: '29px', offset: 0 },
  { borderRadius: '26px 26px 42% 58% / 26px 26px 34% 22%', offset: 0.2 },
  { borderRadius: '16px 16px 20% 9% / 16px 16px 12% 24%', offset: 0.45 },
];
/**
 * La boîte de recherche : une barre, d'où tout le reste se gonfle. Le champ ne bouge jamais.
 * @param {HTMLElement} dialog
 */
export const unroll = (dialog) => {
  if (!wantsMotion()) return;
  const { height, borderRadius } = getComputedStyle(dialog);
  spring(dialog, [{ height: '58px' }, { height }], 'swell');
  dialog.animate([...WOBBLE, { borderRadius, offset: 1 }], { duration: timing('swell').duration, easing: 'ease-out' });
  [...dialog.querySelectorAll(':is(.option, .sent) > .thumb')].slice(0, 8).forEach((thumb, rank) => spring(thumb, [{ scale: 0.2 }, { scale: 1 }], 'land', { delay: 40 + rank * 32 }));
  const picture = dialog.querySelector('.preview .picture');
  if (picture) spring(picture, [{ scale: 0.7 }, { scale: 1 }], 'land', { delay: 70 });
};

/**
 * Où l'image est vraiment dessinée dans son cadre, et ce que le cadre en coupe.
 * @param {Element} image
 * @param {number} ratio
 */
const drawn = (image, ratio) => {
  const { x, y, width, height } = image.getBoundingClientRect();
  const fits = getComputedStyle(image).objectFit === 'contain';
  const wide = fits ? Math.min(width, height * ratio) : Math.max(width, height * ratio);
  const tall = wide / ratio;
  return { x: x + (width - wide) / 2, y: y + (height - tall) / 2, width: wide, height: tall, cutX: Math.max(0, (wide - width) / 2), cutY: Math.max(0, (tall - height) / 2) };
};
/**
 * @param {HTMLElement} dialog
 * @param {Element} cover
 */
const viewFrames = (dialog, cover) => {
  const end = { x: dialog.offsetLeft, y: dialog.offsetTop, width: dialog.offsetWidth, height: dialog.offsetHeight };
  const start = drawn(cover, end.width / end.height);
  const scale = start.width / end.width;
  return [
    { transformOrigin: '0 0', transform: `translate(${start.x - end.x}px, ${start.y - end.y}px) scale(${scale})`, clipPath: `inset(${start.cutY / scale}px ${start.cutX / scale}px round ${8 / scale}px)` },
    { transformOrigin: '0 0', transform: 'none', clipPath: 'inset(0px 0px round 14px)' },
  ];
};

/**
 * L'image d'une fiche s'agrandit depuis sa place.
 * @param {HTMLElement} dialog
 * @param {HTMLElement | null} cover
 */
export const enlarge = (dialog, cover) => {
  if (!cover || !wantsMotion()) return;
  cover.style.visibility = 'hidden';
  spring(dialog, viewFrames(dialog, cover), 'swell');
  dialog.animate([HIDDEN, VISIBLE], { duration: 260, pseudoElement: '::backdrop' });
};

/**
 * Une fenêtre fermée rentre d'où elle vient. La page répond tout de suite.
 * @param {HTMLElement} dialog
 * @param {() => Keyframe[]} frames
 * @param {() => void} [ended]
 */
export const retreat = (dialog, frames, ended) => {
  if (!wantsMotion()) {
    dialog.remove();
    ended?.();
    return;
  }
  dialog.getAnimations().forEach((animation) => animation.cancel());
  dialog.classList.add('going');
  dialog.inert = true;
  const done = () => {
    dialog.remove();
    ended?.();
  };
  dialog.animate(frames(), RETURNING).finished.then(done, done);
};
/**
 * @param {HTMLElement} dialog
 * @param {HTMLElement | null} cover
 */
export const shrink = (dialog, cover) => {
  const back = () => {
    if (!cover) return;
    cover.style.visibility = '';
    nudge(cover.parentElement);
  };
  retreat(dialog, () => (cover?.isConnected ? viewFrames(dialog, cover).reverse() : [VISIBLE, HIDDEN]), back);
};

/**
 * Le centre de `button`, vu depuis le coin de `dialog`.
 * @param {HTMLElement} dialog
 * @param {Element | null | undefined} button
 */
const originOf = (dialog, button) => {
  const box = button?.isConnected ? place(button) : null;
  return box ? `${box.x + box.width / 2 - dialog.offsetLeft}px ${box.y + box.height / 2 - dialog.offsetTop}px` : '50% 100%';
};
/**
 * Une forme devient l'autre : le bouton gonfle en QR code, et le QR code y rentre.
 * @param {() => void} change
 * @param {{ from: string, to: string }} selectors
 */
export const morph = (change, { from, to }) => {
  /** @param {string} selector */
  const find = (selector) => document.querySelector(`.shell:not(.leaving) ${selector}`);
  /** @param {string} selector */
  const read = (selector) => {
    const node = find(selector);
    if (!node) return null;
    const { left, top, width, height } = node.getBoundingClientRect();
    const { backgroundColor, borderRadius } = getComputedStyle(node);
    // Un rayon plus grand que la forme fausserait le passage de l'une à l'autre.
    const radius = Math.min(parseFloat(borderRadius) || 0, height / 2);
    return { node, top, shape: { left: `${left}px`, top: `${top}px`, width: `${width}px`, height: `${height}px`, borderRadius: `${radius}px`, backgroundColor } };
  };
  const [start, below] = [read(from), read('.phones > :nth-child(2)')];
  change();
  const [end, moved] = [read(to), read('.phones > :nth-child(2)')];
  if (!wantsMotion() || !start || !end) return;
  const skin = h('div', { class: 'skin', 'aria-hidden': 'true' });
  /** @type {HTMLElement} */ (end.node.closest('main')).append(skin);
  // En rentrant, elle ne dépasse pas : le bouton arrive juste dessous.
  const name = parseFloat(end.shape.height) > parseFloat(start.shape.height) ? 'swell' : 'fold';
  const swelling = spring(skin, [start.shape, end.shape], name, { fill: 'both' });
  play(end.node, HIDDEN, VISIBLE, 160, timing(name).duration * (name === 'swell' ? 0.4 : 0.8));
  swelling.finished.then(() => skin.remove(), () => skin.remove());
  const words = [.../** @type {Element} */ (find('.phones > :first-child')).querySelectorAll(':is(h2, p, .invitation-acts, details)')];
  words.forEach((node, rank) => {
    play(node, HIDDEN, VISIBLE, 180, 60 + rank * 40);
    spring(node, [shift(0, 14), shift(0)], 'land', { delay: 60 + rank * 40 });
  });
  if (below && moved && below.top !== moved.top) spring(moved.node, [shift(0, below.top - moved.top), shift(0)], 'land');
};

/**
 * Le voile d'un dépôt : son cadre gonfle, puis les feuilles se posent en éventail.
 * @param {Element} veil
 */
export const spreadSheets = (veil) => {
  if (!wantsMotion()) return;
  play(veil, HIDDEN, VISIBLE, 120);
  spring(/** @type {Element} */ (veil.firstChild), [{ transform: 'scale(0.965)' }, { transform: 'none' }], 'swell');
  veil.querySelectorAll('.papers > *').forEach((paper, rank) => spring(paper, [{ translate: '0 46px', scale: 0.4, rotate: '0deg' }, { translate: '0 0', scale: 1 }], 'land', { delay: 30 + rank * 36 }));
};
/**
 * Fichiers déposés : les feuilles montent vers la fenêtre d'ajout. Sinon le voile s'efface.
 * @param {HTMLElement} veil
 * @param {boolean} isDropped
 */
export const settleVeil = (veil, isDropped) => {
  if (!wantsMotion()) {
    veil.remove();
    return;
  }
  veil.inert = true;
  const ended = () => veil.remove();
  if (isDropped) veil.querySelectorAll('.papers > *').forEach((paper) => paper.animate([{}, { translate: '0 -90px', scale: 0.3, rotate: '0deg', opacity: 0 }], { ...RETURNING, duration: 200 }));
  veil.animate([VISIBLE, HIDDEN], RETURNING).finished.then(ended, ended);
};

/**
 * Une feuille qui gonfle depuis le bouton qui l'ouvre.
 * @param {HTMLElement} dialog
 * @param {HTMLElement | null | undefined} button
 */
export const swellFrom = (dialog, button) => {
  if (!wantsMotion()) return;
  const transformOrigin = originOf(dialog, button);
  dialog.animate([{ borderRadius: '60% 40% 50% 50% / 50% 60% 40% 50%' }, { borderRadius: '40px 28px 28px 34px', offset: 0.45 }, { borderRadius: '28px' }], { duration: timing('swell').duration, easing: 'ease-out' });
  dialog.animate([HIDDEN, VISIBLE], { duration: 90 });
  spring(dialog, [{ transformOrigin, transform: 'scale(0.2)' }, { transformOrigin, transform: 'none' }], 'swell');
  if (button) button.style.visibility = 'hidden';
};
/**
 * Elle y rentre, et le bouton rebondit. Sans bouton, elle s'efface.
 * @param {HTMLElement} dialog
 * @param {HTMLElement | null | undefined} button
 */
export const fold = (dialog, button) => {
  const show = () => {
    if (!button) return;
    button.style.visibility = '';
    nudge(button);
  };
  if (!button) {
    dialog.remove();
    return;
  }
  button.style.visibility = 'hidden';
  const transformOrigin = originOf(dialog, button);
  retreat(dialog, () => [{ transformOrigin, transform: 'none', opacity: 1 }, { opacity: 1, offset: 0.7 }, { transformOrigin, transform: 'scale(0.12)', opacity: 0 }], show);
};

/**
 * Change le contenu d'une fenêtre : elle se met à sa taille, ce qui reste glisse, ce qui arrive éclot.
 * @param {HTMLElement} dialog
 * @param {() => void} change
 */
export const resettle = (dialog, change) => {
  const read = () => new Map([.../** @type {NodeListOf<HTMLElement>} */ (dialog.querySelectorAll('[data-move]'))].map((node) => [node.dataset.move, { node, top: node.getBoundingClientRect().top, state: node.dataset.state }]));
  const before = read();
  const { offsetHeight: height, offsetTop: top } = dialog;
  change();
  if (!wantsMotion()) return;
  // Un ajustement encore en cours cacherait la taille à atteindre.
  for (const animation of dialog.getAnimations()) if (/** @type {KeyframeEffect} */ (animation.effect).getKeyframes().some((frame) => 'height' in frame)) animation.cancel();
  const after = read();
  if (dialog.offsetHeight !== height) spring(dialog, [{ height: `${height}px` }, { height: `${dialog.offsetHeight}px` }], 'land');
  // Une feuille posée en bas grandit vers le haut : ses lignes bougent avec elle.
  const moved = dialog.offsetTop - top;
  for (const [name, { node, top: now, state }] of after) {
    const old = before.get(name);
    const image = node.querySelector('.thumb');
    if (!old) {
      spring(node, [{ transform: 'translateY(-46px) scale(0.7)' }, { transform: 'none' }], 'land');
      node.animate([HIDDEN, VISIBLE], { duration: 160 });
      if (image) spring(image, [{ scale: 0.2 }, { scale: 1 }], 'land', { delay: 120 });
    } else {
      const shiftBy = old.top - now + moved;
      if (Math.abs(shiftBy) > 1) spring(node, [shift(0, shiftBy), shift(0)], 'land');
      if (old.state !== state && image) spring(image, [{ scale: 0.2 }, { scale: 1 }], 'land');
    }
  }
};

/**
 * @param {HTMLImageElement} from
 * @param {HTMLImageElement} to
 * @param {string} name
 */
const photo = (from, to, name) => {
  const ratio = from.naturalWidth / from.naturalHeight || 9 / 16;
  const [start, end] = [drawn(from, ratio), drawn(to, ratio)];
  const image = h('img', { class: 'travelling', src: from.currentSrc || from.src, alt: '' });
  Object.assign(image.style, { left: `${end.x}px`, top: `${end.y}px`, width: `${end.width}px`, height: `${end.height}px` });
  /**
   * @param {ReturnType<typeof drawn>} box
   * @param {number} scale
   * @param {Element} node
   */
  const cut = (box, scale, node) => `inset(${box.cutY / scale}px ${box.cutX / scale}px round ${parseFloat(getComputedStyle(node).borderRadius) / scale}px)`;
  const scale = start.width / end.width;
  const run = () =>
    spring(
      image,
      [
        { transform: `translate(${start.x - end.x}px, ${start.y - end.y}px) scale(${scale})`, clipPath: cut(start, scale, from) },
        { transform: 'none', clipPath: cut(end, 1, to) },
      ],
      name,
    );
  return { image, run };
};
/**
 * @param {ParentNode} shell
 * @param {string} id
 */
const pictureOf = (shell, id) => /** @type {HTMLImageElement | null} */ (shell.querySelector(`[data-entry="${CSS.escape(id)}"]:not(.card, .deck) img.thumb`));
/** @param {Element} node */
const inView = (node) => {
  const { top, bottom } = node.getBoundingClientRect();
  return bottom > 0 && top < innerHeight;
};

/**
 * `from` part vers `to` pendant que les écrans se remplacent.
 * @param {HTMLElement} leaving
 * @param {HTMLElement} arriving
 * @param {HTMLImageElement | null} from
 * @param {HTMLImageElement | null} to
 * @param {string} name
 * @param {Animation[]} others
 * @param {() => void} ended
 */
const travel = (leaving, arriving, from, to, name, others, ended) => {
  const motion = begin(leaving, arriving, arriving);
  // Mesurés une fois les deux écrans l'un sur l'autre.
  const flight = from && to && inView(from) && inView(to) && photo(from, to, name);
  if (flight) {
    motion.added.push(flight.image);
    document.body.append(flight.image);
  }
  if (flight) {
    to.style.visibility = 'hidden';
    from.style.visibility = 'hidden';
  }
  run(motion, /** @type {Animation[]} */ ([flight && flight.run(), ...others].filter(Boolean)), () => ended());
  // Un mouvement interrompu rend aussi son image à la page.
  const show = () => to && (to.style.visibility = '');
  motion.animations[0]?.finished.then(show, show);
};

/**
 * Sur le téléphone, la miniature touchée grandit jusqu'en haut de sa fiche.
 * @param {string} id
 * @returns {Transition}
 */
export const openEntry = (id) => (leaving, arriving, { ended }) => {
  const from = pictureOf(leaving, id);
  const to = /** @type {HTMLImageElement | null} */ (arriving.querySelector('.cover img.thumb'));
  const texts = [...arriving.querySelectorAll('.lead > div:last-child, .card > :not(.lead)')];
  travel(leaving, arriving, from, to, 'land', [
    play(leaving, VISIBLE, HIDDEN, 110),
    play(arriving, HIDDEN, VISIBLE, 140, 60),
    ...texts.map((node, rank) => spring(node, [shift(0, 56), shift(0)], 'land', { delay: Math.min(rank, 5) * 28 })),
    ...[...arriving.querySelectorAll('.deck')].map((node) => spring(node, [shift(0, 90), shift(0)], 'land', { delay: 60 })),
  ], ended);
};

/**
 * Au retour, l'image se repose sur sa ligne.
 * @param {string} id
 * @returns {Transition}
 */
export const closeEntry = (id) => (leaving, arriving, { ended }) => {
  const from = /** @type {HTMLImageElement | null} */ (leaving.querySelector('.cover img.thumb[src]'));
  const to = pictureOf(arriving, id);
  travel(leaving, arriving, from, to, 'land', [
    play(leaving, VISIBLE, HIDDEN, 110),
    play(arriving, HIDDEN, VISIBLE, 140, 60),
    ...[...arriving.querySelectorAll('.dock > *')].map((node) => spring(node, [shift(0, 90), shift(0)], 'land')),
  ], ended);
};
