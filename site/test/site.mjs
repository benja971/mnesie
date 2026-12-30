// Essaie le site construit dans un navigateur. Usage : npm run build && npm test
import { createRequire } from 'node:module';
import { createServer } from 'node:http';
import { readFile } from 'node:fs/promises';
import { extname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import assert from 'node:assert/strict';
import { MEMORIES, layWall } from '../src/data/memories.js';

const { chromium } = createRequire(import.meta.url)('playwright');
const root = fileURLToPath(new URL('../dist/', import.meta.url));
// Les mêmes règles qu'en ligne.
const policy = (await readFile(new URL('../host/Caddyfile', import.meta.url), 'utf8')).match(/Content-Security-Policy "(.+)"/)[1];
const TYPES = { '.html': 'text/html', '.css': 'text/css', '.js': 'text/javascript', '.svg': 'image/svg+xml', '.webp': 'image/webp', '.woff2': 'font/woff2' };
const server = createServer(async (request, response) => {
  const path = new URL(request.url, 'http://site').pathname;
  try {
    const data = await readFile(join(root, path === '/' ? 'index.html' : path));
    response.writeHead(200, { 'content-type': TYPES[extname(path)] ?? 'text/html', 'content-security-policy': policy }).end(data);
  } catch {
    response.writeHead(404).end();
  }
}).listen(0);
const url = `http://localhost:${server.address().port}`;

const QUERIES = {
  'courbe jaune': 'courbe', 'tram jaune': 'tram', 'zéro grumeau': 'crepe', 'plan bleu': 'plan', 'œuf coulant': 'ramen',
  'la recette de crêpes': 'crepe', 'nageur eau turquoise': 'mer', 'trouver un bug avec git': 'terminal', 'photo des étoiles': 'etoiles',
  'prix d’un logo': 'tarifs', 'réunion imprimeur': 'carnet', 'réparer mon vélo': 'velo', 'mal dormir': 'lune', 'plante dans un verre': 'bouture',
  'jeu d’échecs': 'echecs', 'randonnée à l’aube': 'sentier', 'planche en bois': 'bois', 'trois jours à lisbonne': 'lisbonne',
};

const browser = await chromium.launch({ channel: process.env.PLAYWRIGHT_CHANNEL });
const open = async (options, path = '/') => {
  const page = await browser.newPage(options);
  page.on('pageerror', (error) => assert.fail(error.message));
  page.on('console', (message) => assert.notEqual(message.type(), 'error', message.text()));
  page.on('response', (response) => assert.ok(response.ok(), `${response.status()} ${response.url()}`));
  await page.goto(url + path, { waitUntil: 'networkidle' });
  return page;
};
const lit = (page) => page.locator('.lit').getAttribute('src');
const fits = (page) => page.evaluate(() => document.documentElement.scrollWidth <= innerWidth);

const checks = {
  'chaque souvenir a sa place au centre du mur': async () => {
    const { places } = layWall();
    assert.deepEqual(MEMORIES.filter(({ id }) => !places.has(id)), []);
  },
  'chaque recherche allume le bon souvenir': async () => {
    const page = await open({ viewport: { width: 1440, height: 810 } });
    for (const [query, id] of Object.entries(QUERIES)) {
      await page.fill('input', query);
      await page.waitForFunction((title) => document.querySelector('h1').textContent === title, `« ${query} »`);
      await page.waitForFunction((src) => document.querySelector('.lit').getAttribute('src') === src, `/cards/${id}.webp`, { timeout: 3000 })
        .catch(async () => assert.fail(`« ${query} » allume ${await lit(page)}, pas ${id}`));
    }
    await page.fill('input', 'xyzzy');
    await page.waitForSelector('.story.dark.none');
    await page.fill('input', '');
    await page.waitForSelector('.story:not(.dark)');
    assert.equal(await lit(page), '/cards/courbe.webp');
  },
  'la carte allumée recouvre la sienne sur le mur': async () => {
    for (const viewport of [{ width: 1440, height: 810 }, { width: 390, height: 844 }, { width: 1920, height: 1080 }]) {
      const page = await open({ viewport });
      await page.fill('input', 'plan bleu');
      await page.waitForTimeout(1900);
      const gap = await page.evaluate(() => {
        const middle = (node) => { const { x, y, width, height } = node.getBoundingClientRect(); return [x + width / 2, y + height / 2]; };
        const [x, y] = middle(document.querySelector('.lit'));
        return Math.min(...[...document.querySelectorAll('.story .wall img[src="/cards/plan.webp"]')].map((node) => Math.hypot(middle(node)[0] - x, middle(node)[1] - y)));
      });
      assert.ok(gap < 12, `écart de ${gap} px à ${viewport.width}`);
      assert.ok(await fits(page));
      await page.close();
    }
  },
  'le trajet montre ses trois étapes l’une après l’autre': async () => {
    const page = await open({ viewport: { width: 1440, height: 810 } });
    for (const [at, name] of [[0.25, 'one'], [0.56, 'two'], [0.95, 'three']]) {
      const seen = await page.evaluate(async (share) => {
        scrollTo(0, (document.querySelector('.story').offsetHeight - innerHeight) * share);
        await new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
        return [...document.querySelectorAll('.step')].filter((step) => getComputedStyle(step.querySelector('.caption')).opacity > 0.5).map((step) => step.classList[1]);
      }, at);
      assert.deepEqual(seen, [name]);
    }
  },
  'le menu Partager s’ouvre dans l’écran du téléphone': async () => {
    for (const viewport of [{ width: 1440, height: 810 }, { width: 390, height: 844 }]) {
      const page = await open({ viewport });
      const fitsIn = (share) => page.evaluate(async (at) => {
        scrollTo(0, (document.querySelector('.story').offsetHeight - innerHeight) * at);
        await new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
        const [phone, sheet] = ['.phone', '.sheet'].map((name) => document.querySelector(name).getBoundingClientRect());
        return sheet.bottom <= phone.bottom && sheet.left >= phone.left && sheet.right <= phone.right;
      }, share);
      assert.equal(await fitsIn(0.28), true);
      assert.equal(await fitsIn(0.37), false);
    }
  },
  'animations réduites : tout est visible sans défilement lié': async () => {
    const page = await open({ viewport: { width: 1440, height: 810 }, reducedMotion: 'reduce' });
    const hidden = await page.evaluate(() => [...document.querySelectorAll('.caption, .record, .phone, .sheet, .pieces > div')].filter((node) => getComputedStyle(node).opacity !== '1').length);
    assert.equal(hidden, 0);
    await page.fill('input', 'tram jaune');
    await page.waitForFunction(() => document.querySelector('.lit').getAttribute('src').includes('tram'));
    const project = await open({ viewport: { width: 1440, height: 810 }, reducedMotion: 'reduce' }, '/le-projet.html');
    assert.equal(await project.locator('.tell:visible').count(), 4);
  },
  'sans JavaScript, la page se lit': async () => {
    const page = await open({ javaScriptEnabled: false });
    assert.match(await page.locator('main').innerText(), /Celui avec la courbe jaune[\s\S]*Il t’en garde une fiche[\s\S]*Retrouve les tiens/);
    await page.close();
  },
  'le souvenir trouvé continue dans Fonctionnement': async () => {
    const page = await open({ viewport: { width: 1440, height: 810 } });
    await page.fill('input', 'plan bleu');
    await page.waitForFunction(() => document.querySelector('.lit').getAttribute('src').includes('plan'));
    await page.click('nav >> text=Fonctionnement');
    await page.waitForFunction(() => document.querySelector('.way .lit')?.getAttribute('src') === '/cards/plan.webp');
    assert.equal(await page.locator('.asked').textContent(), 'plan bleu');
  },
  'Fonctionnement montre une face de la carte par étape': async () => {
    for (const [viewport, middle] of [[{ width: 1440, height: 810 }, 0.5], [{ width: 390, height: 844 }, 0.74]]) {
      const page = await open({ viewport }, '/fonctionnement.html');
      for (let step = 1; step <= 5; step += 1) {
        const seen = await page.evaluate(async ([rank, share]) => {
          const { y, height } = document.querySelectorAll('.route li')[rank - 1].getBoundingClientRect();
          scrollBy(0, y + height / 2 - innerHeight * share);
          await new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
          return [...document.querySelectorAll('.layer')].filter((layer) => getComputedStyle(layer).opacity > 0.5).map((layer) => layer.classList[1]);
        }, [step, middle]);
        assert.deepEqual(seen, [`l${step}`]);
      }
    }
  },
  'le champ de recherche se distingue des boutons et prend le clic': async () => {
    const page = await open({ viewport: { width: 1440, height: 810 } });
    await page.locator('.ask').click({ position: { x: 20, y: 30 } });
    assert.ok(await page.locator('.ask input').evaluate((input) => input === document.activeElement));
    const radius = (name) => page.locator(name).first().evaluate((node) => parseFloat(getComputedStyle(node).borderRadius));
    assert.ok(await radius('.ask input') < 20 && await radius('.button') > 50);
  },
  'Télécharger propose un seul fichier, celui de l’appareil du visiteur': async () => {
    const agents = { linux: 'X11; Linux x86_64', android: 'Linux; Android 15; Pixel 7', autre: 'iPhone; CPU iPhone OS 18_0 like Mac OS X' };
    for (const [device, system] of Object.entries(agents)) {
      const page = await open({ userAgent: `Mozilla/5.0 (${system})` }, '/telecharger.html');
      assert.deepEqual(await page.locator('[data-device]:visible').evaluateAll((offers) => offers.map((offer) => offer.dataset.device)), [device]);
      assert.equal(await page.locator('.button.main:visible').count(), 1);
    }
  },
  'les commandes de Télécharger se copient': async () => {
    const page = await open({ permissions: ['clipboard-read', 'clipboard-write'] }, '/telecharger.html');
    await page.locator('#pc [data-copy]').click();
    assert.equal(await page.evaluate(() => navigator.clipboard.readText()), 'chmod +x scriptor-x86_64.AppImage\n./scriptor-x86_64.AppImage --install');
  },
  'Le projet montre un temps de l’histoire à la fois, sans sortir de l’écran': async () => {
    for (const viewport of [{ width: 1440, height: 810 }, { width: 390, height: 844 }]) {
      const page = await open({ viewport }, '/le-projet.html');
      for (const [at, name] of [[0.02, 't1'], [0.35, 't2'], [0.58, 't3'], [0.98, 't4']]) {
        const { seen, out } = await page.evaluate(async (share) => {
          scrollTo(0, (document.querySelector('.gather').offsetHeight - innerHeight) * share);
          await new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
          const boxes = [...document.querySelectorAll('.thing')].map((node) => node.getBoundingClientRect());
          return {
            seen: [...document.querySelectorAll('.tell')].filter((node) => getComputedStyle(node).opacity > 0.5).map((node) => node.classList[1]),
            out: boxes.filter(({ left, right, top, bottom }) => left < 0 || right > innerWidth || top < 0 || bottom > innerHeight).length,
          };
        }, at);
        assert.deepEqual(seen, [name]);
        // Au début, les souvenirs débordent exprès.
        if (name !== 't1') assert.equal(out, 0, `${name} à ${viewport.width}`);
      }
    }
  },
  'le menu ramène à l’accueil depuis chaque page': async () => {
    for (const viewport of [{ width: 1440, height: 810 }, { width: 360, height: 740 }]) {
      for (const path of ['/fonctionnement.html', '/le-projet.html', '/telecharger.html']) {
        const page = await open({ viewport }, path);
        await page.locator('nav').getByText('Accueil', { exact: true }).click();
        await page.waitForSelector('.story');
        assert.equal(await page.locator('nav [aria-current]').innerText(), 'Accueil');
        await page.close();
      }
    }
  },
  'le relais ouvert à tous et sa page vont ensemble': async () => {
    const page = await open({}, '/telecharger.html');
    const links = await page.locator('a[href="/confidentialite.html"]').count();
    const { status } = await fetch(`${url}/confidentialite.html`);
    assert.equal(status, links ? 200 : 404);
  },
  'toutes les pages tiennent sur un téléphone': async () => {
    for (const path of ['/', '/fonctionnement.html', '/le-projet.html', '/telecharger.html', '/mentions.html', '/confidentialite.html', '/404.html']) {
      const page = await open({ viewport: { width: 360, height: 740 } }, path);
      assert.ok(await fits(page), path);
    }
  },
};

let failed = 0;
for (const [name, check] of Object.entries(checks)) {
  try {
    await check();
    console.log(`ok   ${name}`);
  } catch (error) {
    failed += 1;
    console.error(`ÉCHEC ${name}\n     ${error.message}`);
  }
}
await browser.close();
server.close();
process.exitCode = failed ? 1 : 0;
