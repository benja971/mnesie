import { RELAY } from '../data/links.js';

const PATHS = ['/', '/fonctionnement.html', '/le-projet.html', '/telecharger.html', '/mentions.html', ...(RELAY.open ? ['/confidentialite.html'] : [])];

export const GET = ({ site }) =>
  new Response(
    `<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n${PATHS.map((path) => `  <url><loc>${new URL(path, site)}</loc></url>`).join('\n')}\n</urlset>\n`,
  );
