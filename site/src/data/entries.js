import { MEMORIES } from './memories.js';

// La forme attendue par la recherche de l'app.
export const ENTRIES = MEMORIES.map((memory) => ({
  id: memory.id,
  // Déjà parmi les énoncés, pour que le mur puisse le montrer.
  title: '',
  search_terms: memory.terms,
  published_at: '',
  captured_at: 0,
  statements: [
    ['Titre', memory.title],
    ...memory.pieces,
    ['Résumé', memory.summary],
    ...memory.points.map((point) => ['À retenir', point]),
    ['Source', memory.source],
  ].filter(([, text]) => text !== 'Rien à l’écran').map(([origin, text], index) => ({ id: String(index), origin, text })),
}));
