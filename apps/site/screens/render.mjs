// Photographie la vraie app, remplie avec les souvenirs du mur. À relancer quand l'app ou les souvenirs changent.
// Usage : node apps/site/screens/render.mjs
import { createRequire } from 'node:module';
import { createServer } from 'node:http';
import { mkdirSync, writeFileSync } from 'node:fs';
import { readFile } from 'node:fs/promises';
import { extname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { MEMORIES } from '../src/data/memories.js';

const { chromium } = createRequire(import.meta.url)('playwright');
const path = (relative) => fileURLToPath(new URL(relative, import.meta.url));
const TYPES = { '.html': 'text/html', '.css': 'text/css', '.js': 'text/javascript', '.svg': 'image/svg+xml', '.webp': 'image/webp', '.woff2': 'font/woff2' };

const ORDER = ['courbe', 'crepe', 'plan', 'tram', 'kanban', 'etoiles', 'lisbonne', 'ramen', 'liste', 'mer', 'tarifs', 'velo', 'centrer', 'sentier'];
const THEMES = { courbe: 'Dashboard', kanban: 'Liste', liste: 'Liste', centrer: 'Interface', grille: 'Interface' };
const HOURS = [1, 3, 5, 26, 29, 50, 74, 80, 98, 120, 126, 140, 150, 160];
const now = Math.floor(Date.now() / 1000);

const entryOf = (id, rank) => {
  const { title, source, pieces, summary, points, tall } = MEMORIES.find((memory) => memory.id === id);
  const [name, detail = ''] = source.split(' · ');
  const [minutes, seconds] = detail.split(':').map(Number);
  const text = (label) => pieces.find(([origin]) => origin === label)?.[1] ?? null;
  const kind = tall ? 'reel' : name === 'PDF' ? 'pdf' : name === 'Note' ? 'text' : 'page';
  return {
    id, capture_id: id, kind, title, summary, points,
    platform: tall ? 'instagram' : null,
    handle: tall ? name.slice(1) : null,
    site: kind === 'page' ? detail : null,
    page_count: kind === 'pdf' ? parseInt(detail, 10) : null,
    url: tall ? 'https://www.instagram.com/reel/EXEMPLE/' : kind === 'page' ? `https://${detail}/` : null,
    duration_secs: tall ? minutes * 60 + seconds : null,
    media: tall ? [{ artifact_id: 'media-0', mime: 'video/webm' }] : [],
    visual: text('Ce qu’on voit'), transcript: text('Ce qui est dit'), caption: null, text: null, tools: null, note: null,
    theme: THEMES[id] ?? 'Autre', described: true, has_thumbnail: true, statements: [], search_terms: [],
    added_at: now - HOURS[rank] * 3600, captured_at: now, published_at: now,
  };
};
const answers = {
  '/api/library': { entries: ORDER.map(entryOf), themes: ['Dashboard', 'Liste', 'Interface', 'Autre'] },
  '/api/sends': { sends: [] },
};

const server = createServer(async (request, response) => {
  const { pathname } = new URL(request.url, 'http://app');
  if (answers[pathname]) return response.writeHead(200, { 'content-type': 'application/json' }).end(JSON.stringify(answers[pathname]));
  const file = pathname.startsWith('/api/thumbnails/') ? path(`../public/cards/${pathname.split('/').pop()}.webp`) : join(path('../../../packages/interface'), pathname === '/' ? 'index.html' : pathname);
  try {
    const data = await readFile(file);
    response.writeHead(200, { 'content-type': TYPES[extname(file)] ?? 'text/html' }).end(data);
  } catch {
    response.writeHead(404).end();
  }
}).listen(0);

const SHOTS = {
  pc: [{ viewport: { width: 1200, height: 750 }, deviceScaleFactor: 1.6 }, '#/bibliotheque/courbe'],
  liste: [{ viewport: { width: 390, height: 844 }, deviceScaleFactor: 1.6, isMobile: true, hasTouch: true }, '#/bibliotheque'],
};
mkdirSync(path('../public/screens/'), { recursive: true });
const browser = await chromium.launch();
for (const [name, [options, hash]] of Object.entries(SHOTS)) {
  const page = await browser.newPage({ ...options, reducedMotion: 'reduce', serviceWorkers: 'block' });
  page.on('pageerror', (error) => { throw error; });
  await page.goto(`http://localhost:${server.address().port}/${hash}`);
  await page.locator('.row, .card').first().waitFor();
  await page.waitForLoadState('networkidle');
  await page.evaluate(() => document.fonts.ready);
  const png = (await page.screenshot()).toString('base64');
  const webp = await page.evaluate(async (source) => {
    const image = new Image();
    image.src = `data:image/png;base64,${source}`;
    await image.decode();
    const canvas = Object.assign(document.createElement('canvas'), { width: image.width, height: image.height });
    canvas.getContext('2d').drawImage(image, 0, 0);
    return canvas.toDataURL('image/webp', 0.8).split(',')[1];
  }, png);
  writeFileSync(path(`../public/screens/${name}.webp`), Buffer.from(webp, 'base64'));
  await page.close();
}
await browser.close();
server.close();
