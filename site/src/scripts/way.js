import { fill, kept } from './memory.js';

const found = kept();
if (found) {
  const way = document.querySelector('.way');
  fill(way, found.memory);
  way.querySelector('[data-query]').textContent = found.query;
}
