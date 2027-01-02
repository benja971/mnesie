// Tests de la fenêtre du PC, vue de l'extérieur : souris, clavier et image de l'écran.
// Lancer avec `mnesie-desktop-test`, après `cargo build`.
import assert from 'node:assert/strict';
import { execFile, execFileSync, spawn } from 'node:child_process';
import { createHash } from 'node:crypto';
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { after, before, test } from 'node:test';
import { setTimeout as sleep } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';
import { promisify } from 'node:util';
import { drawScreens, ownModel, writeLibrary, writeSends } from '../../../packages/interface/test/demo.mjs';

const run = promisify(execFile);
const { chromium } = createRequire(import.meta.url)('playwright');
const MNESIE = resolve(process.env.MNESIE_BIN ?? 'target/debug/mnesie');
const DESKTOP = resolve(process.env.MNESIE_DESKTOP_BIN);
const SHOTS = resolve(process.env.MNESIE_SHOTS ?? 'target/desktop');
const PORT = 8433;
const DELAY = 30_000;
const RED = 'srgb(254,0,0)';
const BLUE = 'srgb(0,0,254)';

const home = mkdtempSync(join(tmpdir(), 'mnesie-desktop-'));
const opened = join(home, 'opened');
const env = {
  ...process.env,
  HOME: home,
  XDG_DATA_HOME: join(home, 'data'),
  XDG_CACHE_HOME: join(home, 'cache'),
  XDG_CONFIG_HOME: join(home, 'config'),
  XDG_STATE_HOME: join(home, 'state'),
  XDG_RUNTIME_DIR: join(home, 'run'),
  GDK_BACKEND: 'x11',
  LIBGL_ALWAYS_SOFTWARE: '1',
  // Pas de carte son dans la CI : le son est décodé, puis jeté.
  PULSE_SERVER: 'none',
  GTK_A11Y: 'none',
};
const children = [];
let server;

const start = (command, args, options = {}) => {
  const child = spawn(command, args, { env, stdio: ['ignore', 'inherit', 'inherit'], ...options });
  children.push(child);
  child.ended = new Promise((done) => child.once('exit', done));
  return child;
};

const until = async (what, check) => {
  const limit = Date.now() + DELAY;
  let last;
  while (Date.now() < limit) {
    last = await check();
    if (last) return last;
    await sleep(200);
  }
  await shot('echec');
  throw new Error(`Délai dépassé : ${what}`);
};

const shot = async (name) => {
  const path = join(SHOTS, `${name}.png`);
  await run('magick', ['import', '-window', 'root', path], { env });
  return path;
};

// Mots lus à l'écran, avec leur centre.
const words = async () => {
  const path = await shot('ecran');
  const big = join(home, 'big.png');
  // Texte clair sur fond noir : inversé et agrandi, il se lit bien mieux.
  await run('magick', [path, '-colorspace', 'gray', '-negate', '-resize', '200%', big]);
  const { stdout } = await run('tesseract', [big, '-', '--psm', '11', '-l', 'eng', 'tsv']);
  return stdout.split('\n').slice(1).map((line) => line.split('\t')).filter((cells) => cells[11]?.trim()).map((cells) => ({
    text: cells[11],
    x: Math.round((Number(cells[6]) + Number(cells[8]) / 2) / 2),
    y: Math.round((Number(cells[7]) + Number(cells[9]) / 2) / 2),
  }));
};
const see = async (pattern) => {
  let read = [];
  try {
    return await until(`« ${pattern} » à l'écran`, async () => {
      read = await words();
      return read.find(({ text }) => pattern.test(text));
    });
  } catch (error) {
    throw new Error(`${error.message}\nMots lus : ${read.map(({ text }) => text).join(' ')}`);
  }
};
const clipboard = async (type) => (await run('xclip', ['-selection', 'clipboard', '-t', type, '-o'], { env, encoding: 'buffer', timeout: 5000 }).catch(() => ({ stdout: Buffer.alloc(0) }))).stdout;
const xdotool = (...args) => run('xdotool', args.map(String), { env });
const click = ({ x, y }) => xdotool('mousemove', x, y, 'click', 1);
const color = async ({ x, y }) => {
  const { stdout } = await run('magick', [await shot('ecran'), '-format', `%[pixel:p{${x},${y}}]`, 'info:'], { env });
  return stdout;
};
const channels = (value) => value.match(/[\d.]+/g).slice(0, 3).map(Number);
const near = (value, expected) => channels(value).every((channel, rank) => Math.abs(channel - channels(expected)[rank]) < 40);

