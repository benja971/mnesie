// Ce que tous les écrans partagent : la taille de la page, la source des données, les choix de la
// personne (`ui`), et de quoi redessiner.
export const compact = matchMedia('(max-width: 820px)');
export const DEVICE = matchMedia('(hover: hover) and (pointer: fine)').matches
  ? { this: 'ce navigateur', This: 'Ce navigateur', name: 'navigateur', isBrowser: true }
  : { this: 'cet appareil', This: 'Cet appareil', name: 'appareil', isBrowser: false };
export let source;

/** Choisie au démarrage : le serveur de ce PC, ou la copie du téléphone. */
export const setSource = (chosen) => {
  source = chosen;
};

// Comment dessiner l'écran : `app.js` le dit au démarrage.
/** Redessine l'écran tout de suite. */
export let render = () => {};
/** Redessine l'écran dès que la personne a fini son geste. */
export let update = () => {};
/** Redessine l'écran si quelque chose est arrivé pendant un geste. */
export let drawPending = () => {};
/** Montre l'écran que demande l'adresse, s'il n'est pas déjà là. */
export let showRoute = () => {};
export const setDrawing = (screen) => {
  ({ render, update, drawPending, showRoute } = screen);
};

// Chaque appareil garde son affichage de la bibliothèque. Sans mémoire, il repart de la liste.
const VIEW_KEY = 'mnesie-view';
const savedView = () => {
  try {
    return localStorage.getItem(VIEW_KEY) === 'grid' ? 'grid' : 'list';
  } catch {
    return 'list';
  }
};
export const saveView = (view) => {
  try {
    localStorage.setItem(VIEW_KEY, view);
  } catch {
    // Le choix vaut alors jusqu'à la fermeture.
  }
};
export const ui = { theme: null, filter: null, adder: null, view: savedView(), query: '', link: '', picked: new Set() };
// La boîte de recherche du PC, quand elle est ouverte.
export let seeking = null;

export const setSeeking = (box) => {
  seeking = box;
};
