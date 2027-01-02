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

/** Redessine l'écran. `app.js` dit comment. */
export let render = () => {};
export const setRender = (draw) => {
  render = draw;
};
