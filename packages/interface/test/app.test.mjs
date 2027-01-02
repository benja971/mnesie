// Tests de l'app dans un vrai navigateur, sur des reels inventés.
// Lancer avec `mnesie-app-test`, après `cargo build`.
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { createHash, webcrypto } from 'node:crypto';
import { once } from 'node:events';
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { request } from 'node:http';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { createInterface } from 'node:readline';
import { after, before, test } from 'node:test';
import { brief, noise } from '../entry.js';
import { describeDevice } from '../phone.js';
import { open, seal } from '../relay.js';
import { PROFILE, REELS, drawScreens, ownModel, writeLibrary, writeProfile, writeSends } from './demo.mjs';
import { installAndroid, receiveShare } from './android.mjs';
import { startCodeRelay, startRelay } from './relay.mjs';
import { isCaretVisible, outOfReach } from './sheet.mjs';

const { chromium, devices } = createRequire(import.meta.url)('playwright');
const MNESIE = resolve(process.env.MNESIE_BIN ?? 'target/debug/mnesie');
const PORT = 8432;
const PC = `http://localhost:${PORT}`;

let browser;
let images;
let server;
const home = mkdtempSync(join(tmpdir(), 'mnesie-app-'));
const env = (name) => ({ ...process.env, XDG_DATA_HOME: join(home, name), XDG_CACHE_HOME: join(home, 'cache'), XDG_CONFIG_HOME: join(home, 'config') });
const mnesie = (name, ...args) => JSON.parse(execFileSync(MNESIE, args, { env: env(name) }));

const serve = async (name, port) => {
  const child = spawn(MNESIE, ['serve', '--port', String(port)], { env: env(name), stdio: ['ignore', 'pipe', 'inherit'] });
  await new Promise((ready, failed) => {
    child.stdout.once('data', ready);
    child.once('exit', (code) => failed(new Error(`mnesie serve s'est arrêté (${code})`)));
  });
  return child;
};

before(async () => {
  ownModel(join(home, 'config'));
  browser = await chromium.launch();
  images = await drawScreens(browser);
  mkdirSync(join(home, 'demo'));
  writeLibrary(join(home, 'demo'), images);
  writeSends(join(home, 'demo'));
  mnesie('demo', 'knowledge', 'index', 'rebuild');
  server = await serve('demo', PORT);
});

after(async () => {
  server?.kill();
  await browser?.close();
  rmSync(home, { recursive: true, force: true });
});

const openPage = async (context, url) => {
  const page = await context.newPage();
  page.problems = [];
  page.on('pageerror', (error) => page.problems.push(error.message));
  page.on('console', (message) => message.type() === 'error' && page.problems.push(`${message.text()} ${message.location().url}`));
  await page.goto(url);
  return page;
};

/** Une image à relire, seulement si `SHOTS` nomme un dossier. */
const shot = async (page, name) => process.env.SHOTS && (await page.waitForTimeout(800), page).screenshot({ path: join(process.env.SHOTS, `${name}.png`) });

test('une recapture sans média ni description garde la fiche décrite', async () => {
  const [reel] = REELS;
  const recaptured = { post: reel.post, capture: 'RECAPTURE', screen: reel.screen, handle: reel.handle, caption: reel.caption, ago: 0 };
  mkdirSync(join(home, 'recapture'));
  writeLibrary(join(home, 'recapture'), images, [reel, recaptured]);
  const child = await serve('recapture', PORT + 2);
  const { entries } = await (await fetch(`http://localhost:${PORT + 2}/api/library`)).json();
  child.kill();
  assert.equal(entries.length, 1);
  assert.deepEqual([entries[0].described, entries[0].title, entries[0].has_thumbnail], [true, reel.title, true]);
});

test("un appareil se présente par son modèle et son navigateur", async () => {
  const chrome = (system, mobile) => `Mozilla/5.0 (${system}) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 ${mobile ? 'Mobile ' : ''}Safari/537.36`;
  const cases = [
    [chrome('Linux; Android 16; Pixel 9 Build/BP1A.250; wv', true), 'Chrome sur Pixel 9', 'phone'],
    [chrome('Linux; Android 14; SM-X710', false), 'Chrome sur SM-X710', 'tablet'],
    [chrome('Linux; Android 10; K', true), 'Chrome sur Android', 'phone'],
    ['Mozilla/5.0 (Android 15; Mobile; rv:140.0) Gecko/140.0 Firefox/140.0', 'Firefox sur Android', 'phone'],
    ['Mozilla/5.0 (X11; Linux x86_64; rv:140.0) Gecko/20100101 Firefox/140.0', 'Firefox sur Linux', 'browser'],
    [`${chrome('Windows NT 10.0; Win64; x64', false)} Edg/140.0`, 'Edge sur Windows', 'browser'],
    ['inconnu', 'Navigateur', 'browser'],
  ];
  const mac = 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.5 Safari/605.1.15';
  assert.deepEqual(await describeDevice({ userAgent: mac, maxTouchPoints: 5 }), { name: 'Safari sur iPad', kind: 'tablet' });
  assert.deepEqual(await describeDevice({ userAgent: mac, maxTouchPoints: 0 }), { name: 'Safari sur Mac', kind: 'browser' });
  for (const [userAgent, name, kind] of cases) assert.deepEqual(await describeDevice({ userAgent }), { name, kind });
  // Chrome sur Android ne donne son modèle qu'à qui le demande.
  const userAgentData = { getHighEntropyValues: async () => ({ model: 'Pixel 9' }) };
  assert.equal((await describeDevice({ userAgent: chrome('Linux; Android 10; K', true), userAgentData })).name, 'Chrome sur Pixel 9');
});

test('la durée est lue dans la vidéo quand la plateforme ne la donne pas', async () => {
  const [reel] = REELS;
  mkdirSync(join(home, 'duration'));
  writeLibrary(join(home, 'duration'), images, [{ ...reel, unknown_duration: true }]);
  const child = await serve('duration', PORT + 3);
  const read = async () => (await (await fetch(`http://localhost:${PORT + 3}/api/library`)).json()).entries[0].duration_secs;
  const durations = [await read(), await read()];
  child.kill();
  assert.deepEqual(durations, [2, 2]);
});

test("l'enveloppe chiffrée suit le vecteur de test du relais", async () => {
  const bytes = Uint8Array.from({ length: 32 }, (_, position) => position);
  const nonce = Uint8Array.from({ length: 12 }, (_, position) => 0xa0 + position);
  const key = await webcrypto.subtle.importKey('raw', bytes, 'AES-GCM', false, ['encrypt', 'decrypt']);
  const message = { v: 1, type: 'share', text: 'https://www.instagram.com/reel/EXAMPLE/' };
  const envelope = await seal(key, 'phone-1', 'laptop', 'example-1', message, nonce);
  assert.equal(
    Buffer.from(envelope).toString('hex'),
    '53435231a0a1a2a3a4a5a6a7a8a9aaab9d3a0a0f7ffa2e9d161cf7b62540e2ad18cd2b75b09b6018f97652a445891d75a60634c5800d244a28b26da67a0ee29e357a2b6601bf7751333b6e328b35ddf1f9ecc92a1f87998790df756eca2b7117a7ec741d8b46f6',
  );
  assert.deepEqual(await open(key, 'phone-1', 'laptop', 'example-1', envelope), message);
  await assert.rejects(open(key, 'phone-1', 'laptop', 'example-2', envelope));
});

test('le serveur local ne répond qu’à cet ordinateur', async () => {
  const status = (headers, method = 'GET', path = '/api/library') =>
    new Promise((done, failed) => {
      const sent = request({ host: '127.0.0.1', port: PORT, path, method, headers }, (response) => done((response.resume(), response.statusCode)));
      sent.on('error', failed);
      sent.end(method === 'GET' ? undefined : '{"url":"http://192.168.1.1/"}');
    });
  assert.equal(await status({}), 200);
  assert.equal(await status({ Host: 'exemple.fr' }), 403);
  assert.equal(await status({ Origin: 'https://exemple.fr' }), 403);
  assert.equal(await status({ Origin: 'https://exemple.fr', 'Content-Type': 'application/json' }, 'POST', '/api/sends'), 403);
  assert.equal(await status({ Origin: PC, 'Content-Type': 'text/plain' }, 'POST', '/api/sends'), 415);
  assert.equal(await status({ 'Content-Type': 'application/json' }, 'POST', '/api/sends'), 403);
  assert.equal(await status({ Origin: PC, 'Content-Type': 'application/json' }, 'POST', '/api/sends'), 400);
  assert.equal(await status({}, 'GET', '/api/media/..%2f..%2fjobs/media-0'), 400);
  const { entries } = await (await fetch(`${PC}/api/library`)).json();
  const media = await fetch(`${PC}/api/media/${entries[0].capture_id}/media-0`, { headers: { Range: 'bytes=0-9' } });
  assert.equal(media.status, 206);
  assert.equal((await media.arrayBuffer()).byteLength, 10);
});

test('le Modèle se télécharge tout seul, et l’app dit où il en est', async () => {
  const [bin, data, log] = ['fresh-bin', 'fresh', 'fresh-curl'].map((name) => join(home, name));
  mkdirSync(bin);
  // Un réseau coupé au premier essai, puis un quart du Modèle.
  writeFileSync(join(bin, 'curl'), `#!/bin/sh\necho "$@" >> ${log}\n[ -e ${bin}/network ] || exit 6\ntruncate -s 167189280 "$6"\nexec sleep 3\n`);
  chmodSync(join(bin, 'curl'), 0o755);
  const start = async () => {
    const child = spawn(MNESIE, ['serve', '--port', String(PORT + 7)], { env: { ...env('fresh'), XDG_CONFIG_HOME: join(home, 'fresh-config'), PATH: `${bin}:${process.env.PATH}` }, stdio: ['ignore', 'pipe', 'inherit'] });
    await new Promise((ready) => child.stdout.once('data', ready));
    return child;
  };
  const context = await browser.newContext({ viewport: { width: 1280, height: 800 } });
  let child = await start();
  try {
    const page = await openPage(context, `http://localhost:${PORT + 7}`);
    await page.getByText('Les vidéos attendent leur transcription : le téléchargement a été interrompu').waitFor();
    // Rien n'est bloqué : l'app s'utilise en attendant.
    await page.keyboard.press('a');
    await page.locator('#link').waitFor();
    // Le port doit être libre avant de relancer.
    const stopped = once(child, 'exit');
    child.kill();
    await stopped;
    writeFileSync(join(bin, 'network'), '');
    child = await start();
    await page.goto(`http://localhost:${PORT + 7}/#/bibliotheque`);
    await page.reload();
    await page.getByText('25 % de 669 Mo').waitFor();
    // Le téléchargement est fini par une autre Mnésie.
    writeFileSync(join(data, 'mnesie', 'models', 'ggml-parakeet-tdt-0.6b-v3-q8_0.bin'), '');
    await page.getByText('25 % de 669 Mo').waitFor({ state: 'detached', timeout: 15_000 });
  } finally {
    child.kill();
    await context.close();
  }
});

