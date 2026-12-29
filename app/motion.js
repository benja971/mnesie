// Transitions. Entre deux écrans du téléphone, celui qu'on quitte reste affiché, inerte, le
// temps du mouvement. Seuls `transform` et `opacity` bougent, sauf la couleur des puces :
// le processeur graphique s'en charge seul.
import { h, icon } from './dom.js';

const SMOOTH = 'cubic-bezier(0.2, 0, 0, 1)';
const OPENING = 380;
const CLOSING = 320;
const SLIDING = 240;
const SLIDE = 28;
const REARRANGING = 300;
// Part de l'écran à parcourir, ou vitesse du doigt en px/ms, pour changer de page.
const TURN = 0.4;
const FLICK = 0.3;
const RESISTANCE = 0.2;
const GLIDING = 140;
const FLYING = 380;
const HIDDEN = { opacity: 0 };
const VISIBLE = { opacity: 1 };

const calm = matchMedia('(prefers-reduced-motion: reduce)');
let current = null;

export const isMoving = () => current !== null;
export const wantsMotion = () => !calm.matches;

const play = (node, from, to, duration, delay = 0) =>
  node.animate([from, to], { duration, delay, easing: SMOOTH, fill: 'both' });

const shift = (x, y = 0) => ({ transform: `translate(${x}px, ${y}px)` });
const scaleOf = (node) => new DOMMatrix(getComputedStyle(node).transform).a;
const center = (node) => {
  const { x, y, width, height } = node.getBoundingClientRect();
  return { x: x + width / 2, y: y + height / 2, width };
};

/** Termine le mouvement en cours. Rend la taille de la bulle, pour repartir de là. */
export const settle = () => {
  if (!current) return null;
  const { leaving, arriving, added, animations, bloom } = current;
  const scale = bloom ? scaleOf(bloom) : null;
  current = null;
  animations.forEach((animation) => animation.cancel());
  [leaving, ...added].forEach((node) => node?.remove());
  arriving?.classList.remove('arriving', 'above');
  return scale;
};

const begin = (leaving, arriving, above, added = [], bloom = null) => {
  if (leaving) leaving.inert = true;
  leaving?.classList.add('leaving');
  arriving.classList.add('arriving');
  above.classList.add('above');
  document.body.append(...added);
  const motion = { leaving, arriving, added, animations: [], bloom };
  current = motion;
  return motion;
};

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

// Une bulle centrée sur le bouton loupe, dessinée huit fois plus grande que lui.
const makeBloom = () => h('div', { class: 'bloom' }, h('div', {}));
const AT_BUTTON = 1 / 8;
const reach = (bloom, width, height) => {
  const { x, y, width: size } = center(bloom);
  return (Math.hypot(Math.max(x, width - x), Math.max(y, height - y)) / (size / 2)) * 1.05;
};
const size = (scale) => ({ transform: `scale(${scale})` });

/** L'écran de recherche grandit depuis la loupe, qui rejoint le champ. */
export const openSearch = (leaving, arriving, scale, { covered, ended }) => {
  const bloom = makeBloom();
  const lens = leaving.querySelector('.tabs > a .icon');
  const target = arriving.querySelector('.ask .icon');
  const flying = h('div', { class: 'lens' }, icon('search', 17));
  const motion = begin(leaving, arriving, arriving, [bloom, flying], bloom);
  const from = center(lens);
  const to = center(target);
  flying.style.left = `${to.x - to.width / 2}px`;
  flying.style.top = `${to.y - to.width / 2}px`;
  lens.style.visibility = 'hidden';
  target.style.visibility = 'hidden';
  const grow = play(bloom, size(scale ?? AT_BUTTON), size(reach(bloom, innerWidth, innerHeight)), OPENING);
  run(
    motion,
    [
      grow,
      play(bloom.firstChild, HIDDEN, VISIBLE, OPENING * 0.7, OPENING * 0.1),
      play(flying, { transform: `translate(${from.x - to.x}px, ${from.y - to.y}px) scale(${from.width / to.width})` }, { transform: 'none' }, OPENING),
      play(arriving.querySelector('.finder'), HIDDEN, VISIBLE, OPENING * 0.5, OPENING * 0.4),
      ...[...arriving.querySelectorAll('.results, .chips')].map((node) => play(node, shift(0, 20), shift(0), OPENING * 0.6, OPENING * 0.4)),
    ],
    () => {
      target.style.visibility = '';
      ended();
    },
  );
  // Le clavier attend que la bulle couvre l'écran : il change la hauteur de la page.
  setTimeout(() => current === motion && covered(), OPENING * 0.65);
};

