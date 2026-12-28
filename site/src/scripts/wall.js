import { buildIndex, search } from '../../../app/search.js';
import { ENTRIES } from '../data/entries.js';

const memories = new Map(JSON.parse(document.getElementById('souvenirs').textContent).map((memory) => [memory.id, memory]));
const index = buildIndex(ENTRIES);
const story = document.querySelector('.story');
const hero = story.querySelector('.hero');
const form = story.querySelector('form');
const input = form.querySelector('input');
const title = story.querySelector('[data-title]');
const answer = story.querySelector('[data-answer]');
const lit = story.querySelector('.lit');
const images = [lit, ...story.querySelectorAll('.echo')];
const calm = matchMedia('(prefers-reduced-motion: reduce)');
const START = { title: title.textContent, answer: answer.textContent };
const FIRST = memories.keys().next().value;
const EXIT = 160;

let shown = FIRST;
let turn = 0;

const put = (name, value) => (story.querySelector(`[data-${name}]`).textContent = value);

const fill = (memory) => {
  images.forEach((image) => (image.src = `/cards/${memory.id}.webp`));
  put('name', memory.title);
  put('source', memory.source);
  put('summary', memory.summary);
  story.querySelector('[data-points]').replaceChildren(
    ...memory.points.map((point) => Object.assign(document.createElement('li'), { textContent: point })),
  );
  story.querySelectorAll('.pieces > div').forEach((piece, rank) => {
    piece.firstElementChild.textContent = memory.pieces[rank][0];
    piece.lastElementChild.textContent = memory.pieces[rank][1];
  });
  story.style.setProperty('--ratio', memory.tall ? 16 / 9 : 4 / 3);
  story.style.setProperty('--light', memory.color);
};

// La lumière s'éteint, le mur glisse, puis la lumière revient sur la carte trouvée.
const show = async (id) => {
  if (id === shown) return;
  shown = id;
  const mine = (turn += 1);
  story.classList.add('dark');
  story.classList.toggle('none', !id);
  if (!id) return;
  const memory = memories.get(id);
  story.style.setProperty('--x', memory.x);
  story.style.setProperty('--y', memory.y);
  const ready = Object.assign(new Image(), { src: `/cards/${id}.webp` }).decode().catch(() => {});
  await Promise.all([ready, new Promise((resolve) => setTimeout(resolve, calm.matches ? 0 : EXIT))]);
  if (mine !== turn) return;
  fill(memory);
  // Le temps que le mur arrive presque à sa place.
  setTimeout(() => mine === turn && story.classList.remove('dark'), calm.matches ? 0 : 420);
};

const ask = () => {
  const query = input.value.trim();
  if (!query) {
    title.textContent = START.title;
    answer.textContent = START.answer;
    show(FIRST);
    return;
  }
  const [found] = search(index, query, 1);
  title.textContent = `« ${query} »`;
  if (found) {
    const memory = memories.get(found.entry.id);
    const { origin, text } = found.match;
    answer.textContent = origin === 'Titre' ? `${memory.title}. ${memory.source}` : `${memory.title}. ${origin} : ${text}`;
  } else {
    answer.textContent = 'Rien ne s’allume. Le mur d’essai n’a que 24 souvenirs : décris une image, un mot entendu, une couleur.';
  }
  show(found?.entry.id ?? null);
};

let waiting;
input.addEventListener('input', () => {
  clearTimeout(waiting);
  waiting = setTimeout(ask, 220);
});
form.addEventListener('submit', (event) => {
  event.preventDefault();
  clearTimeout(waiting);
  ask();
  input.blur();
});
form.querySelector('.hints').addEventListener('click', ({ target }) => {
  if (!target.matches('button')) return;
  input.value = target.textContent;
  ask();
});

// Une seconde lueur suit la souris, et le mur s'incline à peine.
if (matchMedia('(hover: hover) and (pointer: fine)').matches) {
  const now = { x: 0.5, y: 0.5 };
  const goal = { x: 0.5, y: 0.5 };
  let frame = 0;
  const step = () => {
    now.x += (goal.x - now.x) * 0.12;
    now.y += (goal.y - now.y) * 0.12;
    hero.style.setProperty('--mx', `${(now.x * 100).toFixed(2)}%`);
    hero.style.setProperty('--my', `${(now.y * 100).toFixed(2)}%`);
    hero.style.setProperty('--tilt-x', (now.x - 0.5).toFixed(4));
    hero.style.setProperty('--tilt-y', (now.y - 0.5).toFixed(4));
    frame = Math.hypot(goal.x - now.x, goal.y - now.y) > 0.001 ? requestAnimationFrame(step) : 0;
  };
  const aim = (x, y) => {
    goal.x = x;
    goal.y = y;
    frame ||= requestAnimationFrame(step);
  };
  hero.addEventListener('pointermove', ({ clientX, clientY }) => {
    if (calm.matches) return;
    hero.classList.add('lamp');
    if (scrollY < innerHeight * 0.2) aim(clientX / innerWidth, clientY / innerHeight);
  });
  hero.addEventListener('pointerleave', () => hero.classList.remove('lamp'));
  // Dans la scène du trajet, la carte doit être bien droite.
  addEventListener('scroll', () => scrollY >= innerHeight * 0.2 && aim(0.5, 0.5), { passive: true });
}