const serve = async () => {
  server = start(MNESIE, ['serve', '--port', String(PORT)], { stdio: ['ignore', 'pipe', 'inherit'] });
  await new Promise((ready) => server.stdout.once('data', ready));
};
const desktop = () => start(DESKTOP, ['--port', String(PORT)]);

// La vidéo d'un vrai reel : H.264 et AAC dans un MP4. Rouge puis bleue, pour la voir avancer.
const useReelVideo = () => {
  const captures = join(env.XDG_DATA_HOME, 'mnesie', 'v2', 'captures');
  const id = `capture-${parseInt(createHash('sha256').update('DEMO1').digest('hex').slice(0, 12), 16)}`;
  const file = join(captures, id, 'proofs', 'media-0.mp4');
  const colors = ['red', 'blue'].flatMap((name) => ['-f', 'lavfi', '-i', `color=${name}:s=540x960:r=30:d=4`]);
  execFileSync('ffmpeg', ['-v', 'error', ...colors, '-f', 'lavfi', '-i', 'sine=440:d=8', '-filter_complex', '[0][1]concat=n=2:v=1[v]', '-map', '[v]', '-map', '2:a', '-c:v', 'libx264', '-pix_fmt', 'yuv420p', '-c:a', 'aac', file]);
  const content = readFileSync(file);
  const path = join(captures, id, 'manifest.json');
  const manifest = JSON.parse(readFileSync(path));
  Object.assign(manifest.artifacts[0], { path: 'proofs/media-0.mp4', mime: 'video/mp4', size_bytes: content.length, sha256: createHash('sha256').update(content).digest('hex') });
  writeFileSync(path, JSON.stringify(manifest));
};

// Un faux navigateur par défaut, qui note l'adresse reçue.
const useFakeBrowser = () => {
  const browser = join(home, 'browser');
  writeFileSync(browser, `#!/bin/sh\nenv > '${opened}.env'\nprintf '%s\\n' "$1" >> '${opened}'\n`);
  chmodSync(browser, 0o755);
  mkdirSync(join(env.XDG_DATA_HOME, 'applications'), { recursive: true });
  writeFileSync(join(env.XDG_DATA_HOME, 'applications', 'browser.desktop'), `[Desktop Entry]\nType=Application\nName=Browser\nExec=${browser} %u\nMimeType=x-scheme-handler/https;x-scheme-handler/http;\n`);
  mkdirSync(env.XDG_CONFIG_HOME, { recursive: true });
  writeFileSync(join(env.XDG_CONFIG_HOME, 'mimeapps.list'), '[Default Applications]\nx-scheme-handler/https=browser.desktop\nx-scheme-handler/http=browser.desktop\n');
};

before(async () => {
  ownModel(env.XDG_CONFIG_HOME);
  mkdirSync(SHOTS, { recursive: true });
  mkdirSync(env.XDG_RUNTIME_DIR, { mode: 0o700 });
  const chrome = await chromium.launch();
  writeLibrary(env.XDG_DATA_HOME, await drawScreens(chrome));
  await chrome.close();
  writeSends(env.XDG_DATA_HOME);
  useReelVideo();
  useFakeBrowser();
  const display = start('Xvfb', ['-displayfd', '3', '-screen', '0', '1280x820x24', '-nolisten', 'tcp'], { stdio: ['ignore', 'ignore', 'ignore', 'pipe'] });
  env.DISPLAY = `:${String(await new Promise((ready) => display.stdio[3].once('data', ready))).trim()}`;
  start('openbox', [], { stdio: 'ignore' });
});

after(async () => {
  for (const child of children.reverse()) child.kill();
  await Promise.all(children.map((child) => child.ended));
  rmSync(home, { recursive: true, force: true, maxRetries: 5 });
});