test('le PC relie un téléphone par un QR code, puis le retire', async (t) => {
  const relay = await startRelay();
  t.after(relay.down);
  const name = 'pairing-pc';
  const config = join(home, `${name}-config`);
  ownModel(config);
  mkdirSync(join(home, name));
  writeLibrary(join(home, name), images);
  const child = spawn(MNESIE, ['serve', '--port', String(PORT + 8)], { env: { ...env(name), XDG_CONFIG_HOME: config }, stdio: ['ignore', 'pipe', 'inherit'] });
  await new Promise((ready) => child.stdout.once('data', ready));
  const context = await browser.newContext({ viewport: { width: 1280, height: 800 }, permissions: ['clipboard-read', 'clipboard-write'] });
  const phone = await browser.newContext({ ...devices['Pixel 7'] });
  const other = await startCodeRelay('un-code-assez-long');
  t.after(other.close);
  try {
    const page = await openPage(context, `http://localhost:${PORT + 8}`);
    await page.getByRole('link', { name: 'Relier un appareil' }).click();
    await page.getByRole('link', { name: 'Voir ou changer le relais' }).click();
    await page.getByText('Relais du projet · pas encore utilisé').waitFor();
    await page.getByRole('button', { name: 'Changer de relais' }).click();
    const verify = page.getByRole('button', { name: 'Vérifier ce relais' });
    await verify.click();
    await page.getByText("Écris l'adresse du relais").waitFor();
    await page.getByLabel('Adresse').fill('http://example.org');
    await verify.click();
    await page.getByText("L'adresse du relais doit commencer par https://.").waitFor();
    await page.getByLabel('Adresse').fill('http://127.0.0.1:9');
    await verify.click();
    await page.getByText("ne répond pas : vérifie l'adresse").waitFor();
    await page.getByLabel('Adresse').fill(relay.origin.replace('localhost', '127.0.0.1'));
    await verify.click();
    await page.getByRole('heading', { name: '127.0.0.1:8431 répond' }).waitFor();
    await page.getByRole('button', { name: 'Changer de relais' }).click();
    await page.getByText('Ton relais · répond').waitFor();
    await page.getByRole('link', { name: 'Appareils', exact: true }).click();
    await page.getByRole('button', { name: 'Afficher le QR code' }).click();
    const code = page.getByAltText("QR code d'appairage");
    await code.waitFor();
    await page.getByText('En attente du scan').waitFor();
    assert.ok(await code.evaluate((image) => image.complete && image.naturalWidth >= 240));
    await page.getByRole('button', { name: 'Copier le lien' }).click();
    const link = await page.evaluate(() => navigator.clipboard.readText());
    // La synchronisation est lancée : les fiches arrivent sans rien faire de plus.
    const mobile = await openPage(phone, link);
    // L'appareil photo d'Android ouvre ce lien : l'app passe d'abord, sans rien relier ici.
    const toApp = await mobile.getByRole('link', { name: "Ouvrir dans l'app" }).getAttribute('href');
    assert.match(toApp, /^intent:\/\/relier\/#Intent;scheme=mnesie;package=dev\.niddam\.mnesie;/);
    assert.equal(decodeURIComponent(/S\.link=([^;]+)/.exec(toApp)[1]), link);
    await mobile.goto(decodeURIComponent(/S\.browser_fallback_url=([^;]+)/.exec(toApp)[1]));
    await mobile.getByText("L'app n'est pas encore sur cet appareil.").waitFor();
    assert.match(await mobile.getByRole('link', { name: "Installer l'app" }).getAttribute('href'), /mnesie\.apk$/);
    await mobile.getByRole('button', { name: 'Continuer dans ce navigateur' }).click();
    await mobile.waitForFunction((count) => document.querySelectorAll('.row').length === count, REELS.length, { timeout: 30_000 });

    await page.getByRole('heading', { name: 'Chrome sur Pixel 7 est relié' }).waitFor({ timeout: 15_000 });
    await shot(page, 'pc-relie');
    await page.getByRole('button', { name: 'Terminé' }).click();
    await page.getByRole('heading', { name: 'Relier un autre appareil' }).waitFor();
    // Le téléphone a dit son nom en s'ouvrant.
    const row = page.locator('.who li').filter({ hasText: 'Chrome sur Pixel 7' });
    await row.getByText("Téléphone · Actif à l'instant").waitFor({ timeout: 15_000 });
    await row.getByText(/^Relié le \d+/).waitFor();
    await page.locator('.who li').first().getByText('Cet appareil, qui garde ta bibliothèque').waitFor();
    await shot(page, 'pc-appareils');
    await row.getByRole('button', { name: 'Renommer Chrome sur Pixel 7' }).click();
    await page.getByLabel("Nom de l'appareil").fill('Mon téléphone');
    await page.keyboard.press('Escape');
    await row.waitFor();
    await row.getByRole('button', { name: 'Renommer Chrome sur Pixel 7' }).click();
    await page.getByLabel("Nom de l'appareil").fill('Mon téléphone');
    await page.keyboard.press('Enter');
    await page.getByRole('button', { name: 'Renommer Mon téléphone' }).waitFor();
    await page.setViewportSize({ width: 390, height: 844 });
    await shot(page, 'pc-etroit-appareils');
    await page.setViewportSize({ width: 1280, height: 800 });

    // Changer avec un appareil relié dit ce qu'il en coûte. Un refus laisse tout en place.
    await page.getByRole('link', { name: 'Relais', exact: true }).click();
    await shot(page, 'pc-relais');
    await page.getByRole('button', { name: 'Changer de relais' }).click();
    await page.getByRole('radio', { name: /Un autre/ }).check();
    await page.getByLabel('Adresse').fill(other.url);
    await page.getByRole('button', { name: 'Vérifier ce relais' }).click();
    await page.getByText("Ce relais demande un code d'inscription").waitFor();
    await shot(page, 'pc-relais-code');
    await page.getByLabel("Code d'inscription").fill('faux');
    await page.getByRole('button', { name: 'Vérifier ce relais' }).click();
    await page.getByText('Ton appareil sera à relier de nouveau').waitFor();
    await shot(page, 'pc-relais-accord');
    await page.setViewportSize({ width: 390, height: 844 });
    await shot(page, 'pc-etroit-relais');
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.getByRole('button', { name: 'Changer de relais' }).click();
    await page.getByText("Ce code d'inscription n'est pas le bon.").waitFor();
    assert.equal(mnesie(name, 'device', 'list').devices.length, 1);
    await page.getByRole('button', { name: 'Annuler' }).click();
    await page.getByRole('link', { name: 'Appareils', exact: true }).click();
    await page.getByRole('button', { name: 'Retirer' }).click();
    assert.equal(mnesie(name, 'device', 'list').devices.length, 1);
    await page.getByRole('button', { name: 'Confirmer le retrait' }).click();
    await page.getByRole('heading', { name: 'Retrouve tes fiches sur tes autres appareils' }).waitFor();
    assert.deepEqual(mnesie(name, 'device', 'list').devices, []);
    assert.deepEqual(page.problems.filter((problem) => !problem.includes('400')), []);
  } finally {
    child.kill();
    await context.close();
    await phone.close();
  }
});

test('Mnésie s’ouvre avec la session, au choix', async () => {
  const name = 'startup';
  const [bin, config] = ['startup-bin', 'startup-config'].map((folder) => join(home, folder));
  const entry = join(config, 'autostart', 'dev.niddam.mnesie.desktop');
  ownModel(config);
  mkdirSync(bin);
  const start = async (port, path) => {
    const child = spawn(MNESIE, ['serve', '--port', String(port)], { env: { ...env(name), HOME: home, XDG_CONFIG_HOME: config, PATH: path }, stdio: ['ignore', 'pipe', 'inherit'] });
    await new Promise((ready) => child.stdout.once('data', ready));
    return child;
  };
  const context = await browser.newContext({ viewport: { width: 1280, height: 800 } });
  // Sans la fenêtre sur ce PC, il n'y a rien à ouvrir.
  const bare = await start(PORT + 9, process.env.PATH);
  writeFileSync(join(bin, 'mnesie-desktop'), '#!/bin/sh\n');
  chmodSync(join(bin, 'mnesie-desktop'), 0o755);
  const child = await start(PORT + 10, `${bin}:${process.env.PATH}`);
  try {
    const without = await openPage(context, `http://localhost:${PORT + 9}/#/parametres`);
    await without.getByRole('button', { name: 'Afficher le QR code' }).waitFor();
    assert.equal(await without.getByRole('switch').count(), 0);

    const page = await openPage(context, `http://localhost:${PORT + 10}`);
    await page.getByRole('link', { name: 'Paramètres' }).click();
    const toggle = page.getByRole('switch', { name: 'Ouvrir Mnésie au démarrage du PC' });
    const turn = async (wanted) => {
      const saved = page.waitForResponse((response) => response.url().endsWith('/api/startup'));
      await toggle.click();
      assert.equal((await saved).status(), 204);
      // Une lecture partie avant le clic peut encore montrer l'état d'avant.
      await page.locator(`[role="switch"][aria-checked="${wanted}"]`).waitFor();
    };
    assert.equal(await toggle.getAttribute('aria-checked'), 'false');
    await turn(true);
    assert.match(readFileSync(entry, 'utf8'), new RegExp(`^Exec="${bin}/mnesie-desktop"$`, 'm'));
    await page.reload();
    await page.locator('[role="switch"][aria-checked="true"]').waitFor();
    // Coupé depuis les réglages du bureau, qui gardent le fichier.
    writeFileSync(entry, `${readFileSync(entry, 'utf8')}Hidden=true\n`);
    await page.reload();
    await page.locator('[role="switch"][aria-checked="false"]').waitFor();
    await turn(true);
    assert.doesNotMatch(readFileSync(entry, 'utf8'), /Hidden/);
    // Une lecture partie avant le clic, et reçue après, ne ramène pas l'ancien état.
    let release;
    const released = new Promise((done) => (release = done));
    const held = new Promise((done) =>
      page.route('**/api/setup', async (route) => {
        const response = await route.fetch();
        done();
        await released;
        await route.fulfill({ response });
      }, { times: 1 }),
    );
    await page.evaluate(() => document.dispatchEvent(new Event('visibilitychange')));
    await held;
    const isSetup = (response) => response.url().endsWith('/api/setup');
    const fresh = page.waitForResponse(isSetup);
    await turn(false);
    await fresh;
    const late = page.waitForResponse(isSetup);
    release();
    await late;
    await page.waitForTimeout(300);
    assert.equal(await toggle.getAttribute('aria-checked'), 'false');
    assert.equal(existsSync(entry), false);
    assert.deepEqual([...page.problems, ...without.problems], []);

    // Un refus se voit, et l'interrupteur revient à sa place.
    rmSync(join(config, 'autostart'), { recursive: true });
    writeFileSync(join(config, 'autostart'), '');
    await toggle.click();
    await page.getByText('Réglage pas enregistré').waitFor();
    assert.equal(await toggle.getAttribute('aria-checked'), 'false');
  } finally {
    bare.kill();
    child.kill();
    await context.close();
  }
});

/** `mnesie mcp`, comme Claude Code le lance pour chaque session. */
const openSession = (name, project) => {
  const child = spawn(MNESIE, ['mcp'], { env: { ...env(name), CLAUDE_PROJECT_DIR: project }, stdio: ['pipe', 'pipe', 'inherit'] });
  const answers = createInterface({ input: child.stdout })[Symbol.asyncIterator]();
  const say = (message) => child.stdin.write(`${JSON.stringify({ jsonrpc: '2.0', ...message })}\n`);
  const ask = async (method, params) => {
    say({ id: 1, method, params });
    return JSON.parse((await answers.next()).value).result;
  };
  return {
    start: async () => {
      await ask('initialize', { protocolVersion: '2025-11-25', capabilities: {}, clientInfo: { name: 'claude-code', title: 'Claude Code', version: '1' } });
      say({ method: 'notifications/initialized' });
    },
    call: (tool, parameters) => ask('tools/call', { name: tool, arguments: parameters }),
    close: async () => {
      child.stdin.end();
      if (child.exitCode === null) await once(child, 'exit');
    },
  };
};

test('le PC : essayer une IA, la brancher, la changer, la débrancher', async () => {
  const [name, config, bin] = ['own-ai', 'own-ai-config', 'own-ai-bin'];
  [name, bin].forEach((folder) => mkdirSync(join(home, folder)));
  ownModel(join(home, config));
  writeLibrary(join(home, name), images);
  // Le faux service refuse toute clé sauf « bonne-cle ». Ollama répond selon le fichier `ollama`.
  const answer = (content) => JSON.stringify({ choices: [{ finish_reason: 'stop', message: { content } }] });
  const script = `#!/bin/sh
for last in "$@"; do :; done
case "$last" in
  */api/tags) [ -e ${join(home, bin)}/ollama ] || exit 7; cat ${join(home, bin)}/ollama; exit ;;
  */api/show) echo '{"capabilities":["completion","vision"]}'; exit ;;
esac
while [ "$1" != --output ]; do shift; done
if grep -q bonne-cle && [ ! -e ${join(home, bin)}/refuse ]; then echo '${answer('{"nombre": 47}')}' > "$2"; else echo '{}' > "$2"; printf 401; exit 22; fi
`;
  writeFileSync(join(home, bin, 'curl'), script, { mode: 0o755 });
  writeFileSync(join(home, bin, 'secret-tool'), '#!/bin/sh\nexit 1\n', { mode: 0o755 });
  const child = spawn(MNESIE, ['serve', '--port', String(PORT + 12)], { env: { ...env(name), XDG_CONFIG_HOME: join(home, config), PATH: `${join(home, bin)}:${process.env.PATH}` }, stdio: ['ignore', 'pipe', 'inherit'] });
  await new Promise((ready) => child.stdout.once('data', ready));
  const context = await browser.newContext({ viewport: { width: 1240, height: 860 } });
  try {
    const page = await openPage(context, `http://localhost:${PORT + 12}`);
    const invitation = page.getByRole('link', { name: /Brancher une IA.*Et retrouver/s });
    await invitation.waitFor();
    await shot(page, 'pc-ia-invitation');
    await page.setViewportSize({ width: 390, height: 844 });
    await shot(page, 'pc-etroit-ia-invitation');
    await page.setViewportSize({ width: 1240, height: 860 });
    await invitation.click();
    await page.getByRole('heading', { name: 'Branche ton IA' }).waitFor();
    await shot(page, 'pc-ia-vide');
    await page.getByRole('button', { name: 'Choisir OpenAI' }).click();
    assert.ok(await page.getByRole('radio', { name: /GPT-6 Luna/ }).isChecked());
    const key = page.getByLabel('Ta clé OpenAI');
    await key.fill('mauvaise');
    await page.getByRole('button', { name: 'Tester' }).click();
    await page.getByText('Clé refusée.').waitFor();
    await page.getByRole('button', { name: 'Brancher quand même' }).waitFor();
    await shot(page, 'pc-ia-refusee');
    // Retoucher la clé efface l'ancien résultat sans quitter le champ.
    await key.click();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type('bonne-cle');
    assert.equal(await key.inputValue(), 'bonne-cle');
    assert.equal(await page.getByText('Clé refusée.').count(), 0);
    await page.keyboard.press('Enter');
    await page.getByText('Ça marche.').waitFor();
    await shot(page, 'pc-ia-essai');
    assert.equal(await page.getByRole('switch', { name: 'Lui confier aussi tes PDF et documents' }).getAttribute('aria-checked'), 'true');
    await page.getByRole('button', { name: 'Brancher', exact: true }).click();
    await page.getByRole('heading', { name: 'Ton IA' }).waitFor();
    await page.getByText('GPT-6 Luna · api.openai.com').waitFor();
    await page.getByText("Ce PC n'a pas de trousseau").waitFor();
    assert.ok(!(await page.content()).includes('bonne-cle'));
    await page.getByText('Leur texte, pas le fichier').waitFor();
    await page.getByRole('switch', { name: 'Envoyer tes PDF et documents' }).click();
    await page.getByText('Restent sur ce PC').waitFor();
    await shot(page, 'pc-ia-branchee');

    // Une fiche déjà là se décrit à la demande. Une clé refusée la met en attente, et le dit.
    writeFileSync(join(home, bin, 'refuse'), '');
    await page.getByRole('heading', { name: /sans description/ }).waitFor();
    await page.getByText(/chez OpenAI, qui te facturera/).waitFor();
    await shot(page, 'pc-ia-sans-description');
    await page.getByRole('button', { name: /^L(es|a) décrire$/ }).click();
    await page.getByText('Ton IA ne répond plus.').waitFor({ timeout: 30_000 });
    await page.getByRole('link', { name: /Bibliothèque/ }).first().click();
    await page.getByRole('link', { name: /Ton IA ne répond plus.*description/s }).waitFor();
    await shot(page, 'pc-ia-bloquee-bibliotheque');
    await page.getByRole('link', { name: /Ton IA ne répond plus/ }).click();
    await page.getByRole('button', { name: 'Essayer de nouveau' }).click();
    await page.getByText('Clé refusée.').waitFor();
    await shot(page, 'pc-ia-bloquee');
    rmSync(join(home, bin, 'refuse'));
    await page.getByRole('button', { name: 'Essayer de nouveau' }).click();
    await page.getByText('Ton IA répond. Les descriptions reprennent.').waitFor();
    await page.getByText('Clé refusée.').waitFor({ state: 'hidden' });

    // Une autre IA ne remplace celle-ci qu'une fois branchée, et n'hérite pas de sa clé.
    await page.getByRole('button', { name: 'Changer' }).click();
    assert.match(await key.getAttribute('placeholder'), /Déjà gardée/);
    await page.getByRole('button', { name: 'Choisir Un autre serveur' }).click();
    await page.getByLabel('Son adresse').fill('http://192.168.1.20:8000/v1');
    await page.getByLabel('Nom du modèle').fill('vision');
    await page.getByText("Cette adresse n'est pas chiffrée").waitFor();
    await shot(page, 'pc-ia-serveur');
    await page.getByRole('button', { name: 'Tester' }).click();
    await page.getByText('Clé refusée.').waitFor();
    await page.getByRole('button', { name: 'Annuler' }).click();
    await page.getByText('GPT-6 Luna · api.openai.com').waitFor();

    await page.getByRole('button', { name: 'Changer' }).click();
    await page.getByRole('button', { name: 'Choisir Ollama' }).click();
    await page.getByText('Ollama ne répond pas sur ce PC').waitFor();
    await shot(page, 'pc-ia-ollama-absent');
    writeFileSync(join(home, bin, 'ollama'), '{"models":[]}');
    await page.getByRole('button', { name: 'Chercher de nouveau' }).click();
    await page.getByText('ollama pull qwen3-vl:8b').waitFor();
    await shot(page, 'pc-ia-ollama-sans-modele');
    writeFileSync(join(home, bin, 'ollama'), '{"models":[{"name":"qwen3-vl:8b"},{"name":"qwen3-vl:235b-cloud"}]}');
    await page.getByRole('button', { name: 'Chercher de nouveau' }).click();
    await page.getByText('tes contenus quittent ce PC').waitFor();
    assert.ok(await page.getByRole('radio', { name: /qwen3-vl:8b/ }).isChecked());
    await shot(page, 'pc-ia-ollama');
    await page.setViewportSize({ width: 390, height: 844 });
    await shot(page, 'pc-etroit-ia');
    await page.setViewportSize({ width: 1240, height: 860 });
    await page.getByRole('button', { name: 'Annuler' }).click();
    await page.getByRole('button', { name: 'Débrancher' }).click();
    await page.getByRole('heading', { name: 'Branche ton IA' }).waitFor();
    await page.getByRole('link', { name: /Bibliothèque/ }).first().click();
    await page.getByRole('button', { name: "Fermer l'invitation" }).click();
    await invitation.waitFor({ state: 'hidden' });
    await page.reload();
    await page.locator('.row').first().waitFor();
    assert.equal(await invitation.count(), 0);
    assert.deepEqual(page.problems, []);
  } finally {
    child.kill();
    await context.close();
  }
});

test('le PC : brancher Claude Code, suivre ses sessions, le débrancher', async () => {
  const [name, bin, own] = ['assistants', 'assistants-bin', 'assistants-home'];
  [name, bin, own].forEach((folder) => mkdirSync(join(home, folder)));
  writeLibrary(join(home, name), images);
  mnesie(name, 'knowledge', 'index', 'rebuild');
  const config = join(home, own, '.claude.json');
  const script = `#!/bin/sh
[ -e "$HOME/broken" ] && { echo "disque plein" >&2; exit 1; }
case "$2" in
  add) echo '{"mcpServers":{"mnesie":{"command":"mnesie","args":["mcp"]}}}' > "$HOME/.claude.json" ;;
  remove) echo '{"mcpServers":{}}' > "$HOME/.claude.json" ;;
esac
`;
  writeFileSync(join(home, bin, 'claude'), script, { mode: 0o755 });
  const child = spawn(MNESIE, ['serve', '--port', String(PORT + 11)], { env: { ...env(name), HOME: join(home, own), PATH: `${join(home, bin)}:/usr/bin:/bin` }, stdio: ['ignore', 'pipe', 'inherit'] });
  await new Promise((ready) => child.stdout.once('data', ready));
  const context = await browser.newContext({ viewport: { width: 1240, height: 860 } });
  const session = openSession(name, '/projets/boutique');
  const empty = openSession(name, '/projets/site-perso');
  try {
    const page = await openPage(context, `http://localhost:${PORT + 11}`);
    await page.getByRole('link', { name: 'Paramètres' }).click();
    const pages = page.getByRole('navigation', { name: 'Pages des paramètres' });
    await pages.getByRole('link', { name: 'Assistants' }).click();
    await page.getByRole('heading', { name: 'Partage ta mémoire avec ton assistant' }).waitFor();
    const row = page.locator('.who li', { hasText: 'Claude Code' });
    assert.match(await row.first().innerText(), /Installé sur ce PC/);
    assert.match(await page.locator('.who li', { hasText: 'Codex' }).first().innerText(), /Pas installé sur ce PC/);
    assert.equal(await page.getByRole('link', { name: 'Sessions' }).count(), 0, 'rien à suivre tant que rien n’est branché');
    await shot(page, 'pc-assistants-vide');

    // Un échec se lit, et le bouton revient.
    writeFileSync(join(home, own, 'broken'), '');
    await page.getByRole('button', { name: 'Connecter', exact: true }).click();
    await page.getByText('disque plein. Essaie avec la commande, plus bas.').waitFor();
    rmSync(join(home, own, 'broken'));
    await page.getByRole('button', { name: 'Connecter', exact: true }).click();
    await page.getByRole('heading', { name: 'Tes assistants' }).waitFor();
    assert.match(readFileSync(config, 'utf8'), /"mnesie"/);
    await page.getByRole('link', { name: 'Voir les sessions' }).click();
    await page.getByText('Retrouve dans Mnésie').waitFor();

    // La session arrive sans rien toucher, avec ce qu'elle cherche, lit et ajoute.
    await session.start();
    await empty.start();
    const { structuredContent: found } = await session.call('search', { query: 'courbe violette' });
    await session.call('get_record', { capture_id: found.results[0].capture_id });
    await session.call('save_note', { title: 'Un seul chiffre, 48 px', text: 'Le chiffre du mois est seul en haut.', theme: 'Dashboard' });
    await page.evaluate(() => document.dispatchEvent(new Event('visibilitychange')));
    const line = page.locator('.session', { hasText: 'boutique' });
    await line.getByText('1 recherche, 1 fiche lue').waitFor();
    assert.match(await line.innerText(), /Claude Code · depuis \d\d:\d\d/);
    assert.match(await page.locator('.session', { hasText: 'site-perso' }).innerText(), /Rien demandé pour l'instant/);
    await line.getByText('1 ajout').click();
    await line.getByText('« courbe violette »').or(line.locator('q', { hasText: 'courbe violette' })).first().waitFor();
    await shot(page, 'pc-sessions');
    // Une mise à jour reçue garde la session dépliée.
    await session.call('search', { query: 'kanban' });
    await page.evaluate(() => document.dispatchEvent(new Event('visibilitychange')));
    await line.getByText('2 recherches, 1 fiche lue').waitFor();
    assert.equal(await line.getAttribute('open'), '');
    await line.getByRole('link', { name: /Un seul chiffre, 48 px/ }).click();
    await page.getByText('Le chiffre du mois est seul en haut.').first().waitFor();

    await session.close();
    await empty.close();
    await page.goto(`http://localhost:${PORT + 11}/#/parametres/assistants`);
    await page.evaluate(() => document.dispatchEvent(new Event('visibilitychange')));
    await page.getByText(/Dernière session : aujourd'hui/).waitFor();
    await shot(page, 'pc-assistants');
    await row.getByRole('button', { name: 'Déconnecter' }).click();
    assert.match(readFileSync(config, 'utf8'), /"mnesie"/, 'un premier appui demande seulement à confirmer');
    // Une session qui s'ouvre entre les deux appuis ne remet pas le premier à zéro.
    const late = openSession(name, '/projets/tard');
    await late.start();
    const received = page.waitForResponse((response) => response.url().endsWith('/api/assistants'));
    await page.evaluate(() => document.dispatchEvent(new Event('visibilitychange')));
    await received;
    await page.waitForTimeout(300);
    await row.getByRole('button', { name: 'Confirmer' }).click();
    await page.getByText('garde l\'accès jusqu\'à sa fermeture').waitFor();
    await late.close();
    await page.getByRole('button', { name: 'Connecter', exact: true }).waitFor();
    assert.doesNotMatch(readFileSync(config, 'utf8'), /"mnesie"/);
    await page.getByRole('link', { name: 'Sessions', exact: true }).click();
    // L'historique reste, sans la session qui n'a rien demandé.
    await page.locator('.session').waitFor();
    assert.equal(await page.locator('.session').count(), 1);

    // Une fenêtre étroite : une liste de pages, puis la page choisie.
    await page.setViewportSize({ width: 390, height: 844 });
    await page.goto(`http://localhost:${PORT + 11}/#/parametres`);
    await shot(page, 'pc-etroit-parametres');
    await pages.getByRole('link', { name: /Assistants/ }).click();
    await page.getByRole('heading', { name: 'Retour Assistants' }).waitFor();
    await page.locator('.session').waitFor();
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth), 390);
    assert.deepEqual(page.problems.filter((problem) => !problem.includes('400')), []);
  } finally {
    await session.close();
    await empty.close();
    child.kill();
    await context.close();
  }
});

test('le téléphone : les réglages, la dictée et les sessions reçues du PC', async (t) => {
  const relay = await startRelay();
  const context = await browser.newContext({ ...devices['Pixel 7'] });
  t.after(async () => {
    await context.close();
    await relay.down();
  });
  const { entries } = await (await fetch(`${PC}/api/library`)).json();
  const page = await openPage(context, await relay.pair('phone-1'));
  await page.getByRole('button', { name: 'Continuer dans ce navigateur' }).click();
  const date = () => new Date().toISOString();
  const seconds = Math.floor(Date.now() / 1000);
  await relay.send('phone-1', { type: 'record', record_id: entries[0].id, updated_at: date(), record: entries[0] });
  await page.locator('.row').first().waitFor();

  await page.getByRole('link', { name: 'Paramètres' }).click();
  const tidy = page.getByRole('switch', { name: 'Nettoyer ma dictée' });
  await tidy.click();
  await page.getByRole('link', { name: /Assistants.*Aucun connecté/s }).click();
  await page.getByText('Ça se branche sur ton PC').waitFor();
  await page.getByRole('link', { name: 'Retour' }).click();
  assert.equal(await tidy.getAttribute('aria-checked'), 'true', 'le choix est retenu');

  const session = { id: 's1', assistant: 'Claude Code', folder: 'boutique', started_at: seconds - 7_200, seen_at: seconds - 7_000, ended_at: null, searches: ['un seul chiffre'], records: [{ entry_id: entries[0].id, action: 'read' }, { entry_id: 'f'.repeat(32), action: 'added' }] };
  const known = [{ id: 'claude', name: 'Claude Code', is_installed: true, is_connected: true }];
  await relay.send('phone-1', { type: 'assistants', known, sessions: [session], updated_at: date() });
  await page.getByText('Claude Code · 1 session en cours').waitFor();
  await shot(page, 'telephone-parametres');
  await page.getByRole('link', { name: /Assistants/ }).click();
  await page.getByText('En ce moment').waitFor();
  assert.equal(await page.getByRole('button', { name: 'Déconnecter' }).count(), 0, 'un téléphone ne branche rien');
  await page.locator('.session summary').click();
  await page.locator('.session a', { hasText: entries[0].title }).waitFor();
  await page.getByText('1 fiche absente de la bibliothèque.').waitFor();
  await shot(page, 'telephone-assistants');
  assert.equal(await page.evaluate(() => document.documentElement.scrollWidth), await page.evaluate(() => innerWidth));
  assert.deepEqual(page.problems, []);
});

test('le téléphone : un PC éteint ne laisse pas une session en cours', async () => {
  const { assistantsFrom } = await import('../phone.js');
  const session = { ended_at: null, seen_at: 42 };
  const read = (ago) => assistantsFrom({ known: [], sessions: [session], updated_at: new Date(Date.now() - ago).toISOString() }).sessions[0].ended_at;
  assert.equal(read(59 * 60_000), null);
  assert.equal(read(61 * 60_000), 42);
});

test('le PC : bibliothèque, recherche, grille, vues, ajout et note', async () => {
  const context = await browser.newContext({ viewport: { width: 1280, height: 800 } });
  const page = await openPage(context, PC);
  await page.getByRole('heading', { name: 'Bibliothèque', exact: true }).waitFor();
  await page.locator('.row').first().waitFor();
  assert.equal(await page.locator('.row').count(), REELS.length);
  await page.locator('.row', { hasText: 'Kanban' }).click();
  await page.locator('.card h2', { hasText: 'Kanban' }).waitFor();
  await page.getByRole('button', { name: 'Tout lire' }).waitFor({ state: 'hidden' });

  await page.locator('#note').fill('Pour le suivi de mes projets');
  await page.getByText('Enregistré').waitFor();
  await page.reload();
  assert.equal(await page.locator('#note').inputValue(), 'Pour le suivi de mes projets');
  // Quitter la page n'attend pas l'enregistrement : la note part quand même.
  await page.locator('#note').fill('Partie aussitôt');
  await page.reload();
  await page.locator('#note').waitFor();
  assert.equal(await page.locator('#note').inputValue(), 'Partie aussitôt');
  await page.getByLabel('Thème').selectOption('Interface');
  await page.locator('.row', { hasText: 'Kanban' }).locator('.tag', { hasText: 'Interface' }).waitFor();

  await page.setViewportSize({ width: 1280, height: 400 });
  await page.goto(`${PC}/#/reel/${await page.locator('.row').last().getAttribute('data-id')}`);
  await page.locator('.card h2', { hasText: 'crêpes' }).waitFor();
  const row = await page.locator('.row[aria-current]').boundingBox();
  assert.ok(row.y > 0 && row.y + row.height <= 400, 'La ligne ouverte est visible');
  await page.setViewportSize({ width: 1280, height: 800 });

  // Une recherche tapée pendant la première lecture se complète toute seule.
  const early = await context.newPage();
  await early.route('**/api/library', async (route) => {
    await new Promise((done) => setTimeout(done, 700));
    await route.continue();
  });
  await early.goto(PC);
  await early.getByText('Lecture de la bibliothèque…').waitFor();
  await early.keyboard.press('Control+k');
  await early.keyboard.type('kanban');
  await early.locator('.found', { hasText: 'Lecture de la bibliothèque…' }).waitFor();
  await early.locator('.option', { hasText: 'Kanban' }).waitFor();
  await early.close();

  // Le champ est prêt dès le raccourci : aucune lettre tapée ensuite n'est perdue.
  const focused = await page.evaluate(() => {
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', ctrlKey: true, bubbles: true }));
    return document.activeElement.id;
  });
  assert.equal(focused, 'seek');
  await page.keyboard.type('le grand chiffre avec la courbe violette');
  assert.match(await page.locator('.option').first().innerText(), /une seule métrique/);
  await page.keyboard.press('Enter');
  await page.locator('.card h2', { hasText: 'une seule métrique' }).waitFor();
  await page.getByRole('button', { name: 'Lire la vidéo' }).click();
  await page.waitForFunction(() => document.querySelector('video')?.currentTime > 0.1);
  await page.keyboard.press('Escape');

  // La fiche affichée reste choisie d'une présentation à l'autre, et d'une vue à l'autre.
  const still = () => page.waitForFunction(() => !document.querySelector('.ghosts') && !document.getAnimations().some(({ effect }) => effect.target?.matches?.('.shell .item, .shell .day')));
  const shown = () => page.evaluate(() => [document.querySelector('.item > [aria-current]')?.dataset.id ?? null, document.querySelector('.card')?.dataset.entry ?? null]);
  const [chosen] = await shown();
  assert.ok(chosen);
  await page.getByRole('button', { name: 'Afficher en grille' }).click();
  await still();
  assert.deepEqual(await shown(), [chosen, chosen]);
  const views = page.locator('.side');
  await views.getByRole('button', { name: 'Dashboards' }).click();
  await still();
  assert.equal(await page.locator('.tiles .tile').count(), 2);
  assert.deepEqual(await shown(), [chosen, chosen]);
  // Les vignettes gardées glissent, les autres s'effacent, même si on change d'avis en route.
  const leaving = await page.evaluate(() => {
    const press = (name) => [...document.querySelectorAll('.side .nav')].find((button) => button.textContent.startsWith(name)).click();
    press('Listes');
    const count = document.querySelectorAll('.ghosts .tile').length;
    press('Interfaces');
    press('Bibliothèque');
    return count;
  });
  assert.equal(leaving, 2);
  await still();
  // La fiche ouverte n'était pas dans la vue : elle s'est refermée avec elle.
  assert.deepEqual(await shown(), [null, null]);
  assert.equal(await page.locator('.tiles .tile').count(), REELS.length);
  assert.equal(await page.getByRole('button', { name: 'Afficher en liste' }).getAttribute('title'), 'Liste ou grille');
  await page.getByRole('button', { name: 'Afficher en liste' }).click();
  await page.locator('.kind', { hasText: 'Images' }).click();
  await still();
  const [first, card] = await shown();
  assert.equal(first, card);
  assert.ok((await page.locator('.row').count()) < REELS.length);
  await page.locator('.kind', { hasText: 'Tout' }).click();
  await still();
  assert.equal(await page.locator('.row').count(), REELS.length);

  // Les actions d'une ligne n'apparaissent qu'au survol ; la fiche les a toutes derrière « ⋯ ».
  const visible = () => page.locator('.item > .quick').evaluateAll((nodes) => nodes.map((node, rank) => (getComputedStyle(node).opacity > 0 ? rank : -1)).filter((rank) => rank >= 0));
  await page.locator('.row').nth(1).click();
  await page.mouse.move(1000, 780);
  await page.waitForTimeout(300);
  assert.deepEqual(await visible(), []);
  await page.locator('.row').nth(2).hover();
  await page.waitForTimeout(300);
  assert.deepEqual(await visible(), [2]);
  await page.locator('.card .doing').getByRole('button', { name: 'Toutes les actions' }).click();
  assert.ok((await page.locator('.actions button').count()) >= 5);
  await page.keyboard.press('Escape');

  // Les puces tiennent sur une ligne : la molette les fait défiler, et celle choisie se montre.
  const wide = page.viewportSize();
  await page.setViewportSize({ width: 390, height: 800 });
  await page.goto(`${PC}/#/bibliotheque`);
  // L'écran large, avec sa rangée de filtres, reste un instant pendant le passage à l'étroit.
  const strip = (state) => page.locator(`.shell:not(.leaving) .strip${state}:has([data-strip="themes"])`);
  const chips = strip('').locator('[data-strip]');
  await strip('.after').waitFor();
  assert.equal(await chips.evaluate((row) => new Set([...row.children].map((chip) => chip.offsetTop)).size), 1);
  await chips.hover();
  await page.mouse.wheel(0, 900);
  await strip('.before:not(.after)').waitFor();
  await chips.getByRole('button', { name: 'Tout', exact: true }).evaluate((chip) => chip.click());
  await strip('.after:not(.before)').waitFor();
  await page.setViewportSize(wide);

  // La fenêtre d'ajout : ce qui avance, ce qui a échoué, et rien d'autre.
  await page.locator('.side').getByRole('button', { name: 'Ajouter un lien' }).click();
  await page.locator('.adding').getByText('Description des images').waitFor();
  await page.locator('.adding').getByText('Post privé ou supprimé.').waitFor();
  assert.equal(await page.evaluate(() => document.activeElement.id), 'link');
  await page.locator('#link').fill('http://192.168.1.1/');
  assert.deepEqual(page.problems, []);
  await page.getByRole('button', { name: 'Ajouter', exact: true }).click();
  await page.getByText("Cette adresse n'est pas publique.").waitFor();
  // Un reel déjà gardé mène à sa fiche, sans rien relancer.
  const { entries: saved } = await (await fetch(`${PC}/api/library`)).json();
  const kept = saved.find(({ url, posts }) => url.includes('instagram.com') && !posts);
  await page.locator('#link').fill(`${kept.url}?igsh=encore`);
  await page.keyboard.press('Enter');
  const again = page.locator('.adding section', { hasText: 'Déjà dans ta bibliothèque' });
  await again.getByText(/^Ajouté le \d+/).waitFor();
  assert.equal(await again.locator('a.sent').getAttribute('href'), `#/reel/${kept.id}`);
  assert.equal(await page.locator('#link').inputValue(), '');
  await shot(page, 'pc-deja-garde');
  await page.locator('#link').fill('exemple.fr/brouillon');
  await page.keyboard.press('Escape');
  await page.locator('.adding').waitFor({ state: 'detached' });
  await page.keyboard.press('a');
  await page.locator('.adding').waitFor();
  assert.match(await page.locator('#link').inputValue(), /brouillon$/);

  // Un échec oublié ne revient pas.
  const failures = page.locator('.adding .bad');
  const before = await failures.count();
  await page.locator('.adding .bad', { hasText: 'Post privé ou supprimé.' }).getByRole('button', { name: 'Oublier cet envoi' }).click();
  await page.waitForFunction((count) => document.querySelectorAll('.adding .bad').length === count, before - 1);
  await page.reload();
  await page.locator('.row').first().waitFor();
  await page.keyboard.press('Control+n');
  await page.locator('.adding').waitFor();
  assert.equal(await failures.count(), before - 1);
  await context.close();
});

// La fenêtre du PC reçoit les fichiers : ici, une page joue son rôle et écrit les copies.
test('la fenêtre du PC : déposer des fichiers', async (t) => {
  mkdirSync(join(home, 'drops'));
  writeLibrary(join(home, 'drops'), images);
  const port = PORT + 4;
  const child = await serve('drops', port);
  const context = await browser.newContext({ viewport: { width: 1280, height: 800 }, locale: 'fr-FR' });
  t.after(async () => {
    await context.close();
    child.kill();
  });
  context.setDefaultTimeout(20_000);
  const TEXTS = { 'Recette.md': '# Pâte à crêpes\n\nDeux œufs et du lait.', 'Faux.pdf': 'pas un PDF', 'Copie.md': '# Pâte à crêpes\n\nDeux œufs et du lait.' };
  let last = [];
  let isFull = false;
  await context.exposeFunction('copyDropped', (ranks) => {
    if (isFull) return null;
    const id = webcrypto.randomUUID();
    ranks.forEach((rank, place) => {
      const directory = join(home, 'drops', 'mnesie', 'drops', id, String(place));
      mkdirSync(directory, { recursive: true });
      writeFileSync(join(directory, last[rank]), TEXTS[last[rank]]);
    });
    return id;
  });
  await context.addInitScript(() => {
    const postMessage = async (ranks) => {
      const id = await globalThis.copyDropped(ranks);
      if (!id) throw new Error("Les fichiers n'ont pas pu être copiés.");
      return id;
    };
    globalThis.webkit = { messageHandlers: { files: { postMessage } } };
  });
  const page = await openPage(context, `http://localhost:${port}`);
  await page.locator('.row').first().waitFor();
  const tell = (step, files = []) => page.evaluate((detail) => dispatchEvent(new CustomEvent('mnesie-files', { detail })), { step, files });
  const drop = async (files) => {
    last = files.map(({ name }) => name);
    await tell('drop', files);
  };
  const veil = page.locator('.veil');
  const group = (name) => page.locator('.adding section', { has: page.getByRole('heading', { name, exact: true }) });

  // Le voile annonce ce qui sera ajouté, et part avec les fichiers.
  await tell('over', [{ name: 'Recette.md' }, { name: 'photo.heic' }]);
  await veil.getByText('Ajouter 1 fichier').waitFor();
  await veil.getByText("1 autre ne sera pas ajouté").waitFor();
  await tell('leave');
  await veil.waitFor({ state: 'detached' });
  assert.equal(await page.locator('.adding').count(), 0);
  await tell('over', [{ name: '<b>photo</b>.heic' }]);
  await veil.getByText('Mnésie ne lit pas ce fichier').waitFor();
  assert.ok(await veil.evaluate((node) => node.classList.contains('refused')));

  // Refusés par la page, refusé par le service, ajouté : chacun a sa ligne.
  await drop([{ name: 'photo.heic', size: 9 }, { name: 'Recette.md', size: 40 }, { name: 'Notes', size: 4096, isFolder: true }, { name: 'Faux.pdf', size: 3 }]);
  await veil.waitFor({ state: 'detached' });
  await group('Pas ajoutés').getByText('photo.heic').waitFor();
  await group('Pas ajoutés').getByText("Ce dossier ne s'ajoute pas.").waitFor();
  await group('Pas ajoutés').getByText('Faux.pdf').waitFor();
  await group('Ajoutés').locator('a').waitFor();
  assert.equal(await group('Pas ajoutés').locator('li').count(), 3);
  assert.equal(await page.locator('.adding li').count(), 4);
  await group('Pas ajoutés').locator('li', { hasText: 'photo.heic' }).getByRole('button', { name: 'Oublier cet envoi' }).click();
  await page.waitForFunction(() => document.querySelectorAll('.adding .bad').length === 2);

  // Fermer la fenêtre montre la fiche arrivée pendant qu'elle était ouverte.
  await page.keyboard.press('Escape');
  await page.locator('.row', { hasText: 'Recette' }).waitFor({ timeout: 2_000 });

  // Le même contenu, sous un autre nom, mène à la fiche qu'il a déjà.
  await drop([{ name: 'Copie.md', size: 40 }]);
  await group('Déjà dans ta bibliothèque').getByText(/^Ajouté le/).waitFor();
  await group('Déjà dans ta bibliothèque').locator('a').click();
  await page.locator('.adding').waitFor({ state: 'detached' });
  await page.locator('.card').getByText('Pâte à crêpes').first().waitFor();

  // Une copie impossible se dit, et rien n'est annoncé ajouté.
  isFull = true;
  await drop([{ name: 'Recette.md', size: 40 }]);
  await group('Pas ajoutés').getByText("Les fichiers n'ont pas pu être copiés.").waitFor();
  assert.equal(await page.locator('.adding li').count(), 1);
  assert.deepEqual(page.problems, []);
});

// Un PC avec son presse-papiers, et de quoi le lire.
const openPc = async (address = PC) => {
  const context = await browser.newContext({ viewport: { width: 1280, height: 800 } });
  context.setDefaultTimeout(10_000);
  await context.grantPermissions(['clipboard-read', 'clipboard-write'], { origin: PC });
  const page = await openPage(context, address);
  const press = async (...keys) => {
    for (const key of keys) await page.keyboard.press(key);
  };
  const said = (text) => page.locator('.toast', { hasText: text }).waitFor();
  const copied = () => page.evaluate(() => navigator.clipboard.readText());
  const hasImage = () => page.evaluate(async () => (await navigator.clipboard.read())[0].types.includes('image/png'));
  return { context, page, press, said, copied, hasImage };
};

test('une page gardée se relit, et garde sa version d’avant', async (t) => {
  const [bin, text, proof] = ['living-bin', 'living-text', 'living.png'].map((name) => join(home, name));
  mkdirSync(bin);
  const drawing = await browser.newPage();
  await drawing.setContent('<h1>Tarifs d’Atelier Nord</h1><p>Le forfait Studio</p>');
  await drawing.screenshot({ path: proof });
  await drawing.close();
  writeFileSync(
    join(bin, 'mnesie-page-renderer'),
    `#!/bin/sh
set -eu
while [ "$#" -gt 0 ]; do case "$1" in --url) url="$2"; shift 2 ;; --output-dir) out="$2"; shift 2 ;; *) shift ;; esac; done
cp ${text} "$out/extractions/page.md"
echo "<main>$$</main>" > "$out/proofs/dom.html"
cp ${proof} "$out/proofs/screenshot.png"
echo '[]' > "$out/discoveries.json"
printf '{"initial_url":"%s","final_url":"%s","browser":"firefox"}' "$url" "$url" > "$out/provenance.json"
`,
    { mode: 0o755 },
  );
  const write = (price) => writeFileSync(text, `# Tarifs d’Atelier Nord\n\nLe forfait Studio coûte ${price} euros par mois, avec trois projets et un espace partagé.\n`);
  write(10);
  const child = spawn(MNESIE, ['serve', '--port', String(PORT + 11)], { env: { ...env('living'), PATH: `${bin}:${process.env.PATH}` }, stdio: ['ignore', 'pipe', 'inherit'] });
  await new Promise((ready) => child.stdout.once('data', ready));
  const context = await browser.newContext({ viewport: { width: 1280, height: 800 } });
  context.setDefaultTimeout(15_000);
  const url = 'https://93.184.216.34/tarifs';
  let phone;
  try {
    const origin = `http://localhost:${PORT + 11}`;
    const page = await openPage(context, origin);
    const add = async () => {
      await page.getByRole('button', { name: 'Ajouter un lien' }).first().click();
      await page.locator('#link').fill(url);
      await page.keyboard.press('Enter');
    };
    await add();
    await page.locator('.adding a.sent', { hasText: 'Atelier Nord' }).waitFor();
    await page.keyboard.press('Escape');

    // Renvoyée, la page se relit depuis la fenêtre d'ajout. Elle n'a pas changé.
    await add();
    const row = page.locator('.adding li', { hasText: 'Ajouté le' });
    await row.getByText("l'ancienne version reste dans la fiche").waitFor();
    await shot(page, 'pc-proposer-relire');
    await row.getByRole('button', { name: 'Relire la page' }).click();
    await row.getByText("le texte n'a pas changé").waitFor();
    await row.locator('a.sent').click();
    const versions = page.locator('.card .versions');
    await versions.getByText("le texte n'a pas changé").waitFor();
    assert.equal(await versions.locator('details').count(), 0);

    write(15);
    await versions.getByRole('button', { name: 'Relire la page' }).click();
    await versions.getByText('le texte avait changé').waitFor();
    await page.locator('.card').getByText('coûte 15 euros').first().waitFor();
    // L'heure distingue deux versions du même jour.
    assert.match(await versions.locator('summary').innerText(), /^Version d'avant, lue le \d+ \S+ à \d+:\d+$/);
    await versions.locator('summary').click();
    await versions.getByText('coûte 10 euros').waitFor();
    await shot(page, 'pc-versions');
    await versions.locator('summary').click();

    rmSync(text);
    await versions.getByRole('button', { name: 'Relire la page' }).click();
    await versions.getByText(/^Pas relue : .* Ta fiche n'a pas changé\.$/).waitFor();
    await versions.getByRole('button', { name: 'Réessayer' }).waitFor();
    assert.equal(await page.getByText('à revoir').count(), 0);
    assert.deepEqual(page.problems, []);

    // Sur le téléphone, la relecture se demande dès le partage.
    const [entry] = (await (await fetch(`${origin}/api/library`)).json()).entries;
    const relay = await startRelay();
    t.after(relay.down);
    phone = await browser.newContext(devices['Pixel 7']);
    phone.setDefaultTimeout(10_000);
    const mobile = await openPage(phone, await relay.pair('phone-1'));
    await mobile.getByRole('button', { name: 'Continuer dans ce navigateur' }).click();
    const date = () => new Date().toISOString();
    await relay.send('phone-1', { type: 'record', record_id: entry.id, updated_at: date(), record: entry });
    await mobile.locator('.row').waitFor();
    await mobile.evaluate(() => navigator.serviceWorker.ready);
    await shareFromAndroid(mobile, url);
    await mobile.getByRole('heading', { name: /^Déjà gardé le/ }).waitFor();
    await shot(mobile, 'telephone-proposer-relire');
    await mobile.getByRole('button', { name: 'Relire la page' }).click();
    await mobile.getByText(/La relecture (attend ton PC|partira)/).waitFor();
    assert.equal((await relay.next()).type, 'share');
    const reread = await relay.next();
    assert.deepEqual([reread.type, reread.record_id], ['reread', entry.id]);
    await mobile.getByRole('button', { name: 'Terminé' }).click();
    await mobile.goto(`${relay.origin}/#/reel/${entry.id}`);
    const status = { type: 'share_status', share_id: reread.id, is_reread: true, record_id: entry.id, url };
    const block = mobile.locator('.card .versions');
    await relay.send('phone-1', { ...status, state: 'failed', error: "Cette page n'existe pas ou plus (404).", sent_at: entry.captured_at + 60, updated_at: date() });
    await block.getByText("Pas relue : Cette page n'existe pas ou plus (404). Ta fiche n'a pas changé.").waitFor();
    await relay.send('phone-1', { ...status, state: 'done', capture_id: entry.capture_id, sent_at: entry.captured_at + 60, updated_at: date() });
    await block.getByText("le texte n'a pas changé").waitFor();
    await block.locator('summary').click();
    await block.getByText('coûte 10 euros').waitFor();
    await block.scrollIntoViewIfNeeded();
    await shot(mobile, 'telephone-versions');
    assert.equal(await mobile.evaluate(() => document.documentElement.scrollWidth), await mobile.evaluate(() => innerWidth));
    assert.deepEqual(mobile.problems, []);
  } finally {
    child.kill();
    await context.close();
    await phone?.close();
  }
});

test('le PC au clavier : choisir une fiche, la copier, en copier plusieurs', async () => {
  const { context, page, press, said, copied, hasImage } = await openPc();
  const title = (rank) => page.locator('.row strong').nth(rank).innerText();
  await page.locator('.row').first().waitFor();
  await press('ArrowDown', 'ArrowDown');
  await page.locator('.card h2', { hasText: await title(2) }).waitFor();
  assert.equal(await page.locator('.row[aria-current]').count(), 1);

  await press('c');
  await said('Fiche copiée avec');
  const text = await copied();
  assert.ok(text.startsWith(`# ${await title(2)}`));
  assert.match(text, /https:\/\/www\.instagram\.com\//);
  await press('l');
  await said('Lien copié');
  assert.match(await copied(), /^https:\/\/www\.instagram\.com\/\S+$/);
  await press('i');
  await said('Image copiée');
  assert.ok(await hasImage());

  // Dans la note, une lettre reste une lettre.
  await press('n');
  await page.keyboard.type('cil');
  assert.equal(await page.locator('#note').inputValue(), 'cil');
  await press('Escape');

  await press('x', 'ArrowDown', 'x');
  await page.locator('.many', { hasText: '2 fiches' }).waitFor();
  await press('c');
  await said('2 fiches copiées avec');
  assert.equal((await copied()).match(/^# /gm).length, 2);
  await press('l');
  await said('2 liens copiés');
  assert.equal((await copied()).split('\n').length, 2);
  await press('Escape');
  await page.locator('.many').waitFor({ state: 'detached' });
  assert.equal(await page.locator('.picked').count(), 0);

  // Le clic droit montre les mêmes actions, avec leurs touches.
  await page.locator('.row').nth(3).click({ button: 'right' });
  assert.deepEqual(await page.locator('.actions button').evaluateAll((items) => items.map(({ dataset }) => dataset.key)), ['C', 'J', 'I', 'L', 'O', 'N', 'X', undefined]);
  await press('l');
  await page.locator('.actions').waitFor({ state: 'detached' });
  await said('Lien copié');

  // Dans la grille, Échap referme la fiche et revient sur la même vignette.
  await page.goto(`${PC}/#/bibliotheque`);
  await page.getByRole('button', { name: 'Afficher en grille' }).click();
  const shut = page.getByRole('link', { name: 'Fermer la fiche' });
  await shut.waitFor();
  const opened = await page.locator('.card').getAttribute('data-entry');
  await press('Escape');
  await page.waitForURL('**/#/bibliotheque');
  await shut.waitFor({ state: 'detached' });
  assert.equal(await page.evaluate(() => document.activeElement.dataset.id), opened);
  await page.waitForFunction(() => !document.getAnimations().length);
  await press('ArrowRight', 'ArrowRight', 'Enter');
  await page.waitForURL('**/#/reel/*');
  await shut.waitFor();

  assert.deepEqual(page.problems, []);
  await context.close();
});

test('le PC : le haut de la fiche est le même en liste et en grille', async (t) => {
  const [reel] = REELS;
  const titles = ['Kanban', 'Liste de films à fin surprise et rebondissements', 'Trouver ses dix premiers clients sans publicité, sans page de vente et sans passer ses soirées à écrire des messages'];
  mkdirSync(join(home, 'titles'));
  writeLibrary(join(home, 'titles'), images, titles.map((title, rank) => ({ ...reel, post: `TITRE${rank}`, title })));
  const child = await serve('titles', PORT + 12);
  t.after(() => child.kill());
  const { context, page } = await openPc(`http://localhost:${PORT + 12}`);
  const top = async () => {
    await page.locator('.card .pack:not(.waiting)').waitFor();
    await page.waitForFunction(() => !document.getAnimations().length);
    return page.locator('.card').evaluate((card) => [...card.querySelectorAll('.cover, .lead h2, .lead .pill, .doing > :is(.pill, .round, .pack)')].map((node) => {
      const { x, y, width, height } = node.getBoundingClientRect();
      return [x, y, width, height].map(Math.round);
    }));
  };
  const shut = page.getByRole('link', { name: 'Fermer la fiche' });
  for (const width of [840, 1000, 1280, 1700]) {
    await page.setViewportSize({ width, height: 800 });
    for (const title of titles) {
      await page.locator('.row', { hasText: title }).click({ position: { x: 30, y: 20 } });
      await page.locator('.card h2', { hasText: title }).waitFor();
      assert.equal(await shut.count(), 0);
      const inList = await top();
      await page.getByRole('button', { name: 'Afficher en grille' }).click();
      await shut.waitFor();
      assert.deepEqual(await top(), inList, `${title} à ${width} px`);
      await page.getByRole('button', { name: 'Afficher en liste' }).click();
    }
  }

  await page.getByRole('button', { name: 'Afficher en grille' }).click();
  await shut.click();
  await page.locator('.card').waitFor({ state: 'detached' });
  assert.equal(await shut.count(), 0);
  assert.deepEqual(page.problems, []);
  await context.close();
});

test('le PC : choisir les images que Claude reçoit avec la fiche', async () => {
  const context = await browser.newContext({ viewport: { width: 1440, height: 900 }, permissions: ['clipboard-read', 'clipboard-write'] });
  const page = await openPage(context, PC);
  const pack = page.locator('.pack');
  const pasted = async () => (await page.evaluate(() => navigator.clipboard.readText())).split('\n').filter((line) => line.startsWith('@'));
  // La même image deux fois dans la vidéo n'est proposée qu'une fois.
  await page.locator('.shot').nth(5).waitFor({ state: 'attached' });
  assert.equal(await page.locator('.shot').count(), 6);
  assert.match(await pack.textContent(), /4 images/);

  await page.keyboard.press('c');
  await page.locator('.toast', { hasText: 'Fiche copiée avec 4 images' }).waitFor();
  const paths = await pasted();
  assert.equal(paths.length, 4);
  for (const path of paths) assert.ok(existsSync(path.slice(1)), path);

  await pack.click();
  await page.getByText('Claude verra ces 4 images').waitFor();
  await page.locator('.shot[aria-pressed="false"]').first().click();
  await page.getByText('Claude verra ces 5 images').waitFor();
  await page.keyboard.press('Escape');
  assert.equal(await pack.getAttribute('aria-expanded'), 'false');

  await page.keyboard.press('j');
  for (let left = 5; left > 0; left -= 1) await page.locator('.shot[aria-pressed="true"]').first().press('Enter');
  await page.getByText('Claude ne verra aucune image').waitFor();
  await page.keyboard.press('c');
  await page.locator('.toast', { hasText: 'Fiche copiée pour Claude' }).waitFor();
  assert.deepEqual(await pasted(), []);
  // La copie referme la bulle, et la fiche garde le choix.
  await page.locator('.pack[aria-expanded="false"]').waitFor();
  assert.match(await pack.textContent(), /Sans image/);
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('ArrowUp');
  await page.keyboard.press('ArrowUp');
  await page.getByText('Sans image').waitFor();
  assert.deepEqual(page.problems, []);
  await context.close();
});

test('la musique de fond et les paroles mal lues ne passent pas pour la voix', () => {
  const heard = (words, more) => noise({ transcript: 'mot '.repeat(words), transcript_uncertain: false, duration_secs: 20, ...more })?.[0];
  assert.equal(heard(40, { voice: 'song' }), 'Musique de fond');
  assert.equal(heard(40, { voice: 'speech' }), undefined);
  assert.equal(heard(12, { transcript_uncertain: true }), 'Transcription douteuse');
  assert.equal(heard(40, { transcript_uncertain: true }), undefined);
  assert.equal(heard(12), undefined);
  assert.equal(noise({ transcript: null, voice: 'song' }), null);
});

test('le PC : la partie détaillée se lit, se copie et se demande', async () => {
  const context = await browser.newContext({ viewport: { width: 1440, height: 900 }, permissions: ['clipboard-read', 'clipboard-write'] });
  const { entries } = await (await fetch(`${PC}/api/library`)).json();
  const page = await openPage(context, `${PC}/#/reel/${entries.find((entry) => entry.detail).id}`);
  const detail = page.locator('.card .detailed');
  await detail.getByText('gap: 12px').waitFor();
  await detail.locator('summary').click();
  await detail.getByText('312 | 4,8 % | 27 j').waitFor();
  await page.waitForFunction(() => [...document.querySelectorAll('.detailed .rules > li:first-child .shown img')].every((image) => image.naturalWidth > 0));

  await page.keyboard.press('c');
  await page.locator('.toast', { hasText: 'Fiche copiée' }).waitFor();
  const copied = await page.evaluate(() => navigator.clipboard.readText());
  assert.match(copied, /^- Le même écart sépare toutes les tuiles\. \(valeurs : `gap: 12px` ; dit ou en légende\)$/m);
  assert.match(copied, /^> 312 \| 4,8 % \| 27 j$/m);

  // Le texte lu à l'écran est replié, et dit qu'il peut être faux.
  await page.locator('.row', { hasText: 'État vide' }).click();
  const screen = page.locator('.card .read');
  await screen.getByText('Rien ici encore').waitFor({ state: 'hidden' });
  await screen.locator('summary', { hasText: "Texte à l'écran" }).click();
  await screen.getByText('Rien ici encore').waitFor();
  await screen.getByText('Lecture automatique, souvent fausse.').waitFor();

  // Des paroles sans rapport restent consultables, mais repliées et hors de la copie.
  await page.locator('.row', { hasText: 'La pâte à crêpes' }).click();
  await page.locator('.card').getByText('Pas encore décrit. Brancher une IA').waitFor();
  await screen.getByText('Не матеріал').waitFor({ state: 'hidden' });
  await screen.locator('summary', { hasText: 'Transcription illisible' }).click();
  await screen.getByText('Не матеріал').waitFor();
  await page.keyboard.press('c');
  await page.waitForFunction(async () => /crêpes/.test(await navigator.clipboard.readText()));
  assert.doesNotMatch(await page.evaluate(() => navigator.clipboard.readText()), /матеріал/);

  // Le Modèle distant n'est pas configuré ici : le refus se lit, et le bouton reste.
  await page.locator('.row').first().click();
  await detail.getByRole('button', { name: 'Détailler' }).click();
  await detail.getByText(/^Pas demandé/).waitFor();
  assert.ok(await detail.getByRole('button', { name: 'Détailler' }).isEnabled());
  assert.deepEqual(page.problems.filter((problem) => !problem.includes('/api/details/')), []);
  await context.close();
});

test('la recherche du PC : par-dessus l’écran, ou seule dans sa fenêtre', async () => {
  const { context, page, press, said, copied, hasImage } = await openPc();
  await page.locator('.row').first().waitFor();
  await press('Control+k');
  await page.locator('.over .option').first().waitFor();
  await page.keyboard.type('courbe violette');
  const first = page.locator('.option').first();
  // Chaque résultat dit où il a été trouvé, avec les mots en évidence.
  await first.locator('i', { hasText: "À l'écran" }).waitFor();
  assert.deepEqual((await first.locator('mark').allInnerTexts()).map((word) => word.toLowerCase()), ['courbe', 'violette']);
  await press('Control+c');
  await said('Fiche copiée avec 4 images');
  assert.match(await copied(), /^# Dashboard SaaS : une seule métrique/);
  await press('Control+i');
  await said('Image copiée');
  assert.ok(await hasImage());

  await press('Control+k');
  await page.locator('.actions').waitFor();
  await press('Escape');
  assert.equal(await page.locator('.over').count(), 1);
  assert.equal(await page.evaluate(() => document.activeElement.id), 'seek');
  await press('Escape');
  await page.locator('.over').waitFor({ state: 'detached' });

  // La recherche d'avant revient, prête à être remplacée ; copier vise quand même la fiche.
  await press('Control+k');
  assert.equal(await page.locator('#seek').inputValue(), 'courbe violette');
  await press('Control+l');
  await said('Lien copié');
  await page.keyboard.type('kanban');
  assert.equal(await page.locator('#seek').inputValue(), 'kanban');
  await press('Enter');
  await page.locator('.card h2', { hasText: 'Kanban' }).waitFor();
  assert.deepEqual(page.problems, []);

  // Seule, elle demande à la fenêtre du bureau d'ouvrir une fiche ou de s'effacer.
  const alone = await context.newPage();
  await alone.addInitScript(() => {
    window.asked = [];
    window.webkit = { messageHandlers: { mnesie: { postMessage: (address) => window.asked.push(address) } } };
  });
  await alone.goto(`${PC}/#/recherche-rapide`);
  await alone.locator('.option').first().waitFor();
  await alone.keyboard.type('kanban');
  await alone.keyboard.press('Control+c');
  await alone.waitForFunction(() => window.asked.length === 1);
  await alone.keyboard.press('Enter');
  await alone.waitForFunction(() => window.asked.length === 2);
  const asked = await alone.evaluate(() => window.asked);
  assert.equal(asked[0], '');
  assert.match(asked[1], /^#\/reel\//);
  await context.close();
});

// De vrais touchers : Chromium y applique `touch-action` et ses propres défilements.
const fingerOn = async (page) => {
  const session = await page.context().newCDPSession(page);
  const send = (type, touchPoints) => session.send('Input.dispatchTouchEvent', { type, touchPoints });
  const finger = {
    down: (x, y) => send('touchStart', [{ x, y }]),
    move: async ([fromX, fromY], [x, y], steps = 12) => {
      for (let step = 1; step <= steps; step += 1) {
        await send('touchMove', [{ x: fromX + ((x - fromX) * step) / steps, y: fromY + ((y - fromY) * step) / steps }]);
        await page.waitForTimeout(12);
      }
    },
    up: () => send('touchEnd', []),
    cancel: () => send('touchCancel', []),
    swipe: async (from, to, steps) => {
      await finger.down(...from);
      await finger.move(from, to, steps);
      await finger.up();
    },
  };
  return finger;
};

test('le téléphone : un écran, la recherche et l’ajout sous le pouce', async () => {
  const context = await browser.newContext(devices['Pixel 7']);
  context.setDefaultTimeout(10_000);
  try {
    const page = await openPage(context, `${PC}/#/bibliotheque`);
    await page.locator('.row').first().waitFor();
    const still = () => page.waitForFunction(() => document.body.children.length === 1 && !document.querySelector('.leaving, .arriving') && !document.getAnimations().length);
    const box = (selector) => page.locator(selector).last().boundingBox();
    const hash = () => page.evaluate(() => location.hash);
    const { width } = page.viewportSize();

    // Le champ de recherche s'ouvre là où on l'a touché.
    const closed = await box('.dock .find');
    await page.locator('.dock .find').tap();
    await still();
    const open = await box('.finding .ask');
    assert.ok(Math.abs(open.y - closed.y) < 2 && Math.abs(open.x - closed.x) < 2, `Le champ n'a pas bougé (${JSON.stringify([closed, open])})`);
    assert.equal(await page.evaluate(() => document.activeElement.id), 'query');
    await page.keyboard.type('courbe violette');
    await page.locator('.result').first().tap();
    await page.locator('.detail .card h2', { hasText: 'une seule métrique' }).waitFor();
    await still();
    await page.goBack();
    await still();
    assert.equal(await hash(), '#/recherche');
    assert.equal(await page.locator('#query').inputValue(), 'courbe violette');
    await page.getByRole('link', { name: 'Fermer' }).tap();
    await still();
    assert.equal(await hash(), '#/bibliotheque');

    // Le + devient une feuille, que le geste retour referme.
    const plus = page.locator('.dock .plus');
    await plus.tap();
    await page.locator('.adding').waitFor();
    assert.equal(await page.evaluate(() => document.activeElement.id), 'link');
    await page.goBack();
    await page.locator('.adding').waitFor({ state: 'detached' });
    await still();
    assert.equal(await hash(), '#/bibliotheque');
    assert.ok(await plus.isVisible());
    // Le bandeau montre les envois sans appeler le clavier. Un toucher à côté referme.
    await page.locator('.banner', { hasText: /envoi|cours|revoir/i }).tap();
    await page.locator('.adding .sent').first().waitFor();
    assert.notEqual(await page.evaluate(() => document.activeElement.id), 'link');
    await page.touchscreen.tap(width / 2, 30);
    await page.locator('.adding').waitFor({ state: 'detached' });

    // Le menu coche le filtre choisi, et lui seul. Le toucher de nouveau le retire.
    const filters = page.locator('.menu > summary');
    const checked = () => page.locator('.menu .nav').evaluateAll((nodes) => nodes.filter((node) => getComputedStyle(node.querySelector('.icon')).visibility === 'visible').map((node) => node.textContent));
    await filters.tap();
    assert.deepEqual(await checked(), ['Tout']);
    const names = (await page.locator('.menu .nav').allInnerTexts()).filter((name) => name !== 'Tout');
    assert.ok(names.length > 2);
    for (const name of names) {
      await page.locator('.menu').getByRole('button', { name, exact: true }).tap();
      await still();
      await filters.tap();
      assert.deepEqual(await checked(), [name]);
    }
    await page.locator('.menu').getByRole('button', { name: names.at(-1), exact: true }).tap();
    await still();
    await filters.tap();
    assert.deepEqual(await checked(), ['Tout']);
    await filters.tap();

    // Les vues et la liste défilent au doigt, sans changer de page.
    await page.setViewportSize({ width: 340, height: 500 });
    const finger = await fingerOn(page);
    const { y, height } = await box('[data-strip="themes"]');
    await finger.swipe([280, y + height / 2], [60, y + height / 2]);
    await page.waitForFunction(() => document.querySelector('[data-strip="themes"]').scrollLeft > 20);
    await finger.swipe([170, 380], [180, 200]);
    await page.waitForFunction(() => document.querySelector('[data-scroll="list"]').scrollTop > 50);
    assert.equal(await hash(), '#/bibliotheque');
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth), 340);
    assert.deepEqual(page.problems, []);

    // Sans animations, tout s'ouvre quand même. Un toucher pendant l'élan ne ferait que l'arrêter.
    await page.waitForTimeout(600);
    await page.emulateMedia({ reducedMotion: 'reduce' });
    await page.locator('.dock .find').tap();
    await page.locator('.finding').waitFor();
    await page.goBack();
    await page.locator('.dock .plus').tap();
    await page.locator('.adding').waitFor();
  } finally {
    await context.close();
  }
});

// Une vidéo du QR code, dessiné par `qrencode`, pour la fausse caméra de Chromium.
const filmQrCode = async (link, video) => {
  const picture = join(home, 'qr.png');
  execFileSync('qrencode', ['-s', '6', '-m', '6', '-o', picture, link]);
  execFileSync('ffmpeg', ['-v', 'error', '-y', '-loop', '1', '-i', picture, '-vf', 'pad=1280:720:(ow-iw)/2:(oh-ih)/2:gray,format=yuvj420p', '-t', '1', '-r', '10', video]);
};

const shareFromAndroid = (page, text) =>
  page.evaluate((value) => {
    const form = Object.assign(document.createElement('form'), { method: 'post', action: '/partage', enctype: 'multipart/form-data' });
    form.append(Object.assign(document.createElement('input'), { name: 'text', value }));
    document.body.append(form);
    form.submit();
  }, text);

// Un PC qui a gardé un profil, dont l'un des derniers posts.
const serveProfile = async (name, port) => {
  mkdirSync(join(home, name));
  writeLibrary(join(home, name), images);
  writeProfile(join(home, name), images);
  const child = await serve(name, port);
  const origin = `http://localhost:${port}`;
  const { entries } = await (await fetch(`${origin}/api/library`)).json();
  return { child, origin, entries, profile: entries.find(({ posts }) => posts) };
};

test('le PC : un profil montre ses derniers posts, à garder un par un', async (t) => {
  const { child, origin, profile } = await serveProfile('profile', PORT + 5);
  t.after(() => child.kill());
  const context = await browser.newContext({ viewport: { width: 1280, height: 800 } });
  context.setDefaultTimeout(10_000);
  t.after(() => context.close());
  const page = await openPage(context, origin);
  await page.locator('.kind', { hasText: 'Profils' }).click();
  await page.waitForFunction(() => document.querySelectorAll('.row').length === 1);
  await page.locator('.row', { hasText: PROFILE.title }).click();
  await page.locator('.card h2', { hasText: PROFILE.title }).waitFor();
  const posts = page.locator('.posts li');
  assert.equal(await posts.count(), PROFILE.posts.length);
  await page.waitForFunction(() => [...document.querySelectorAll('.posts img')].every((image) => image.naturalWidth > 0));
  assert.match(await posts.nth(1).innerText(), /Une carte, un chiffre/);
  assert.match(await posts.nth(2).innerText(), /Photo sans légende/);
  // Garder envoie ce post seul. La capture n'est pas le sujet de ce test.
  const sent = [];
  await page.route('**/api/sends', async (route) => {
    if (route.request().method() !== 'POST') return route.continue();
    sent.push(route.request().postDataJSON());
    await route.fulfill({ json: {} });
  });
  await posts.nth(1).getByRole('button', { name: 'Garder' }).click();
  await page.locator('.toast', { hasText: 'Post envoyé' }).waitFor();
  assert.deepEqual(sent.map((body) => Object.values(body)), [['https://www.instagram.com/p/NEUF1/']]);
  assert.deepEqual(page.problems, []);

  // Le post déjà gardé mène à sa fiche, et sa fiche au profil.
  await posts.first().getByRole('link', { name: 'Gardé' }).click();
  await page.locator('.card h2', { hasText: REELS.find(({ post }) => post === 'DEMO6').title }).waitFor();
  assert.equal(profile.kind, 'reel');
});

/** Un appel d'outil, comme le ferait Claude Code. */
const callTool = (name, tool, args) =>
  new Promise((done, failed) => {
    const child = spawn(MNESIE, ['mcp'], { env: env(name), stdio: ['pipe', 'pipe', 'inherit'] });
    let read = '';
    child.once('exit', () => failed(new Error(`mnesie mcp s'est arrêté : ${read}`)));
    child.stdout.on('data', (chunk) => {
      read += chunk;
      const answer = read.split('\n').slice(0, -1).map((line) => JSON.parse(line)).find(({ id }) => id === 2);
      if (!answer) return;
      child.stdin.end();
      done(answer.result.structuredContent);
    });
    const send = (message) => child.stdin.write(`${JSON.stringify({ jsonrpc: '2.0', ...message })}\n`);
    send({ id: 1, method: 'initialize', params: { protocolVersion: '2025-06-18', capabilities: {}, clientInfo: { name: 'claude-code', title: 'Claude Code', version: '1' } } });
    send({ method: 'notifications/initialized' });
    send({ id: 2, method: 'tools/call', params: { name: tool, arguments: args } });
  });

test('le PC : la note d’un agent est signée, se supprime et se remet', async (t) => {
  mkdirSync(join(home, 'agent'));
  writeLibrary(join(home, 'agent'), images, REELS.slice(0, 3));
  const child = await serve('agent', PORT + 20);
  t.after(() => child.kill());
  const title = 'Couleurs de Kodo : un seul accent';
  const saved = await callTool('agent', 'save_note', { title, text: 'Un seul accent violet, réservé aux actions.\n\nLe reste est en gris.', theme: 'Interface' });
  assert.equal(saved.state, 'saved');

  const context = await browser.newContext({ viewport: { width: 1280, height: 800 } });
  context.setDefaultTimeout(10_000);
  t.after(() => context.close());
  const page = await openPage(context, `http://localhost:${PORT + 20}`);
  const row = page.locator('.row', { hasText: title });
  await row.click();
  await page.locator('.card h2', { hasText: title }).waitFor();
  assert.match(await page.locator('.card').innerText(), /Note de Claude Code/);
  assert.equal(await page.getByText('Son texte').count(), 0);
  await shot(page, 'agent-note');

  const remove = async () => {
    await row.click({ button: 'right' });
    await page.getByRole('menuitem', { name: 'Supprimer' }).click();
    await page.locator('.toast', { hasText: 'Fiche supprimée' }).waitFor();
    await row.waitFor({ state: 'detached' });
  };
  await remove();
  await shot(page, 'agent-undo');
  await page.locator('.toast').getByRole('button', { name: 'Annuler' }).click();
  await row.waitFor();
  await page.locator('.toast', { hasText: 'Fiche remise' }).waitFor();

  await remove();
  await page.reload();
  await page.locator('.row').first().waitFor();
  assert.equal(await page.locator('.row').count(), 3);
  assert.deepEqual(page.problems, []);
});

test('ce qu’un assistant a ajouté se trie, dans la bibliothèque et la recherche', async (t) => {
  mkdirSync(join(home, 'adders'));
  writeLibrary(join(home, 'adders'), images, REELS.slice(0, 3));
  const child = await serve('adders', PORT + 21);
  t.after(() => child.kill());
  const origin = `http://localhost:${PORT + 21}`;
  const open = async (options) => {
    const context = await browser.newContext(options);
    context.setDefaultTimeout(10_000);
    t.after(() => context.close());
    const page = await openPage(context, origin);
    await page.locator('.row').first().waitFor();
    return page;
  };
  const rows = (page, count) => page.waitForFunction((wanted) => document.querySelectorAll('.shell:not(.leaving) .row').length === wanted, count);

  const page = await open({ viewport: { width: 1280, height: 800 } });
  assert.equal(await page.locator('.adders').count(), 0, 'rien à trier sans assistant');
  const title = 'Listes denses dans Kodo';
  await callTool('adders', 'save_note', { title, text: 'Deux niveaux de gris dans la liste.', theme: 'Liste' });
  await page.reload();
  await rows(page, 4);

  await page.locator('.adders summary').click();
  await page.locator('.adders').getByRole('button', { name: 'Un assistant' }).click();
  await rows(page, 1);
  await page.locator('.row', { hasText: title }).waitFor();
  await page.keyboard.press('Control+k');
  await page.locator('.over .option', { hasText: title }).waitFor();
  await page.keyboard.type('liste');
  await page.locator('.over .option mark').first().waitFor();
  assert.equal(await page.locator('.over .option').count(), 1);
  await shot(page, 'adders-search');
  // Au clavier aussi.
  await page.keyboard.press('Tab');
  await page.keyboard.press('Enter');
  await page.locator('.over .option').nth(1).waitFor();
  assert.equal(await page.evaluate(() => document.activeElement.id), 'seek');
  await page.keyboard.press('Escape');
  await rows(page, 4);

  // Les filtres s'ajoutent.
  await page.locator('.adders summary').click();
  await page.locator('.adders').getByRole('button', { name: 'Moi' }).click();
  await rows(page, 3);
  await page.locator('.side').getByRole('button', { name: 'Listes et tableaux' }).click();
  await rows(page, 1);
  await shot(page, 'adders-pc');
  await page.locator('.side').getByRole('link', { name: 'Bibliothèque' }).click();
  await rows(page, 4);
  assert.deepEqual(page.problems, []);

  const phone = await open(devices['Pixel 7']);
  await phone.locator('.menu summary').tap();
  await shot(phone, 'adders-phone-menu');
  await phone.locator('.menu').getByRole('button', { name: 'Un assistant' }).tap();
  await rows(phone, 1);
  await phone.locator('.dock .find').tap();
  await phone.locator('.result', { hasText: title }).waitFor();
  assert.equal(await phone.locator('.result').count(), 1);
  await shot(phone, 'adders-phone-search');
  await phone.getByRole('button', { name: 'Retirer le filtre' }).tap();
  await phone.locator('.result').nth(3).waitFor();
  assert.deepEqual(phone.problems, []);
});

test('le téléphone : un profil garde ses couvertures hors ligne', async (t) => {
  const { child, origin, entries, profile } = await serveProfile('profile-phone', PORT + 6);
  t.after(() => child.kill());
  const relay = await startRelay();
  t.after(relay.down);
  const context = await browser.newContext(devices['Pixel 7']);
  context.setDefaultTimeout(10_000);
  t.after(() => context.close());
  const page = await openPage(context, await relay.pair('phone-1'));
  await page.getByRole('button', { name: 'Continuer dans ce navigateur' }).click();
  await page.getByText('En attente de ton PC').waitFor();
  const updated = () => new Date().toISOString();
  const read = async (path) => Buffer.from(await (await fetch(`${origin}${path}`)).arrayBuffer()).toString('base64');
  for (const entry of entries) await relay.send('phone-1', { type: 'record', record_id: entry.id, updated_at: updated(), record: entry });
  const covers = {};
  for (const { cover } of profile.posts) covers[cover] = await read(`/api/media/${profile.capture_id}/${cover}`);
  await relay.send('phone-1', { type: 'thumbnail', record_id: profile.id, updated_at: updated(), mime: 'image/jpeg', data: await read(`/api/thumbnails/${profile.capture_id}`), covers });
  await page.locator('.row', { hasText: PROFILE.title }).click();
  await page.waitForFunction((count) => [...document.querySelectorAll('.posts img')].filter((image) => image.naturalWidth > 0).length === count, PROFILE.posts.length);
  assert.equal(await page.evaluate(() => document.documentElement.scrollWidth), await page.evaluate(() => innerWidth));

  const posts = page.locator('.posts li');
  await posts.nth(1).getByRole('button', { name: 'Garder' }).click();
  await posts.nth(1).getByText('En cours').waitFor();
  const share = await relay.next();
  assert.deepEqual([share.type, share.text], ['share', profile.posts[1].url]);
  await relay.send('phone-1', { type: 'share_status', share_id: share.id, state: 'failed', error: 'x', updated_at: updated() });
  await posts.nth(1).getByRole('button', { name: 'Relancer' }).waitFor();
  assert.deepEqual(page.problems, []);
});

test('le téléphone : copie hors ligne, partage et note, chiffrés par le relais', async (t) => {
  const { entries } = await (await fetch(`${PC}/api/library`)).json();
  const relay = await startRelay();
  t.after(relay.down);
  const context = await browser.newContext(devices['Pixel 7']);
  context.setDefaultTimeout(10_000);
  try {
    const page = await openPage(context, await relay.pair('phone-1'));
    await page.getByRole('button', { name: 'Continuer dans ce navigateur' }).click();
    await page.getByText('En attente de ton PC').waitFor();
    assert.equal(await page.evaluate(() => location.hash), '');
    const date = () => new Date().toISOString();
    for (const entry of entries) {
      await relay.send('phone-1', { type: 'record', record_id: entry.id, updated_at: date(), record: entry });
      const image = Buffer.from(await (await fetch(`${PC}/api/thumbnails/${entry.capture_id}`)).arrayBuffer());
      await relay.send('phone-1', { type: 'thumbnail', record_id: entry.id, updated_at: date(), mime: 'image/jpeg', data: image.toString('base64') });
    }
    await page.waitForFunction((count) => document.querySelectorAll('.row').length === count, entries.length);
    await page.evaluate(() => navigator.serviceWorker.ready);
    assert.deepEqual(page.problems, []);

    // Un lien vers un fichier du relais, comme /mnesie.apk, donne ce fichier et non l'app.
    const direct = await context.newPage();
    const file = await direct.goto(new URL('/icons/icon-512.png', page.url()).href);
    assert.equal(file.headers()['content-type'], 'image/png');
    await direct.close();

    // La recherche sort de la loupe et y rentre ; l'onglet et la liste gardent leur place.
    const moving = () => page.waitForFunction(() => document.querySelectorAll('.shell').length === 2);
    const still = () => page.waitForFunction(() => document.body.children.length === 1 && !document.querySelector('.leaving, .arriving'));
    const list = page.locator('[data-scroll=list]');
    const screen = page.viewportSize();
    await page.setViewportSize({ width: screen.width, height: 500 });
    await list.evaluate((node) => (node.scrollTop = 60));
    await page.locator('.dock .find').click();
    await moving();
    await still();
    assert.equal(await page.evaluate(() => document.activeElement.id), 'query');
    await page.goBack();
    await moving();
    await still();
    assert.equal(await list.evaluate((node) => node.scrollTop), 60);
    await page.setViewportSize(screen);
    await page.locator('.dock .find').click();
    await still();
    await page.getByRole('link', { name: 'Fermer' }).click();
    await still();
    await page.locator('.dock').waitFor();
    assert.doesNotMatch(await page.evaluate(() => location.hash), /recherche/);
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth), await page.evaluate(() => innerWidth));
    assert.deepEqual(page.problems, []);

    // Relais coupé : l'app s'ouvre, cherche et garde les partages.
    await relay.down();
    await page.goto(`${relay.origin}/`);
    await page.locator('.row').first().waitFor();
    await page.waitForFunction(() => [...document.querySelectorAll('.row img')].slice(0, 3).every((image) => image.naturalWidth > 0));
    // La partie détaillée se lit sur le téléphone, même hors ligne.
    await page.goto(`${relay.origin}/#/reel/${entries.find((entry) => entry.detail).id}`);
    const detail = page.locator('.detail .detailed').last();
    await detail.getByText('gap: 12px').waitFor();
    await detail.locator('summary').click();
    await detail.getByText('312 | 4,8 % | 27 j').waitFor();
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth), await page.evaluate(() => innerWidth));
    await page.goto(`${relay.origin}/#/recherche`);
    await page.locator('#query').fill('courbe violette');
    assert.match(await page.locator('.result').first().innerText(), /une seule métrique/);
    await shareFromAndroid(page, 'Regarde ce reel https://www.instagram.com/reel/NOUVEAU/?igsh=abc');
    await page.getByText('Il partira dès le retour du réseau.').waitFor();
    await page.getByRole('textbox').fill('Pour ma page de tarifs');
    await page.getByRole('button', { name: 'Interface' }).click();
    await page.getByRole('button', { name: 'Terminé' }).click();
    await page.waitForURL('**/#/bibliotheque');
    await page.goto(`${relay.origin}/#/envois`);
    await page.getByText('En attente du réseau').waitFor();

    // Retour du réseau : le partage part, avec sa note, une seule fois.
    await relay.up();
    await page.reload();
    const share = await relay.next();
    assert.equal(share.type, 'share');
    assert.match(share.text, /reel\/NOUVEAU\//);
    const note = await relay.next();
    assert.deepEqual([note.type, note.share_id, note.note, note.theme], ['annotate', share.id, 'Pour ma page de tarifs', 'Interface']);
    await page.locator('.banner.only-phone', { hasText: 'en cours' }).click();
    await page.getByText('En attente du PC').waitFor();
    await relay.send('phone-1', { type: 'share_status', share_id: share.id, state: 'failed', error: 'This post is private', updated_at: date() });
    await page.getByText('Post privé ou supprimé.').waitFor();
    for (const [error, shown] of [
      ["YouTube refuse de répondre pour l'instant, sans doute après trop de demandes.", "YouTube refuse de répondre pour l'instant, sans doute après trop de demandes."],
      ["La vidéo n'a pas pu être lue sur YouTube. Si ça continue, mets Mnésie à jour. (ERROR: timed out)", "La vidéo n'a pas pu être lue sur YouTube. Si ça continue, mets Mnésie à jour."],
    ]) {
      await relay.send('phone-1', { type: 'share_status', share_id: share.id, state: 'failed', error, updated_at: date() });
      await page.getByText(shown, { exact: true }).waitFor();
    }
    await page.getByRole('button', { name: 'Relancer' }).click();
    assert.deepEqual(await relay.next().then(({ type, share_id: id }) => [type, id]), ['retry', share.id]);
    await relay.send('phone-1', { type: 'share_status', share_id: share.id, state: 'done', record_id: entries[0].id, updated_at: date() });
    await page.locator('.adding a.sent', { hasText: 'une seule métrique' }).click();
    await page.locator('.card h2', { hasText: 'une seule métrique' }).waitFor();

    // Un reel déjà gardé le dit tout de suite, avec sa note, qui se modifie sur place.
    const again = entries.find((entry) => entry.url.includes('instagram.com') && !entry.posts);
    await relay.send('phone-1', { type: 'record', record_id: again.id, updated_at: date(), record: { ...again, note: 'les couleurs' } });
    await page.goto(`${relay.origin}/#/reel/${again.id}`);
    await page.waitForFunction(() => document.querySelector('.detail textarea')?.value === 'les couleurs');
    await shareFromAndroid(page, `${again.url}?igsh=encore`);
    await page.getByRole('heading', { name: /^Déjà gardé le \d+/ }).waitFor();
    assert.equal(await page.locator('.sheet a').getAttribute('href'), `#/reel/${again.id}`);
    await shot(page, 'telephone-deja-garde');
    assert.equal(await page.getByRole('textbox').inputValue(), 'les couleurs');
    await page.getByRole('textbox').fill('les couleurs et la grille');
    await page.getByRole('button', { name: 'Terminé' }).click();
    await page.waitForURL('**/#/bibliotheque');
    const resent = await relay.next();
    assert.equal(resent.type, 'share');
    const completed = await relay.next();
    assert.deepEqual([completed.type, completed.record_id, completed.share_id, completed.note, completed.theme], ['annotate', again.id, resent.id, 'les couleurs et la grille', undefined]);
    await relay.send('phone-1', { type: 'share_status', share_id: resent.id, state: 'done', record_id: again.id, updated_at: date() });

    // Une dictée part à nettoyer, si la personne le demande. Quitter sans « Terminé » ne la perd pas.
    await shareFromAndroid(page, 'https://www.instagram.com/reel/DICTEE/');
    const tidy = page.getByRole('switch', { name: 'Nettoyer ma dictée' });
    assert.equal(await tidy.getAttribute('aria-checked'), 'false');
    // Où part la note se lit avant d'allumer, et suit le réglage du PC.
    const explained = page.locator('#tidy-more');
    assert.match(await explained.innerText(), /envoyée au modèle réglé sur ton PC/);
    for (const [host, text] of [[null, /restera telle quelle/], ['llm.example', /envoyée à llm\.example, le modèle réglé sur ton PC/]]) {
      await relay.send('phone-1', { type: 'settings', model_host: host, updated_at: date() });
      await explained.filter({ hasText: text }).waitFor();
    }
    await relay.send('phone-1', { type: 'settings', model_host: 'api.openai.com', ai: { service: 'openai', host: 'api.openai.com', model: 'gpt-6-luna', is_on_this_pc: false }, updated_at: date() });
    await explained.filter({ hasText: 'api.openai.com' }).waitFor();
    const reader = await page.context().newPage();
    await reader.goto(`${relay.origin}/#/parametres/ia`);
    await reader.getByText('part chez OpenAI, depuis ton PC').waitFor();
    await reader.getByText('Modèle : GPT-6 Luna').waitFor();
    assert.equal(await reader.getByRole('button', { name: /Brancher|Changer/ }).count(), 0);
    await shot(reader, 'telephone-ia');
    await reader.close();
    await tidy.click();
    await page.getByRole('textbox').fill('euh trois, non pardon quatre colonnes');
    await shot(page, 'telephone-dictee');
    await page.evaluate(() => (location.hash = '#/bibliotheque'));
    const dictatedShare = await relay.next();
    const dictatedNote = await relay.next();
    assert.deepEqual([dictatedNote.type, dictatedNote.share_id, dictatedNote.note, dictatedNote.dictated], ['annotate', dictatedShare.id, 'euh trois, non pardon quatre colonnes', true]);
    await relay.send('phone-1', { type: 'share_status', share_id: dictatedShare.id, state: 'done', record_id: again.id, updated_at: date() });

    // Le choix est retenu. Une app quittée envoie la note, et sa suite la remplace.
    await shareFromAndroid(page, 'https://www.instagram.com/reel/SUITE/');
    await page.locator('.switch[aria-checked="true"]').waitFor();
    const leave = () => page.evaluate(() => window.dispatchEvent(new Event('pagehide')));
    await page.getByRole('textbox').fill('la grille');
    await leave();
    const followed = await relay.next();
    assert.equal((await relay.next()).note, 'la grille');
    await page.getByRole('textbox').fill('la grille et le pied de page');
    await leave();
    await leave();
    await page.getByRole('button', { name: 'Terminé' }).click();
    const last = await relay.next();
    assert.deepEqual([last.share_id, last.note], [followed.id, 'la grille et le pied de page']);
    await relay.send('phone-1', { type: 'share_status', share_id: followed.id, state: 'done', record_id: again.id, updated_at: date() });
    await page.waitForURL('**/#/bibliotheque');

    // La fiche montre la note nettoyée, et rend ce qui a été dit.
    const dictated = { ...again, note: 'Quatre colonnes pour la page de tarifs, avec le bouton en bas, et la même police que le titre du haut, mais pas les couleurs.', dictation: { state: 'tidied', original: 'euh trois, non pardon quatre colonnes' } };
    await relay.send('phone-1', { type: 'record', record_id: again.id, updated_at: date(), record: dictated });
    await page.goto(`${relay.origin}/#/reel/${again.id}`);
    await page.getByText('Nettoyée. Voir ma dictée').waitFor();
    assert.ok(await page.locator('.detail textarea').evaluate((field) => field.scrollHeight <= field.clientHeight), 'la note se lit en entier');
    await page.getByText('Nettoyée. Voir ma dictée').click();
    await page.getByText('euh trois, non pardon quatre colonnes').waitFor();
    await shot(page, 'telephone-dictee-nettoyee');
    await page.getByRole('button', { name: 'Remettre ce texte' }).click();
    await page.waitForFunction(() => document.querySelector('.detail textarea')?.value === 'euh trois, non pardon quatre colonnes');
    await page.getByText('Nettoyée. Voir ma dictée').waitFor({ state: 'detached' });
    const restored = await relay.next();
    assert.deepEqual([restored.type, restored.record_id, restored.note, restored.dictated], ['annotate', again.id, 'euh trois, non pardon quatre colonnes', undefined]);
    await page.goto(`${relay.origin}/#/reel/${entries[0].id}`);

    // Messages effacés faute d'avoir été lus : le téléphone redemande tout, une seule fois.
    if (relay.expire) {
      relay.expire();
      await page.reload();
      assert.equal((await relay.next()).type, 'resync');
      await page.reload();
      await assert.rejects(relay.next(), /Aucun message/);
    }

    // Sous le pouce : la barre de la fiche, puis l'appui long sur une ligne.
    await context.grantPermissions(['clipboard-read', 'clipboard-write'], { origin: relay.origin });
    const copied = () => page.evaluate(() => navigator.clipboard.readText());
    await page.locator('.deck').getByRole('button', { name: 'Copier pour Claude' }).click();
    await page.locator('.toast', { hasText: 'Fiche copiée pour Claude' }).waitFor();
    assert.match(await copied(), /^# .*une seule métrique/);
    await page.goto(`${relay.origin}/#/bibliotheque`);
    const line = page.locator('.row', { hasText: 'Kanban' });
    await line.dispatchEvent('contextmenu');
    assert.deepEqual(await page.locator('.choices button').allInnerTexts(), ['Copier pour Claude', 'Copier le lien', "Voir l'original"]);
    await page.goBack();
    await page.locator('.choices').waitFor({ state: 'detached' });
    assert.equal(await page.evaluate(() => location.hash), '#/bibliotheque');
    await line.dispatchEvent('contextmenu');
    await page.getByRole('menuitem', { name: 'Copier le lien' }).click();
    await page.locator('.toast', { hasText: 'Lien copié' }).waitFor();
    assert.match(await copied(), /^https:/);
    await page.goto(`${relay.origin}/#/reel/${entries[0].id}`);

    // Une fiche retirée sur le PC disparaît, un téléphone révoqué le dit.
    await relay.send('phone-1', { type: 'library', record_ids: entries.slice(1).map(({ id }) => id), updated_at: date() });
    await page.getByText('Fiche introuvable').waitFor();
    await relay.revoke('phone-1');
    await page.goto(`${relay.origin}/#/bibliotheque`);
    await page.reload();
    await page.locator('.synced', { hasText: "Cet appareil n'est plus appairé" }).waitFor();
    assert.equal(await page.locator('.row').count(), entries.length - 1);
  } finally {
    await context.close();
  }
});

test('un post YouTube déjà gardé est reconnu, quelle que soit la forme de son lien', async (t) => {
  const { entries } = await (await fetch(`${PC}/api/library`)).json();
  const relay = await startRelay();
  t.after(relay.down);
  const context = await browser.newContext(devices['Pixel 7']);
  context.setDefaultTimeout(10_000);
  try {
    const page = await openPage(context, await relay.pair('phone-1'));
    await page.getByRole('button', { name: 'Continuer dans ce navigateur' }).click();
    await page.getByText('En attente de ton PC').waitFor();
    const post = 'UgkxlhxIqTnUKILd1IqlP7G6aSiP4W-RwFia';
    const id = createHash('sha256').update(`social:youtube:${post}`).digest('hex').slice(0, 32);
    const entry = { ...entries.find((other) => !other.posts), id, url: `https://www.youtube.com/post/${post}`, platform: 'youtube', author: 'Doom Movies', handle: '@doom-movies-01', title: 'Quelle fin ?', media: [{ mime: 'image/jpeg' }] };
    await relay.send('phone-1', { type: 'record', record_id: id, updated_at: new Date().toISOString(), record: entry });
    await page.locator('.row', { hasText: 'Quelle fin ?' }).waitFor();
    await page.evaluate(() => navigator.serviceWorker.ready);
    await shareFromAndroid(page, `https://m.youtube.com/post/${post}?si=abc`);
    await page.getByRole('heading', { name: /^Déjà gardé le \d+/ }).waitFor();
    assert.equal(await page.locator('.sheet a').getAttribute('href'), `#/reel/${id}`);
    assert.match(brief([entry]), /Post YouTube de @doom-movies-01/);
    assert.match(brief([{ ...entry, media: [{ mime: 'video/mp4' }] }]), /Vidéo YouTube de @doom-movies-01/);
    assert.deepEqual(page.problems, []);
  } finally {
    await context.close();
  }
});

test('la feuille de partage : tout reste atteignable clavier ouvert, et la note tapée survit à une rotation', async (t) => {
  const { entries } = await (await fetch(`${PC}/api/library`)).json();
  const relay = await startRelay();
  t.after(relay.down);
  const context = await browser.newContext(devices['Pixel 7']);
  context.setDefaultTimeout(10_000);
  try {
    await installAndroid(context);
    const page = await openPage(context, relay.origin);
    await page.getByLabel('Ou colle le lien').fill(await relay.pair('s22'));
    await page.getByRole('button', { name: 'Relier' }).click();
    await page.getByText('En attente de ton PC').waitFor();
    for (const entry of entries) await relay.send('s22', { type: 'record', record_id: entry.id, updated_at: new Date().toISOString(), record: entry });
    await page.waitForFunction((count) => document.querySelectorAll('.row').length === count, entries.length);
    await receiveShare(page, 'longue-note', 'https://www.instagram.com/reel/LONGUE/');
    const field = page.getByRole('textbox');
    await field.waitFor();
    await page.locator('.sheet').evaluate((sheet) => Promise.all(sheet.getAnimations().map(({ finished }) => finished)));

    const long = 'Présenter des produits comme Kodo, par exemple. '.repeat(30).trim();
    await field.fill(long);
    await field.press('End');
    const sizes = { 'clavier ouvert': [412, 507], 'petit écran, clavier ouvert': [320, 260], paysage: [915, 412], 'paysage, clavier ouvert': [915, 170], 'clavier fermé': [412, 839] };
    for (const [name, [width, height]] of Object.entries(sizes)) {
      await page.setViewportSize({ width, height });
      await page.evaluate(() => new Promise((painted) => requestAnimationFrame(() => requestAnimationFrame(painted))));
      assert.ok(await isCaretVisible(field), `${name} : le curseur reste visible sans rien taper`);
      await page.keyboard.insertText(' suite');
      assert.ok(await isCaretVisible(field), `${name} : le curseur est visible pendant la frappe`);
      await shot(page, `partage-${width}x${height}`);
      assert.deepEqual(await outOfReach(page), [], name);
    }
    await page.keyboard.type(' fin');
    const written = `${long}${' suite'.repeat(Object.keys(sizes).length)} fin`;
    assert.equal(await field.inputValue(), written, 'la rotation garde la note tapée');

    // La note part en une fois, quand on quitte l'app, et pas à chaque touche.
    await page.evaluate(() => {
      Object.defineProperty(document, 'hidden', { value: true, configurable: true });
      document.dispatchEvent(new Event('visibilitychange'));
    });
    assert.equal((await relay.next()).type, 'share');
    const annotation = await relay.next();
    assert.deepEqual([annotation.type, annotation.share_id, annotation.note], ['annotate', 'longue-note', written]);
    assert.deepEqual(page.problems, []);
  } finally {
    await context.close();
  }
});

test("l'app Android : appairage par la caméra, partage gardé par le téléphone", async (t) => {
  const relay = await startRelay();
  t.after(relay.down);
  const link = await relay.pair('s22');
  const video = join(home, 'qr.mjpeg');
  await filmQrCode(link, video);
  const phone = await chromium.launch({
    args: ['--use-fake-ui-for-media-stream', '--use-fake-device-for-media-stream', `--use-file-for-fake-video-capture=${video}`],
  });
  const context = await phone.newContext(devices['Pixel 7']);
  context.setDefaultTimeout(10_000);
  try {
    await installAndroid(context);
    const page = await openPage(context, relay.origin);
    await page.getByRole('heading', { name: 'Relie cet appareil à ton PC' }).waitFor();
    await page.getByLabel('Ou colle le lien').fill('https://example.com/');
    await page.getByRole('button', { name: 'Relier' }).click();
    await page.getByText("Ce lien n'est pas un lien d'appairage de Mnésie.").waitFor();
    await page.getByRole('button', { name: 'Scanner le QR code' }).click();
    await page.getByText('En attente de ton PC').waitFor();
    assert.equal(await page.evaluate(() => navigator.serviceWorker.getRegistration()), undefined);

    await relay.down();
    const id = '0f1e2d3c-1111-4222-8333-444455556666';
    await receiveShare(page, id, 'https://www.instagram.com/reel/NATIF/?igsh=abc');
    await page.getByText('Envoyé à Mnésie').waitFor();
    const kept = await page.evaluate(() => JSON.parse(localStorage.getItem('kept')));
    const [envelope, ...others] = kept.filter((message) => message.id === id).map((message) => message.envelope);
    assert.deepEqual(others, []);
    assert.match(Buffer.from(envelope, 'base64').toString('latin1'), /^SCR1/);
    assert.equal(await page.evaluate(() => localStorage.getItem('shares')), '[]');
    await page.getByRole('button', { name: 'Terminé' }).click();
    await page.waitForFunction(() => localStorage.getItem('left') === 'true');

    // Le même partage relu après un arrêt brutal ne part pas deux fois.
    await receiveShare(page, id, 'https://www.instagram.com/reel/NATIF/?igsh=abc');
    await page.getByText('Envoyé à Mnésie').waitFor();
    await relay.up();
    await page.reload();
    const share = await relay.next();
    assert.deepEqual([share.id, share.type], [id, 'share']);
    await page.waitForFunction(() => localStorage.getItem('kept') === '[]');

    // L'écran quitté, Android ouvre une page sans écran qui reçoit jusqu'à la fiche.
    await page.evaluate(() => {
      Object.defineProperty(document, 'hidden', { value: true, configurable: true });
      document.dispatchEvent(new Event('visibilitychange'));
    });
    await page.waitForFunction(() => localStorage.getItem('followed') === 'true');
    await page.goto(`${relay.origin}/background.html`);
    const status = (state, more) => relay.send('s22', { type: 'share_status', share_id: id, state, updated_at: new Date().toISOString(), ...more });
    await status('running');
    await page.waitForTimeout(1_000);
    assert.equal(await page.evaluate(() => localStorage.getItem('received')), null, 'la page attend encore la fiche');
    const entry = { id: 'c'.repeat(32), url: 'https://www.instagram.com/reel/NATIF/', title: 'Reçue app fermée', theme: 'Autre', described: true, points: [], media: [], statements: [], search_terms: [], added_at: 1_700_000_000 };
    await relay.send('s22', { type: 'record', record_id: entry.id, updated_at: new Date().toISOString(), record: entry });
    await status('done', { record_id: entry.id });
    await page.waitForFunction(() => localStorage.getItem('received') === 'false');
    await relay.down();
    await page.goto('about:blank');
    await relay.up();
    await page.goto(`${relay.origin}/#/bibliotheque`);
    await page.locator('.row', { hasText: 'Reçue app fermée' }).waitFor();

    // Un texte sans lien, puis un fichier en deux morceaux, arrivent entiers.
    const received = async (shareId) => {
      const parts = [];
      for (;;) {
        const message = await relay.next();
        if (message.type !== 'share_part') return { ...message, content: Buffer.concat(parts) };
        assert.deepEqual([message.share_id, message.index, message.id], [shareId, parts.length, `${shareId}-${parts.length}`]);
        parts.push(Buffer.from(message.data, 'base64'));
      }
    };
    await receiveShare(page, 'note-1', 'Idée : montrer le prix annuel\nen premier');
    const text = await received('note-1');
    assert.deepEqual([text.type, text.id, text.name, text.mime, text.parts], ['share_file', 'note-1', 'Idée : montrer le prix annuel.txt', 'text/plain', 1]);
    assert.equal(text.content.toString(), 'Idée : montrer le prix annuel\nen premier');
    assert.equal(createHash('sha256').update(text.content).digest('hex'), text.sha256);

    const size = 2 ** 20 + 10;
    await page.evaluate((length) => {
      localStorage.setItem('file-pdf-1', '%PDF'.padEnd(length, 'x'));
      localStorage.setItem('shares', JSON.stringify([{ id: 'pdf-1', file: { name: 'guide.pdf', mime: 'application/pdf', size: length, sha256: 'a'.repeat(64) } }]));
      window.dispatchEvent(new Event('mnesie-share'));
    }, size);
    const pdf = await received('pdf-1');
    assert.deepEqual([pdf.name, pdf.mime, pdf.size, pdf.parts, pdf.content.length], ['guide.pdf', 'application/pdf', size, 2, size]);
    await page.getByRole('button', { name: 'Terminé' }).click();
    await page.locator('.dock .plus').click();
    await page.locator('.adding .sent', { hasText: 'guide.pdf' }).waitFor();
    await page.goBack();
    await page.locator('.adding').waitFor({ state: 'detached' });

    await page.evaluate(() => {
      localStorage.setItem('shares', JSON.stringify([{ id: 'refus', error: 'Ce fichier dépasse 50 Mo.' }]));
      window.dispatchEvent(new Event('mnesie-share'));
    });
    await page.getByText('Ce fichier dépasse 50 Mo.').waitFor();

    await relay.revoke('s22');
    await page.goto(`${relay.origin}/#/bibliotheque`);
    await page.reload();
    await page.getByRole('link', { name: 'Relier de nouveau cet appareil' }).click();
    await page.getByRole('heading', { name: 'Relie cet appareil à ton PC' }).waitFor();
  } finally {
    await phone.close();
  }
});

test('le site ouvert sur un PC : connexion par le lien, puis les fiches en mode PC', async (t) => {
  const relay = await startRelay();
  t.after(relay.down);
  const date = () => new Date().toISOString();
  const context = await browser.newContext({ viewport: { width: 1280, height: 800 } });
  context.setDefaultTimeout(10_000);
  const page = await openPage(context, relay.origin);
  try {
    await page.getByRole('heading', { name: 'Connecte ce navigateur' }).waitFor();
    await page.getByText('mnesie device pair navigateur').waitFor();
    await page.getByLabel("Lien d'appairage").fill('https://example.com/');
    await page.getByRole('button', { name: 'Relier' }).click();
    await page.getByText("Ce lien n'est pas un lien d'appairage de Mnésie.").waitFor();
    await page.getByLabel("Lien d'appairage").fill(await relay.pair('navigateur'));
    await page.getByRole('button', { name: 'Relier' }).click();
    await page.getByText('En attente de ton PC').waitFor();

    const { entries } = await (await fetch(`${PC}/api/library`)).json();
    for (const entry of entries) {
      await relay.send('navigateur', { type: 'record', record_id: entry.id, updated_at: date(), record: entry });
    }
    const entry = entries.find(({ title }) => title.includes('une seule métrique'));
    const webPage = { ...entry, id: 'f'.repeat(32), kind: 'page', site: 'exemple.fr', url: 'https://www.exemple.fr/grille', platform: null, handle: null, author: null, media: [], has_thumbnail: false, duration_secs: null, title: 'Une grille CSS sans calcul', caption: null, transcript: null };
    // Partagé depuis le téléphone : l'Envoi se voit ici aussi.
    await relay.send('navigateur', { type: 'share_status', share_id: 'du-telephone', state: 'done', record_id: entry.id, url: entry.url, sent_at: Date.now() / 1000, updated_at: date() });
    await page.waitForFunction((count) => document.querySelectorAll('.row').length === count, entries.length);
    await page.locator('.row', { hasText: 'une seule métrique' }).click();
    await page.locator('.split .card h2', { hasText: 'une seule métrique' }).waitFor();
    assert.equal(await page.getByRole('button', { name: 'Lire la vidéo' }).count(), 0);
    assert.equal(await page.locator('.card a.cover').getAttribute('href'), entry.url);
    // Une page web n'est reliée à sa fiche qu'une fois lue par le PC.
    await relay.send('navigateur', { type: 'share_status', share_id: 'page', state: 'running', url: 'https://exemple.fr/grille?de=mail', sent_at: Date.now() / 1000, updated_at: date() });
    await relay.send('navigateur', { type: 'record', record_id: webPage.id, updated_at: date(), record: webPage });
    await relay.send('navigateur', { type: 'share_status', share_id: 'page', state: 'done', record_id: webPage.id, url: 'https://exemple.fr/grille?de=mail', sent_at: Date.now() / 1000, updated_at: date() });
    await page.locator('.row', { hasText: 'Une grille CSS' }).click();
    await page.locator('.split .card', { hasText: 'exemple.fr' }).waitFor();
    assert.equal(await page.locator('.card a.pill', { hasText: 'Ouvrir la page' }).getAttribute('href'), webPage.url);
    await page.locator('.side').getByRole('button', { name: 'Ajouter un lien' }).click();
    // Pas d'historique : ce qui était déjà arrivé n'est plus un envoi.
    assert.equal(await page.locator('.adding .sent').count(), 0);

    // Ajouter un lien : un texte est refusé, une adresse sans « https:// » est complétée.
    const link = page.getByRole('textbox', { name: 'Ajouter un lien' });
    await link.fill('une idée en passant');
    await link.press('Enter');
    await page.getByText('Colle une adresse web, par exemple').waitFor();
    await link.fill('exemple.fr/article');
    await link.press('Enter');
    assert.deepEqual(await relay.next().then(({ type, text }) => [type, text]), ['share', 'https://exemple.fr/article']);
    await page.locator('.adding li', { hasText: 'exemple.fr/article' }).waitFor();
    assert.equal(await link.inputValue(), '');
    // Une saisie en cours survit aux nouvelles du PC.
    await link.fill('https://exemple.fr/en-cours');
    await link.blur();
    await relay.send('navigateur', { type: 'share_status', share_id: 'autre', state: 'failed', error: 'Le site est introuvable.', url: 'https://introuvable.example/', sent_at: Date.now() / 1000, updated_at: date() });
    await page.locator('.adding li', { hasText: 'Le site est introuvable.' }).waitFor();
    assert.equal(await link.inputValue(), 'https://exemple.fr/en-cours');

    await page.keyboard.press('Escape');
    await page.locator('.adding').waitFor({ state: 'detached' });
    await relay.revoke('navigateur');
    await page.reload();
    await page.getByRole('link', { name: 'Relier de nouveau ce navigateur' }).click();
    await page.getByRole('heading', { name: 'Connecte ce navigateur' }).waitFor();
  } finally {
    await context.close();
  }
});
