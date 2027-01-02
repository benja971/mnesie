// L'image ou la vidéo d'une fiche, en grand.
import { source } from './app-state.js';
import { h, icon, tip } from './dom.js';
import { enlarge, shrink } from './motion.js';

// La fiche dont l'image ou la vidéo est ouverte en grand.
/** @type {Entry | null} */
export let viewing = null;

/**
 * @param {Entry} entry
 * @param {ReturnType<Source['media']>} media
 */
export const view = (entry, media) => {
  let position = 0;
  const stage = h('div', {});
  /** @param {number} step */
  const show = (step) => {
    position = (position + step + media.length) % media.length;
    const { mime, url } = media[position];
    stage.replaceChildren(
      mime.startsWith('video/')
        ? // Le format d'un reel, le temps de connaître celui de la vidéo : l'image ne saute pas.
          h('video', { src: url, controls: true, autoplay: true, playsinline: true, onloadedmetadata: /** @param {Event} event */ (event) => /** @type {Element} */ (event.target).classList.add('ready') })
        : h('img', { src: url, alt: `${entry.title}, média ${position + 1} sur ${media.length}` }),
    );
  };
  /**
   * @param {string} label
   * @param {string} picture
   * @param {string} name
   * @param {number} by
   */
  const step = (label, picture, name, by) =>
    media.length > 1 && h('button', { class: `round step ${name}`, type: 'button', 'aria-label': label, onclick: () => show(by) }, icon(picture));
  const dialog = h(
    'dialog',
    { class: 'viewer', 'aria-label': entry.title },
    stage,
    step('Média précédent', 'back', 'previous', -1),
    step('Média suivant', 'forward', 'next', 1),
    source.state.kind === 'laptop' && h('button', { class: 'round grab', type: 'button', 'data-act': 'image', 'aria-label': "Copier l'image" }, icon('image'), tip("Copier l'image", 'I')),
    h('button', { class: 'round', type: 'button', 'aria-label': 'Fermer', onclick: () => dialog.close() }, icon('cross')),
  );
  dialog.addEventListener('click', (event) => event.target === dialog && dialog.close());
  dialog.addEventListener('keydown', (event) => {
    if (/** @type {Element} */ (event.target).tagName === 'VIDEO') return;
    if (event.key === 'ArrowLeft') show(-1);
    if (event.key === 'ArrowRight') show(1);
  });
  const cover = /** @type {HTMLImageElement} */ (document.querySelector(`.shell:not(.leaving) [data-entry="${CSS.escape(entry.id)}"] .cover img.thumb`));
  dialog.addEventListener('close', () => {
    viewing = null;
    dialog.querySelector('video')?.pause();
    shrink(dialog, cover);
  });
  viewing = entry;
  document.body.append(dialog);
  show(0);
  dialog.showModal();
  const image = stage.querySelector('img');
  if (image) {
    // Sa taille n'est connue qu'une fois lue.
    dialog.style.opacity = /** @type {any} */ (0);
    image.decode().catch(() => {}).then(() => {
      dialog.style.opacity = '';
      if (dialog.open) enlarge(dialog, cover);
    });
  } else {
    const video = stage.querySelector('video');
    if (cover?.src) /** @type {HTMLVideoElement} */ (video).poster = cover.src;
    enlarge(dialog, cover);
  }
};
