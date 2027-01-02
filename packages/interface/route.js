// L'adresse de la page, et ce qu'elle dit de l'écran affiché.
import { compact } from './app-state.js';

export const route = () => {
  const [name = '', ...rest] = location.hash.replace(/^#\/?/, '').split('/');
  return { name: name || 'bibliotheque', id: decodeURIComponent(rest.join('/')) };
};

// Sur le PC, une fiche ouverte reste à côté de la liste.
export const isInLibrary = () => route().name === 'bibliotheque' || (!compact.matches && route().name === 'reel');
