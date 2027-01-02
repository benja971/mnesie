import { buildIndex, search } from '../../../../packages/interface/search.js';
import { ENTRIES } from '../data/entries.js';
import { fill, keep, memories } from './memory.js';

const index = buildIndex(ENTRIES);
const story = document.querySelector('.story');
const hero = story.querySelector('.hero');
const form = story.querySelector('form');
const input = form.querySelector('input');
const title = story.querySelector('[data-title]');
const asked = story.querySelector('[data-asked]');
const answer = story.querySelector('[data-answer]');
const calm = matchMedia('(prefers-reduced-motion: reduce)');
const START = { title: title.textContent, answer: answer.textContent };
const FIRST = memories.keys().next().value;
const EXIT = 160;

let shown = FIRST;
let turn = 0;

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
  fill(story, memory);
  // Le temps que le mur arrive presque à sa place.
  setTimeout(() => mine === turn && story.classList.remove('dark'), calm.matches ? 0 : 420);
};

const ask = () => {
  const query = input.value.trim();
  if (!query) {
    title.textContent = START.title;
    answer.textContent = START.answer;
    asked.textContent = 'courbe jaune';
    show(FIRST);
    keep(FIRST, 'courbe jaune');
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
  if (found) {
    asked.textContent = query;
    keep(found.entry.id, query);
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