test('la fenêtre attend le service, montre la bibliothèque, lit une vidéo et se ferme sans reste', async () => {
  const app = desktop();
  await see(/joignable/);
  await shot('1-attente');

  await serve();
  await see(/Biblioth/);
  const { stdout } = await xdotool('search', '--class', 'dev.niddam.mnesie');
  assert.ok(stdout.trim(), 'la fenêtre porte le nom de son entrée dans le lanceur');
  await see(/^Dashboard/);
  await sleep(1000);
  await shot('2-bibliotheque');

  // L'en-tête déplace la fenêtre, et un double clic lui donne tout l'écran.
  const geometry = async () => {
    const [id] = (await xdotool('search', '--onlyvisible', '--class', 'dev.niddam.mnesie')).stdout.trim().split('\n');
    const [, x, y, width, height] = (await xdotool('getwindowgeometry', '--shell', id)).stdout.match(/X=(-?\d+)\nY=(-?\d+)\nWIDTH=(\d+)\nHEIGHT=(\d+)/).map(Number);
    return { id, x, y, width, height };
  };
  const { id } = await geometry();
  await xdotool('windowsize', '--sync', id, 1000, 640);
  await xdotool('windowmove', '--sync', id, 100, 60);
  await sleep(700);
  const placed = await geometry();
  const brand = await see(/^Mn.sie$/);
  await xdotool('mousemove', brand.x + 60, brand.y, 'mousedown', 1);
  await sleep(300);
  for (let step = 1; step <= 5; step += 1) await xdotool('mousemove', brand.x + 60 + step * 20, brand.y + step * 10);
  await xdotool('mouseup', 1);
  await sleep(500);
  const moved = await geometry();
  assert.ok(Math.abs(moved.x - placed.x - 100) < 15 && Math.abs(moved.y - placed.y - 50) < 15, `déplacée de ${moved.x - placed.x}, ${moved.y - placed.y}`);
  await shot('2-deplacee');
  await xdotool('mousemove', brand.x + 160, brand.y + 50, 'click', '--repeat', 2, '--delay', 80, 1);
  await until('la fenêtre agrandie', async () => (await geometry()).width > 1200);
  await sleep(500);

  // Ctrl N ouvre l'ajout d'un lien.
  await xdotool('key', 'ctrl+n');
  await see(/^Relancer$/);
  await shot('2-ajout');
  await xdotool('key', 'Escape');
  await sleep(500);

  // Une seconde ouverture ramène la même fenêtre.
  const second = desktop();
  assert.equal(await second.ended, 0);

  // Le lien d'un reel part dans le navigateur, et la fenêtre reste sur la fiche.
  await click(await see(/^Instagram$/));
  await until("l'adresse reçue par le navigateur", () => existsSync(opened));
  assert.equal(readFileSync(opened, 'utf8'), 'https://www.instagram.com/reel/DEMO1/\n');
  await see(/^Instagram$/);
  // Le pilote graphique de la fenêtre n'est pas imposé au navigateur.
  assert.doesNotMatch(readFileSync(`${opened}.env`, 'utf8'), /^(LIBGL_DRIVERS_PATH|GBM_BACKENDS_PATH|__EGL_VENDOR_LIBRARY_FILENAMES|GSK_RENDERER|GIO_LAUNCH_DESKTOP|WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS)=|\/proc\/self\/fd\//m);

  // La vidéo passe du rouge au bleu : elle est décodée et elle avance.
  const link = await see(/^Instagram$/);
  await click({ x: link.x - 170, y: link.y - 40 });
  const middle = { x: 640, y: 400 };
  await until('la première image de la vidéo', async () => near(await color(middle), RED));
  await shot('3-video');
  await until('la suite de la vidéo', async () => near(await color(middle), BLUE));
  await xdotool('key', 'Escape');

  // Une touche copie la fiche choisie, une autre son image.
  await see(/^Instagram$/);
  await xdotool('key', 'c');
  await until('le texte copié', async () => (await clipboard('UTF8_STRING')).toString().startsWith('# Dashboard'));
  await xdotool('key', 'i');
  await until("l'image copiée", async () => (await clipboard('image/png')).subarray(1, 4).toString() === 'PNG');

  await xdotool('key', 'ctrl+k');
  await xdotool('type', '--delay', 40, 'courbe violette');
  await see(/pointill/);
  await shot('4-recherche');
  await xdotool('key', 'Escape');

  // Le service redémarre : la fenêtre le retrouve seule.
  server.kill();
  await server.ended;
  await xdotool('key', 'F5');
  await see(/joignable/);
  await serve();
  await see(/Biblioth/);

  // Le raccourci du bureau ouvre la recherche seule. Copier l'efface, Entrée ouvre la fiche.
  const search = async () => assert.equal(await start(DESKTOP, ['--search']).ended, 0);
  const isSearching = async () => Boolean((await xdotool('search', '--onlyvisible', '--name', '^Recherche Mnésie$').catch(() => ({ stdout: '' }))).stdout.trim());
  await search();
  await until('la fenêtre de recherche', isSearching);
  await see(/Derni/);
  await xdotool('type', '--delay', 40, 'kanban');
  await see(/^Kanban/);
  await shot('5-recherche-seule');
  await xdotool('key', 'ctrl+c');
  await until('la fin de la recherche', async () => !(await isSearching()));
  // Un terminal colle le texte, avec le chemin des images ; un navigateur prend les fichiers.
  const text = (await clipboard('UTF8_STRING')).toString();
  assert.match(text, /^# .*Kanban/);
  const paths = [...text.matchAll(/^@(.+)$/gm)].map(([, path]) => path);
  const files = (await clipboard('text/uri-list')).toString().trim().split(/\r?\n/).map(fileURLToPath);
  assert.equal(paths.length, 3);
  assert.deepEqual(files.slice(1), paths);
  const joined = readFileSync(files[0], 'utf8');
  assert.match(joined, /^# .*Kanban/);
  assert.doesNotMatch(joined, /^@/m);
  await search();
  await until('le retour de la recherche', isSearching);
  await xdotool('key', 'Return');
  await until('la fiche dans la fenêtre principale', async () => !(await isSearching()));
  await see(/^Kanban/);
  await see(/Biblioth/);
  // Ce mot n'est écrit que dans la fiche ouverte.
  await see(/^comparer/);
  await xdotool('key', 'j');
  await see(/^verra$/);
  await sleep(1000);
  await shot('6-images');
  await xdotool('key', 'Escape');
  await shot('6-fiche-ouverte');

  // Des fichiers glissés depuis une autre application, posés n'importe où dans la fenêtre.
  const [note, photo] = [join(home, 'Farandole d’été.md'), join(home, 'photo.heic')];
  writeFileSync(note, '# Danse\n\nUne ronde.');
  writeFileSync(photo, 'image');
  const source = start('dragon-drop', ['--all', '--on-top', note, photo], { stdio: 'ignore' });
  const sourceId = await until('la source du glissement', async () => (await xdotool('search', '--onlyvisible', '--class', 'dragon').catch(() => ({ stdout: '' }))).stdout.trim().split('\n').pop());
  await xdotool('windowmove', '--sync', sourceId, 0, 0);
  await sleep(500);
  await xdotool('mousemove', 40, 40, 'mousedown', 1);
  for (let step = 1; step <= 12; step += 1) {
    await xdotool('mousemove', 40 + step * 50, 40 + step * 50);
    await sleep(60);
  }
  await see(/^Markdown$/);
  await shot('7-depot');
  await xdotool('mouseup', 1);
  // Le service a reçu le fichier : la source peut partir, et ne cache plus l'écran.
  await until('le fichier déposé dans les Envois', async () => {
    const { sends } = await (await fetch(`http://localhost:${PORT}/api/sends`)).json();
    return sends.some(({ title }) => title?.startsWith('Farandole'));
  });
  source.kill();
  await see(/^photo/);
  await see(/^Farandole/);
  await see(/^Ajout.s$/);
  await shot('7-depose');
  // La fiche ajoutée est dans la bibliothèque.
  await xdotool('key', 'Escape');
  await sleep(500);
  await see(/^Farandole/);
  await shot('7-bibliotheque');

  // Une note encore en cours de frappe est gardée par la fermeture.
  await xdotool('key', 'n');
  await see(/^Ma$/);
  await sleep(500);
  await xdotool('type', '--delay', 20, 'note de derniere seconde');
  await xdotool('key', 'ctrl+q');
  assert.equal(await app.ended, 0);
  const { entries } = await (await fetch(`http://localhost:${PORT}/api/library`)).json();
  assert.ok(entries.some(({ note }) => note === 'note de derniere seconde'), 'la note est enregistrée');
  let rest;
  await until('la fin des processus de la fenêtre', async () => {
    rest = (await run('pgrep', ['-af', 'mnesie-desktop(-wrapped)? --port|WebKit(Web|Network|GPU)Process']).catch(() => ({ stdout: '' }))).stdout.trim();
    return !rest;
  }).catch((error) => {
    throw new Error(`${error.message}\n${rest}`);
  });
  assert.match(readFileSync(join(env.XDG_STATE_HOME, 'mnesie', 'desktop.ini'), 'utf8'), /width=\d+/);
});
