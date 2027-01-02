// Déposer des fichiers n'importe où dans la fenêtre du PC. Le voile dit ce qui sera ajouté
// pendant le glissement ; la suite se passe dans la fenêtre d'ajout.
import { h } from './dom.js';
import { settleVeil, spreadSheets } from './motion.js';

const READ = { pdf: 'PDF', md: 'MD', markdown: 'MD', txt: 'TXT' };
const MAX_BYTES = 50 * 1024 * 1024;
const SHOWN = 4;
const KINDS_READ = 'les PDF, le Markdown et le texte';

const extensionOf = (name) => /[^.]\.([^.]+)$/.exec(name)?.[1].toLowerCase() ?? '';

/** Pourquoi ce fichier n'est pas ajouté, ou `null`. Pendant le glissement, sa taille peut manquer. */
export const refusal = ({ name, size, isFolder }) => {
  if (isFolder) return "Ce dossier ne s'ajoute pas. Dépose les fichiers qu'il contient.";
  if (!READ[extensionOf(name)]) return `Mnésie lit ${KINDS_READ}, pas ce fichier.`;
  if (size === 0) return 'Ce fichier est vide.';
  return size > MAX_BYTES ? 'Ce fichier dépasse 50 Mo.' : null;
};

const words = (files) => {
  const refused = files.filter(refusal).length;
  const added = files.length - refused;
  if (!added) return [files.length > 1 ? 'Mnésie ne lit pas ces fichiers' : 'Mnésie ne lit pas ce fichier', `Elle lit ${KINDS_READ}.`];
  const title = added > 1 ? `Ajouter ${added} fichiers` : 'Ajouter ce fichier';
  if (!refused) return [title, 'PDF, Markdown ou texte, 50 Mo au plus'];
  return [added > 1 ? title : 'Ajouter 1 fichier', `${refused > 1 ? `${refused} autres ne seront pas ajoutés` : "1 autre ne sera pas ajouté"} : Mnésie lit ${KINDS_READ}.`];
};

const sheet = (file) => {
  const isRefused = Boolean(refusal(file));
  const label = READ[extensionOf(file.name)] ?? extensionOf(file.name).slice(0, 4).toUpperCase();
  return h('span', { class: `paper ${isRefused ? 'no' : ''}` }, h('i'), h('i'), h('i'), label && h('b', {}, label));
};

let veil = null;

/** Montre le voile pour ces fichiers, ou le met à jour. */
export const showVeil = (files) => {
  const [title, detail] = words(files);
  const isRefused = files.every(refusal);
  // Ce qui sera ajouté passe devant.
  const ordered = files.toSorted((left, right) => Number(Boolean(refusal(left))) - Number(Boolean(refusal(right))));
  const more = files.length - SHOWN;
  const content = [
    h('div', { class: 'papers', 'aria-hidden': 'true' }, ordered.slice(0, SHOWN).map(sheet), more > 0 && h('span', { class: 'more' }, `+${more}`)),
    h('strong', {}, title),
    h('span', {}, detail),
  ];
  const isNew = !veil;
  // Au premier plan, même quand une fenêtre de l'app est ouverte.
  veil ??= h('div', { class: 'veil', popover: 'manual', role: 'status' }, h('div', { class: 'frame' }));
  veil.classList.toggle('refused', isRefused);
  veil.firstChild.replaceChildren(...content);
  if (!isNew) return;
  document.body.append(veil);
  veil.showPopover();
  spreadSheets(veil);
};

/** Retire le voile. `isDropped` : les feuilles rejoignent la fenêtre d'ajout. */
export const hideVeil = (isDropped = false) => {
  if (!veil) return;
  settleVeil(veil, isDropped);
  veil = null;
};

/**
 * Écoute les dépôts. La fenêtre du PC les reçoit à la place de la page, et les annonce par
 * `mnesie-files` : voir `apps/desktop/src/files.rs`.
 */
export const listenToDrops = ({ canDrop, dropped }) => {
  addEventListener('mnesie-files', ({ detail: { step, files } }) => {
    if (step === 'over' && files.length && canDrop()) showVeil(files);
    else hideVeil(step === 'drop');
    if (step === 'drop' && files.length && canDrop()) dropped(files);
  });
};
