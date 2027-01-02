const SVG = 'http://www.w3.org/2000/svg';

/**
 * @template {Element} T
 * @param {T} node
 * @param {any[]} children `null`, `undefined` et `false` ne donnent rien.
 * @returns {T}
 */
const append = (node, children) => {
  for (const child of children.flat(Infinity)) {
    if (child !== null && child !== undefined && child !== false) node.append(child);
  }
  return node;
};

/**
 * Un élément. Les textes captés passent toujours par des nœuds texte, jamais par du HTML.
 * @template {keyof HTMLElementTagNameMap} K
 * @param {K} tag
 * @param {Record<string, any> | null} [properties]
 * @param {any[]} children
 * @returns {HTMLElementTagNameMap[K]}
 */
export const h = (tag, properties = {}, ...children) => {
  const node = document.createElement(tag);
  for (const [name, value] of Object.entries(properties ?? {})) {
    if (value === null || value === undefined || value === false) continue;
    if (name.startsWith('on')) node.addEventListener(name.slice(2), value);
    else if (name === 'value') /** @type {any} */ (node).value = value;
    else node.setAttribute(name, value === true ? '' : value);
  }
  return append(node, children);
};

/**
 * @param {string} tag
 * @param {Record<string, any>} attributes
 */
const svg = (tag, attributes) => {
  const node = document.createElementNS(SVG, tag);
  for (const [name, value] of Object.entries(attributes)) node.setAttribute(name, value);
  return node;
};

