// Dessine chaque visuel de `art.mjs` en image. À relancer après une retouche.
// Usage : node apps/site/cards/render.mjs
import { createRequire } from 'node:module';
import { mkdirSync, writeFileSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { ART } from './art.mjs';

const { chromium } = createRequire(import.meta.url)('playwright');
const output = fileURLToPath(new URL('../public/cards/', import.meta.url));
const font = readFileSync(new URL('../../../packages/interface/fonts/inter.woff2', import.meta.url)).toString('base64');
// Un grain léger évite l'aspect trop lisse du vectoriel. Les photos ont déjà le leur.
const grain = `<filter id="grain"><feTurbulence type="fractalNoise" baseFrequency=".9" numOctaves="2"/><feColorMatrix values="0 0 0 0 .5  0 0 0 0 .5  0 0 0 0 .5  0 0 0 .5 0"/></filter>`;

mkdirSync(output, { recursive: true });
const browser = await chromium.launch();
const page = await browser.newPage({ deviceScaleFactor: 1.35 });
for (const [name, [height, drawing]] of Object.entries(ART)) {
  await page.setViewportSize({ width: 360, height });
  const filled = drawing.replace(/photo:(\w+)/g, (_, id) => `data:image/webp;base64,${readFileSync(new URL(`photos/${id}.webp`, import.meta.url)).toString('base64')}`);
  await page.setContent(`<style>@font-face{font-family:Inter;src:url(data:font/woff2;base64,${font});font-weight:100 900}body{margin:0}svg{display:block;font-family:Inter}</style>
    <svg width="360" height="${height}" viewBox="0 0 360 ${height}">${grain}${filled}${drawing.startsWith('<image') ? '' : `<rect width="360" height="${height}" filter="url(#grain)" opacity=".1" style="mix-blend-mode:overlay"/>`}</svg>`);
  await page.evaluate(() => Promise.all([document.fonts.ready, ...[...document.images].map((image) => image.decode())]));
  const quality = drawing.startsWith('<image') ? 0.42 : 0.52;
  const png = (await page.screenshot()).toString('base64');
  const webp = await page.evaluate(async ([source, quality]) => {
    const image = new Image();
    image.src = `data:image/png;base64,${source}`;
    await image.decode();
    const canvas = Object.assign(document.createElement('canvas'), { width: image.width, height: image.height });
    canvas.getContext('2d').drawImage(image, 0, 0);
    return canvas.toDataURL('image/webp', quality).split(',')[1];
  }, [png, quality]);
  writeFileSync(`${output}${name}.webp`, Buffer.from(webp, 'base64'));
}
await browser.close();
