// Ce que tous les écrans partagent : la taille de la page, la source des données, et de quoi redessiner.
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
export const setDrawing = (screen) => {
  ({ render, update } = screen);
};