/** @type {Record<string, string[]>} */
const PATHS = {
  search: ['M11.5 7a4.5 4.5 0 1 1-9 0 4.5 4.5 0 0 1 9 0Z', 'M10.5 10.5 14 14'],
  library: ['M4.5 3h7a2 2 0 0 1 2 2v6a2 2 0 0 1-2 2h-7a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2Z', 'M2.5 6.5h11'],
  grid: [2.5, 9].flatMap((x) => [2.5, 9].map((y) => `M${x + 1} ${y}h2.5a1 1 0 0 1 1 1v2.5a1 1 0 0 1-1 1h-2.5a1 1 0 0 1-1-1v-2.5a1 1 0 0 1 1-1Z`)),
  list: ['M3 4.5h10M3 8h10M3 11.5h10'],
  send: ['M8 10.5v-8M5 5.5l3-3 3 3', 'M3 9.5V12a1.5 1.5 0 0 0 1.5 1.5h7A1.5 1.5 0 0 0 13 12V9.5'],
  filter: ['M3 4.5h10M5 8h6M7 11.5h2'],
  plus: ['M8 3v10M3 8h10'],
  play: ['M5.5 3.5v9l7-4.5z'],
  image: ['M4 2.5h8A1.5 1.5 0 0 1 13.5 4v8a1.5 1.5 0 0 1-1.5 1.5H4A1.5 1.5 0 0 1 2.5 12V4A1.5 1.5 0 0 1 4 2.5Z', 'm3 11.5 3.5-3.5 5 5', 'M10.5 6.5h.01'],
  person: ['M10.5 5.5a2.5 2.5 0 1 1-5 0 2.5 2.5 0 0 1 5 0Z', 'M3.5 13.5c.4-2.3 2.1-3.5 4.5-3.5s4.1 1.2 4.5 3.5'],
  page: ['M13.5 8a5.5 5.5 0 1 1-11 0 5.5 5.5 0 0 1 11 0Z', 'M2.5 8h11', 'M8 2.5c1.6 1.5 2.4 3.3 2.4 5.5S9.6 12 8 13.5C6.4 12 5.6 10.2 5.6 8S6.4 4 8 2.5Z'],
  document: ['M9 2.5H5A1.5 1.5 0 0 0 3.5 4v8A1.5 1.5 0 0 0 5 13.5h6a1.5 1.5 0 0 0 1.5-1.5V6Z', 'M9 2.5V6h3.5', 'M6 8.5h4M6 11h2.5'],
  link: ['M6.8 9.2a2.6 2.6 0 0 0 3.7 0l2.2-2.2A2.6 2.6 0 0 0 9 3.3l-.9.9', 'M9.2 6.8a2.6 2.6 0 0 0-3.7 0L3.3 9A2.6 2.6 0 0 0 7 12.7l.9-.9'],
  external: ['M6 3.5H4A1.5 1.5 0 0 0 2.5 5v7A1.5 1.5 0 0 0 4 13.5h7a1.5 1.5 0 0 0 1.5-1.5v-2', 'M9 2.5h4.5V7M13 3 7.5 8.5'],
  laptop: ['M4 3h8a1.5 1.5 0 0 1 1.5 1.5V9a1.5 1.5 0 0 1-1.5 1.5H4A1.5 1.5 0 0 1 2.5 9V4.5A1.5 1.5 0 0 1 4 3Z', 'M6 13h4'],
  phone: ['M5.5 2h5A1.5 1.5 0 0 1 12 3.5v9a1.5 1.5 0 0 1-1.5 1.5h-5A1.5 1.5 0 0 1 4 12.5v-9A1.5 1.5 0 0 1 5.5 2Z', 'M7.5 11.8h1'],
  assistant: ['M5 5.5h6a2 2 0 0 1 2 2V11a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V7.5a2 2 0 0 1 2-2Z', 'M8 5.5V3', 'M6.3 8.5v1.3M9.7 8.5v1.3', 'M1.3 8.6v1.6M14.7 8.6v1.6'],
  copy: ['M7 5.5h5A1.5 1.5 0 0 1 13.5 7v5a1.5 1.5 0 0 1-1.5 1.5H7A1.5 1.5 0 0 1 5.5 12V7A1.5 1.5 0 0 1 7 5.5Z', 'M10.5 5.5V4A1.5 1.5 0 0 0 9 2.5H4A1.5 1.5 0 0 0 2.5 4v5A1.5 1.5 0 0 0 4 10.5h1.5'],
  relay: ['M3.5 2.5h9a1 1 0 0 1 1 1v3a1 1 0 0 1-1 1h-9a1 1 0 0 1-1-1v-3a1 1 0 0 1 1-1Z', 'M3.5 8.5h9a1 1 0 0 1 1 1v3a1 1 0 0 1-1 1h-9a1 1 0 0 1-1-1v-3a1 1 0 0 1 1-1Z', 'M5 5h.01M5 11h.01'],
  check: ['m3.5 8.5 3 3 6-7'],
  cross: ['m4 4 8 8M12 4l-8 8'],
  remove: ['M3 4.5h10M6.5 4.5V3h3v1.5', 'm4.5 4.5.6 7.6a1.5 1.5 0 0 0 1.5 1.4h2.8a1.5 1.5 0 0 0 1.5-1.4l.6-7.6'],
  back: ['M10 3 5 8l5 5'],
  fold: ['M4.5 3h7a2 2 0 0 1 2 2v6a2 2 0 0 1-2 2h-7a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2Z', 'M10 3v10', 'm5.5 6 2 2-2 2'],
  down: ['m4.5 6.5 3.5 3.5 3.5-3.5'],
  forward: ['m6 3 5 5-5 5'],
  retry: ['M13 8a5 5 0 1 1-1.5-3.5M13 2.5V5h-2.5'],
  claude: ['M8 2.5v3M8 10.5v3M2.5 8h3M10.5 8h3', 'M4.2 4.2l2 2M9.8 9.8l2 2M11.8 4.2l-2 2M6.2 9.8l-2 2'],
  note: ['M3 13l.7-2.8 6.8-6.8a1.2 1.2 0 0 1 1.7 0l.4.4a1.2 1.2 0 0 1 0 1.7L5.8 12.3Z'],
  pick: ['M4.5 2.5h7a2 2 0 0 1 2 2v7a2 2 0 0 1-2 2h-7a2 2 0 0 1-2-2v-7a2 2 0 0 1 2-2Z', 'm5.5 8.2 1.8 1.8 3.4-4'],
  more: ['M3.5 8h.01M8 8h.01M12.5 8h.01'],
  settings: ['M2.5 5.2h5.5M12 5.2h1.5', 'M12 5.2a2 2 0 1 1-4 0 2 2 0 0 1 4 0Z', 'M2.5 10.8H4M8 10.8h5.5', 'M8 10.8a2 2 0 1 1-4 0 2 2 0 0 1 4 0Z'],
  clock: ['M13.5 8a5.5 5.5 0 1 1-11 0 5.5 5.5 0 0 1 11 0Z', 'M8 5v3l2 1.5'],
};

/**
 * @param {string} name
 * @param {number} [size]
 */
export const icon = (name, size = 15) => {
  const node = svg('svg', { viewBox: '0 0 16 16', width: size, height: size, class: 'icon', 'aria-hidden': 'true' });
  for (const d of PATHS[name]) node.append(svg('path', { d }));
  return node;
};

/** @param {number} share */
export const progress = (share) => {
  const node = svg('svg', { viewBox: '0 0 16 16', width: 15, height: 15, class: 'progress', 'aria-hidden': 'true' });
  node.append(
    svg('circle', { cx: 8, cy: 8, r: 5 }),
    svg('circle', { cx: 8, cy: 8, r: 5, pathLength: 100, 'stroke-dasharray': `${share * 100} 100` }),
  );
  return node;
};

/**
 * Un raccourci : une touche dessinée par touche du clavier. Lui-même est muet pour un lecteur d'écran.
 * @param {string} shortcut
 */
export const keys = (shortcut) => h('kbd', { class: 'keys only-pc', 'aria-hidden': 'true' }, shortcut.split(' ').map((name) => h('kbd', {}, name)));
/**
 * L'infobulle d'un bouton rond, avec sa touche.
 * @param {string} label
 * @param {string} [shortcut]
 */
export const tip = (label, shortcut) => h('span', { class: 'tip', 'aria-hidden': 'true' }, label, shortcut && keys(shortcut));
