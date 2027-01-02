import { defineConfig } from 'astro/config';

export default defineConfig({
  site: 'https://mnesie.benjamin-niddam.dev',
  build: { format: 'file' },
  devToolbar: { enabled: false },
  // La police et la recherche viennent de `packages/interface`.
  // Le minifieur efface `animation-timeline` à côté de `animation` : le CSS reste tel quel.
  // Aucun script dans les pages : la Content-Security-Policy les refuse.
  vite: { build: { cssMinify: false, assetsInlineLimit: 0 }, server: { fs: { allow: ['../..'] } } },
});