// Fermer le clavier agrandit la page : la bulle doit viser le bouton à sa place définitive.
const keyboardClosed = () =>
  innerHeight > screen.height * 0.8
    ? Promise.resolve()
    : new Promise((resolve) => {
        const timer = setTimeout(resolve, 250);
        window.addEventListener('resize', () => (clearTimeout(timer), resolve()), { once: true });
      });

/** L'écran de recherche rentre dans la loupe. */
export const closeSearch = async (leaving, arriving, scale, { ended }) => {
  const bloom = makeBloom();
  const lens = h('div', { class: 'bloom-lens' }, icon('search', 21));
  const motion = begin(leaving, arriving, leaving, [bloom, lens], bloom);
  const open = scale ?? reach(bloom, screen.width, screen.height);
  bloom.style.transform = `scale(${open})`;
  const fade = play(leaving, VISIBLE, HIDDEN, CLOSING * 0.35);
  motion.animations = [fade];
  await keyboardClosed();
  if (current !== motion) return;
  run(
    motion,
    [
      fade,
      play(bloom, size(open), size(AT_BUTTON), CLOSING),
      play(bloom.firstChild, VISIBLE, HIDDEN, CLOSING * 0.6),
      play(lens, HIDDEN, VISIBLE, CLOSING * 0.5, CLOSING * 0.2),
    ],
    ended,
  );
};

export const markerOf = (shell) => shell.querySelector('.marker')?.getBoundingClientRect().x ?? null;

/** Les pages glissent dans l'ordre de la barre, et l'onglet marqué suit. */
export const slide = (leaving, arriving, direction, marker, { ended }) => {
  const motion = begin(leaving, arriving, arriving);
  leaving.querySelector('.tabs').style.visibility = 'hidden';
  const mark = arriving.querySelector('.marker');
  run(
    motion,
    [
      play(leaving.querySelector('main'), { ...VISIBLE, ...shift(0) }, { ...HIDDEN, ...shift(-SLIDE * direction) }, SLIDING * 0.45),
      play(arriving.querySelector('main'), { ...HIDDEN, ...shift(SLIDE * direction) }, { ...VISIBLE, ...shift(0) }, SLIDING * 0.85, SLIDING * 0.3),
      play(mark, shift(marker - mark.getBoundingClientRect().x), shift(0), SLIDING * 1.15),
    ],
    ended,
  );
};

// Un mouvement arrêté, que le doigt fait avancer : `x` va de `-reach` à `reach`.
const follow = (node, reach, place) => {
  const animation = node.animate([shift(place(-reach)), shift(place(reach))], { duration: 2 * reach, fill: 'both' });
  animation.pause();
  return { animation, to: (x) => (animation.currentTime = x + reach) };
};

/**
 * La page suit le doigt, sa voisine à côté d'elle et l'onglet marqué aussi. `step` vaut 1
 * quand la voisine est à droite. Sans voisine, la page résiste. `release` rend `true` si la
 * voisine prend la place.
 */
export const drag = (page, neighbor, step) => {
  const width = page.clientWidth;
  const motion = begin(neighbor, page, page);
  const nodes = [[page.querySelector('main'), (x) => x]];
  const mark = page.querySelector('.marker');
  let gap = 0;
  if (neighbor) {
    neighbor.querySelector('.tabs').style.visibility = 'hidden';
    gap = Math.abs(markerOf(neighbor) - markerOf(page));
    nodes.push([neighbor.querySelector('main'), (x) => step * width + x], [mark, (x) => (-x / width) * gap]);
  }
  const followers = nodes.map(([node, place]) => follow(node, width, place));
  motion.animations = followers.map(({ animation }) => animation);
  let offset = 0;

  const move = (x) => {
    if (current !== motion) return;
    const isOpening = neighbor && x * step < 0;
    offset = Math.max(-width, Math.min(width, isOpening ? x : x * RESISTANCE));
    followers.forEach(({ to }) => to(offset));
  };

  const release = (speed, ended) => {
    if (current !== motion) return false;
    const covered = (-offset * step) / width;
    const pace = -speed * step;
    const turns = Boolean(neighbor) && covered > 0 && pace > -FLICK && (covered > TURN || pace > FLICK);
    const end = turns ? -step * width : 0;
    const left = Math.abs(end - offset);
    const duration = wantsMotion() ? Math.min(SLIDING, Math.max(SLIDING / 2, (2 * left) / Math.max(Math.abs(speed), 0.01))) : 0;
    motion.animations.forEach((animation) => animation.cancel());
    let next = motion;
    if (turns) {
      page.classList.remove('arriving', 'above');
      page.querySelector('.tabs').style.visibility = 'hidden';
      neighbor.inert = false;
      neighbor.classList.remove('leaving');
      neighbor.querySelector('.tabs').style.visibility = '';
      nodes[2] = [neighbor.querySelector('.marker'), (x) => (-x / width) * gap - step * gap];
      next = begin(page, neighbor, neighbor);
    }
    run(next, nodes.map(([node, place]) => play(node, shift(place(offset)), shift(place(end)), duration)), ended);
    return turns;
  };

  return { move, release };
};

