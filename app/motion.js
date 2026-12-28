// Transitions du téléphone. L'écran quitté reste affiché, inerte, le temps du mouvement.
// Seuls `transform` et `opacity` bougent : le processeur graphique s'en charge seul.
import { h, icon } from './dom.js';

const SMOOTH = 'cubic-bezier(0.2, 0, 0, 1)';
const OPENING = 380;
const CLOSING = 320;
const SLIDING = 240;
const SLIDE = 28;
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
  [leaving, ...added].forEach((node) => node.remove());
  arriving.classList.remove('arriving', 'above');
  return scale;
};

const begin = (leaving, arriving, above, added = [], bloom = null) => {
  leaving.inert = true;
  leaving.classList.add('leaving');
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
