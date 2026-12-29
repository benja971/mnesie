export const memories = new Map(JSON.parse(document.getElementById('souvenirs').textContent).map((memory) => [memory.id, memory]));

/** Montre un souvenir partout où `root` l'affiche. */
export const fill = (root, memory) => {
  const put = (name, value) => (root.querySelector(`[data-${name}]`).textContent = value);
  root.querySelectorAll('.lit, .echo').forEach((image) => (image.src = `/cards/${memory.id}.webp`));
  put('name', memory.title);
  put('source', memory.source);
  put('summary', memory.summary);
  root.querySelector('[data-points]').replaceChildren(
    ...memory.points.map((point) => Object.assign(document.createElement('li'), { textContent: point })),
  );
  root.querySelectorAll('.pieces > div').forEach((piece, rank) => {
    piece.firstElementChild.textContent = memory.pieces[rank][0];
    piece.lastElementChild.textContent = memory.pieces[rank][1];
  });
  root.style.setProperty('--ratio', memory.tall ? 16 / 9 : 4 / 3);
  root.style.setProperty('--light', memory.color);
};

// Le souvenir trouvé à l'accueil continue dans Fonctionnement, le temps de l'onglet.
const KEY = 'souvenir';
export const keep = (id, query) => {
  try {
    sessionStorage.setItem(KEY, JSON.stringify({ id, query }));
  } catch {
    // Stockage refusé : Fonctionnement montre le premier souvenir.
  }
};
export const kept = () => {
  try {
    const { id, query } = JSON.parse(sessionStorage.getItem(KEY)) ?? {};
    return memories.has(id) ? { memory: memories.get(id), query } : null;
  } catch {
    return null;
  }
};