const LISTS = '[data-scroll="board"], [data-scroll="list"]';
const looks = () => new Map([...document.querySelectorAll('.chip[data-id]')].map((chip) => [chip.dataset.id, chip]));
const colors = ({ backgroundColor, color }) => ({ backgroundColor, color });

/**
 * Retient la place de chaque fiche affichée. La fonction rendue s'appelle une fois la liste
 * filtrée ou triée : les fiches gardées glissent, les autres apparaissent ou s'effacent.
 */
export const rearrange = () => {
  const list = document.querySelector(LISTS);
  const area = list.getBoundingClientRect();
  const isSeen = ({ top, bottom }) => bottom > area.top && top < area.bottom;
  const measure = (node) => {
    const box = node.getBoundingClientRect();
    return { node, box, seen: isSeen(box) };
  };
  const before = new Map([...list.querySelectorAll('[data-move]')].map((node) => [node.dataset.move, measure(node)]));
  const chips = new Map([...looks()].map(([id, chip]) => [id, { pressed: chip.ariaPressed, ...colors(getComputedStyle(chip)) }]));
  const card = document.querySelector('.split > .card')?.dataset.scroll;

  return (ended) => {
    const main = document.querySelector('main');
    const fresh = [...main.querySelector(LISTS).querySelectorAll('[data-move], .empty')].map(measure);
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
        if (x || y) animations.push(play(node, shift(x, y), shift(0), REARRANGING));
      } else {
        animations.push(play(node, { ...HIDDEN, transform: 'scale(0.96)' }, { ...VISIBLE, transform: 'none' }, REARRANGING * 0.7, REARRANGING * 0.15));
      }
    }
    const ghosts = h('div', { class: 'ghosts', 'aria-hidden': 'true' });
    ghosts.inert = true;
    Object.assign(ghosts.style, { left: `${area.x}px`, top: `${area.y}px`, width: `${area.width}px`, height: `${area.height}px` });
    for (const { node, box, seen } of before.values()) {
      if (!seen) continue;
      Object.assign(node.style, { position: 'absolute', margin: 0, left: `${box.x - area.x}px`, top: `${box.y - area.y}px`, width: `${box.width}px`, height: `${box.height}px` });
      ghosts.append(node);
      animations.push(play(node, VISIBLE, HIDDEN, REARRANGING * 0.6));
    }
    main.append(ghosts);
    for (const [id, chip] of looks()) {
      const old = chips.get(id);
      if (old && old.pressed !== chip.ariaPressed) animations.push(play(chip, colors(old), colors(getComputedStyle(chip)), REARRANGING * 0.7));
    }
    const shownCard = main.querySelector('.split > .card');
    if (card && shownCard && shownCard.dataset.scroll !== card) animations.push(play(shownCard, HIDDEN, VISIBLE, REARRANGING * 0.7));
    const motion = { leaving: null, arriving: null, added: [ghosts], bloom: null };
    current = motion;
    run(motion, animations, ended);
  };
};

let gliding = null;
/** Le fond de la sélection passe d'une ligne à l'autre. Touche maintenue, il repart d'où il est. */
export const glide = (from, to) => {
  const list = to.parentElement;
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

/** L'image cliquée part se ranger à sa nouvelle place. `layer` : ce qui est au premier plan. */
export const fly = (from, target, layer = document.body, duration = FLYING) => {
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
  play(image, { transform: `translate(${start.x - end.x}px, ${start.y - end.y}px) scale(${start.width / end.width}, ${start.height / end.height})` }, { transform: 'none' }, duration).finished.then(land, land);
};
