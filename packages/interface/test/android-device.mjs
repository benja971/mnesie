// Essaie l'APK dans un vrai Android, relié par `adb` : appairage, partage, envoi et réception app fermée.
// Usage : node packages/interface/test/android-device.mjs <apk de test signé> <dossier des captures d'écran>
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { createHash, randomBytes } from 'node:crypto';
import { mkdirSync, rmSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { join } from 'node:path';
import { REELS, drawScreens } from './demo.mjs';
import { startRelay } from './relay.mjs';
import { isCaretVisible, outOfReach } from './sheet.mjs';

const { _android, chromium } = createRequire(import.meta.url)('playwright');
const [apk, screenshots] = process.argv.slice(2);
const APP = 'dev.niddam.mnesie';
const ACTIVITY = `${APP}/.MainActivity`;
const LINK = 'https://www.instagram.com/reel/NATIF/';

const adb = (...args) => execFileSync('adb', args, { maxBuffer: 2 ** 26 });
const shell = (command) => adb('shell', command).toString();
const pause = (duration) => new Promise((resolve) => setTimeout(resolve, duration));
const screenshot = async (name) => {
  await pause(600);
  writeFileSync(join(screenshots, `${name}.png`), adb('exec-out', 'screencap', '-p'));
};
const until = async (what, check) => {
  for (let attempt = 0; attempt < 60; attempt += 1) {
    if (await check()) return;
    await pause(250);
  }
  throw new Error(`Toujours pas : ${what}`);
};
const isInFront = () => /topResumedActivity=.*dev\.niddam\.mnesie/.test(shell('dumpsys activity activities'));
// Arrêt brutal, comme quand Android manque de mémoire. `am force-stop` annulerait les envois.
const kill = async () => {
  shell(`run-as ${APP} kill -9 $(pidof ${APP})`);
  await until('Mnésie est fermée', () => !shell(`pidof ${APP} || true`).trim());
};
// Une image chargée n'est pas forcément peinte : seule la capture de l'écran le prouve.
const paintedThumbnails = async (page) => {
  const picture = adb('exec-out', 'screencap', '-p').toString('base64');
  return page.evaluate(async (encoded) => {
    const bitmap = await createImageBitmap(new Blob([Uint8Array.from(atob(encoded), (char) => char.charCodeAt(0))]));
    const context = new OffscreenCanvas(bitmap.width, bitmap.height).getContext('2d');
    context.drawImage(bitmap, 0, 0);
    return [...document.querySelectorAll('.row .thumb')].slice(0, 6).map((image) => {
      const { x, y, width, height } = image.getBoundingClientRect();
      const area = [x + 8, y + 8, width - 16, height - 16].map((value) => Math.round(value * devicePixelRatio));
      const { data } = context.getImageData(...area);
      const colors = new Set();
      for (let at = 0; at < data.length; at += 4) colors.add((data[at] << 16) | (data[at + 1] << 8) | data[at + 2]);
      return { colors: colors.size, loaded: image.complete, width: image.naturalWidth, src: image.src.slice(0, 24) };
    });
  }, picture);
};
// Les tâches de InboxJob.java.
const FOLLOW = 2;
const CHECK = 3;
const jobOf = (id) => shell(`cmd jobscheduler get-job-state ${APP} ${id} 2>&1 || true`).trim();
const jobState = () => shell(`dumpsys jobscheduler ${APP} | grep -E "JOB #|Num failures|Run time|Ready:|START|STOP" || true`);
// Un travail interrompu par l'arrêt de l'app est replanifié par Android : l'ordre de l'exécuter
// tout de suite se perd s'il tombe à ce moment. Il est donc répété, sans quoi il faut attendre 30 s.
const deliveredByAndroid = async () => {
  const since = Date.now();
  let arrived = false;
  const message = relay.next(9).finally(() => (arrived = true));
  while (!arrived) {
    console.log(`  ${Date.now() - since} ms : ${shell(`cmd jobscheduler run -f ${APP} 1 2>&1 || true`).trim()}`);
    await Promise.race([message.catch(() => {}), pause(4_000)]);
    if (!arrived) console.log(jobState(), 'processus :', shell(`pidof ${APP} || true`).trim() || 'aucun');
  }
  console.log(`  reçu après ${Date.now() - since} ms`);
  if (Date.now() - since > 6_000) console.log(shell(`logcat -d -v time -t 400 | grep -E "${APP}|JobScheduler|JobServiceContext" | cut -c1-220 | tail -40`));
  return message;
};
// Un vrai toucher : Android n'ouvre pas toujours le clavier pour un clic simulé dans la page.
const centerOf = (locator) =>
  locator.evaluate((node) => {
    const { x, y, width, height } = node.getBoundingClientRect();
    return [x + width / 2, y + height / 2].map((value) => Math.round(value * devicePixelRatio)).join(' ');
  });
const tap = async (locator) => shell(`input tap ${await centerOf(locator)}`);
const press = async (locator) => {
  const point = await centerOf(locator);
  shell(`input swipe ${point} ${point} 900`);
};
const step = (name) => console.log(`- ${name}`);

const entryOf = (reel, rank) => ({
  id: rank.toString(16).padStart(32, '0'),
  capture_id: `capture-${rank}`,
  url: `https://www.instagram.com/reel/${reel.post}/`,
  platform: 'instagram',
  handle: reel.handle,
  added_at: Math.floor(Date.now() / 1000 - reel.ago * 86_400),
  captured_at: 0,
  title: reel.title ?? reel.caption.split('\n')[0],
  theme: reel.theme ?? 'Autre',
  described: Boolean(reel.summary),
  summary: reel.summary,
  points: reel.points ?? [],
  tools: reel.tools?.join(', '),
  visual: reel.visual,
  caption: reel.caption,
  transcript: reel.transcript,
  duration_secs: reel.duration,
  media: [{ artifact_id: 'media-0', mime: reel.duration ? 'video/mp4' : 'image/jpeg' }],
  has_thumbnail: true,
  statements: [{ id: 'description-visuel', text: reel.visual ?? reel.caption, origin: 'visual' }],
  search_terms: reel.terms ?? [],
});

mkdirSync(screenshots, { recursive: true });
const browser = await chromium.launch({ channel: process.env.PLAYWRIGHT_CHANNEL });
const images = await drawScreens(browser);
await browser.close();

const relay = await startRelay();
adb('reverse', `tcp:${new URL(relay.origin).port}`, `tcp:${new URL(relay.origin).port}`);
adb('install', '-r', apk);
shell('settings put secure show_ime_with_hard_keyboard 1');
// Un émulateur lent affiche « l'interface du système ne répond pas » par-dessus Mnésie.
shell('settings put global hide_error_dialogs 1');
let device;
// Une connexion neuve à chaque démarrage : l'ancienne garde la page du processus arrêté.
const openPage = async () => {
  await device?.close();
  [device] = await _android.devices();
  const view = await device.webView({ pkg: APP }, { timeout: 20_000 });
  const page = await view.page();
  page.setDefaultTimeout(15_000);
  return page;
};

try {
  step('Mnésie est proposée pour un partage de texte');
  assert.match(shell('cmd package query-activities --brief -a android.intent.action.SEND -t text/plain'), /dev\.niddam\.mnesie/);

  step('la caméra du scan démarre, puis le lien collé relie le téléphone');
  shell(`pm grant ${APP} android.permission.CAMERA`);
  shell(`am start -W -n ${ACTIVITY}`);
  let page = await openPage();
  await page.getByRole('heading', { name: 'Relie cet appareil à ton PC' }).waitFor();
  await screenshot('1-appairage');
  await page.getByRole('button', { name: 'Scanner le QR code' }).click();
  await page.waitForFunction(() => document.querySelector('video').videoWidth > 0);
  await page.getByLabel('Ou colle le lien').fill(await relay.pair('s22'));
  await page.getByRole('button', { name: 'Relier' }).click();
  await page.getByText('En attente de ton PC').waitFor();

  step('un lien scanné avec l’appareil photo demande un accord, puis relie');
  const scan = async (command) => {
    shell('input keyevent HOME');
    await until("l'accueil est devant", () => !isInFront());
    shell(`am start -W ${command}`);
    await until('la demande est à l’écran', () => dialog().includes('Changer de PC'));
  };
  const dialog = () => {
    shell('uiautomator dump /sdcard/window.xml >/dev/null 2>&1 || true');
    return shell('cat /sdcard/window.xml 2>/dev/null || true');
  };
  const choose = async (label) => {
    const [, left, top, right, bottom] = new RegExp(`text="${label}"[^>]*bounds="\\[(\\d+),(\\d+)\\]\\[(\\d+),(\\d+)\\]"`, 'i').exec(dialog()).map(Number);
    shell(`input tap ${Math.round((left + right) / 2)} ${Math.round((top + bottom) / 2)}`);
  };
  const paired = () => shell(`run-as ${APP} cat shared_prefs/relay.xml`);
  const before = paired();
  const scanned = await relay.pair('tablette');
  const byPage = `-a android.intent.action.VIEW -c android.intent.category.BROWSABLE -d mnesie://relier/ --es link '${scanned}' -p ${APP}`;
  await scan(byPage);
  await screenshot('12-demande-de-liaison');
  await choose('Annuler');
  assert.equal(paired(), before, 'un refus ne change rien');
  await scan(byPage);
  await choose('Relier');
  await until('la nouvelle clé est gardée', () => paired().includes(scanned.split('.')[2]));
  await page.getByText('En attente de ton PC').waitFor();
  // Le relais du projet : Android donne ce lien à l'app une fois le domaine vérifié.
  assert.match(shell(`cmd package query-activities --brief -a android.intent.action.VIEW -c android.intent.category.BROWSABLE -d 'https://app-mnesie.benjamin-niddam.dev/#pair=v1'`), /dev\.niddam\.mnesie/);

  step('les fiches arrivent, et un lien Instagram sort de l’app');
  const entries = REELS.map(entryOf);
  for (const [rank, entry] of entries.entries()) {
    const known = { record_id: entry.id, updated_at: new Date().toISOString() };
    await relay.send('tablette', { type: 'record', ...known, record: entry });
    await relay.send('tablette', { type: 'thumbnail', ...known, mime: 'image/jpeg', data: images[REELS[rank].screen].toString('base64') });
  }
  await page.waitForFunction((count) => document.querySelectorAll('.row').length === count, entries.length);
  await page.waitForFunction(() => [...document.querySelectorAll('.row img')].slice(0, 6).every((image) => image.naturalWidth > 0));
  let painted;
  const since = Date.now();
  await until('les vignettes sont peintes', async () => {
    painted = await paintedThumbnails(page);
    return painted.every(({ colors }) => colors > 8);
  }).catch(async (error) => {
    await screenshot('2-bibliotheque');
    throw new Error(JSON.stringify(painted), { cause: error });
  });
  console.log(`  vignettes peintes après ${Date.now() - since} ms`);
  await screenshot('2-bibliotheque');
  await page.locator('.row').first().click();
  await page.locator('.card h2').waitFor();
  await screenshot('3-fiche');
  // Un vrai toucher : Android n'accepte de copier que pour l'app au premier plan.
  await tap(page.locator('.deck').getByRole('button', { name: 'Copier pour Claude' }));
  await page.locator('.deck .tick').waitFor();
  await screenshot('10-fiche-copiee');
  await page.getByRole('link', { name: 'Voir sur Instagram' }).first().dispatchEvent('click');
  await until('Instagram ou le navigateur est devant', () => !isInFront());
  // Chrome ouvre encore son écran d'accueil et repasserait devant.
  shell('am force-stop com.android.chrome');
  shell(`am start -W -n ${ACTIVITY}`);
  await until('Mnésie est revenue devant', isInFront);
  await page.waitForFunction(() => document.hasFocus());
  shell('input keyevent BACK');
  await page.locator('.row').first().waitFor();

  step('un appui long ouvre les actions, et le geste retour les referme');
  await press(page.locator('.row').first());
  await page.locator('.choices').waitFor();
  await screenshot('11-appui-long');
  shell('input keyevent BACK');
  await page.locator('.choices').waitFor({ state: 'detached' });
  await page.locator('.row').first().waitFor();

  step('la recherche s’ouvre au-dessus du clavier, et le geste retour la referme');
  const full = await page.evaluate(() => innerHeight);
  await tap(page.locator('.dock .find'));
  await page.waitForFunction(() => document.activeElement.id === 'query');
  await until('le clavier de la recherche est ouvert', () => page.evaluate((before) => innerHeight < before - 100, full));
  await screenshot('8-recherche');
  await page.getByRole('link', { name: 'Fermer' }).click();
  await page.locator('.dock').waitFor();
  await page.waitForFunction(() => document.body.children.length === 1);
  await until('le clavier est refermé', () => page.evaluate((before) => innerHeight === before, full));
  await tap(page.locator('.dock .find'));
  await until('le clavier de la recherche est rouvert', () => page.evaluate((before) => innerHeight < before - 100, full));
  shell('input keyevent BACK');
  await until('le premier retour ferme le clavier', () => page.evaluate((before) => innerHeight === before, full));
  // Juste après l'ouverture du clavier, Android donne parfois ce premier retour à l'app.
  if (await page.evaluate(() => location.hash.startsWith('#/recherche'))) shell('input keyevent BACK');
  await page.locator('.dock').waitFor();
  await page.waitForFunction(() => document.body.children.length === 1);
  await screenshot('9-retour-de-recherche');

  step('le + ouvre la feuille d’ajout, et le geste retour la referme');
  await tap(page.locator('.dock .plus'));
  await page.waitForFunction(() => document.activeElement.id === 'link');
  await until('le clavier de l’ajout est ouvert', () => page.evaluate((before) => innerHeight < before - 100, full));
  await screenshot('10-ajout');
  shell('input keyevent BACK');
  // Le premier geste retour peut ne refermer que le clavier.
  await pause(700);
  if (await page.locator('.adding').count()) shell('input keyevent BACK');
  await page.locator('.adding').waitFor({ state: 'detached' });
  await page.waitForFunction(() => document.body.children.length === 1);

  step('le geste retour quitte l’app sans rouvrir la page d’avant l’appairage');
  for (let attempt = 0; attempt < 20 && isInFront(); attempt += 1) {
    shell('input keyevent BACK');
    await pause(700);
  }
  assert.ok(!isInFront(), "l'app est passée derrière");
  assert.doesNotMatch(await page.evaluate(() => location.href), /mnesie\.invalid|chrome-error/);
  shell(`am start -W -n ${ACTIVITY}`);
  await until('Mnésie est revenue devant', isInFront);
  await page.locator('.dock').waitFor();

  step('sans relais, un partage est gardé et rend la main');
  await relay.down();
  shell('input keyevent HOME');
  await until("l'accueil est devant", () => !isInFront());
  shell(`am start -W -a android.intent.action.SEND -t text/plain --es android.intent.extra.TEXT ${LINK} -n ${ACTIVITY}`);
  await page.getByText('Envoyé à Mnésie').waitFor();
  await screenshot('4-partage');
  const height = await page.evaluate(() => innerHeight);
  await tap(page.getByRole('textbox'));
  await until('le clavier est ouvert', () => page.evaluate((before) => innerHeight < before - 100, height));
  await page.getByRole('button', { name: 'Terminé' }).click({ trial: true });
  await screenshot('5-clavier');
  await page.getByRole('textbox').fill('Pour ma page de tarifs');
  await page.getByRole('button', { name: 'Terminé' }).click();
  await until('Mnésie passe derrière', () => !isInFront());

  step('Android envoie le partage et sa note, app fermée');
  await kill();
  assert.equal(shell(`run-as ${APP} ls files/outbox`).trim().split('\n').length, 2, 'le partage et sa note sont écrits sur le téléphone');
  await relay.up();
  const share = await deliveredByAndroid();
  assert.deepEqual([share.type, share.text], ['share', LINK]);
  const note = await relay.next();
  assert.deepEqual([note.type, note.share_id, note.note], ['annotate', share.id, 'Pour ma page de tarifs']);

  step('un partage reçu app fermée arrive aussi');
  await kill();
  shell(`am start -W -a android.intent.action.SEND -t text/plain --es android.intent.extra.TEXT ${LINK}deux -n ${ACTIVITY}`);
  const second = await relay.next();
  assert.equal(second.text, `${LINK}deux`);

  step('une longue note défile, clavier ouvert, sur tous les écrans');
  page = await openPage();
  const field = page.getByRole('textbox');
  let written = 'Montrer des produits comme celui-ci. '.repeat(30).trim();
  await field.fill(written);
  // [DEBUG-k7]
  await page.evaluate(() => {
    window.seen = [];
    const log = (what) => window.seen.push(`${new Date().toISOString().slice(17, 23)} ${what} ${document.visibilityState} ${document.querySelector('.sheet textarea')?.value.length}`);
    for (const name of ['visibilitychange', 'freeze', 'resume']) document.addEventListener(name, () => log(name), true);
    for (const name of ['pagehide', 'hashchange', 'blur', 'focus', 'mnesie-share']) window.addEventListener(name, () => log(name), true);
    const put = IDBObjectStore.prototype.put;
    IDBObjectStore.prototype.put = function (...args) { log(`put ${this.name}`); return put.apply(this, args); };
  });
  const seen = async (when) => console.log('[DEBUG-k7]', when, new Date().toISOString().slice(17, 23), await Promise.race([page.evaluate(() => JSON.stringify(window.seen.splice(0))), pause(5_000).then(() => 'page muette')]));
  const isKeyboardOpen = () => /mInputShown=true/.test(shell('dumpsys input_method'));
  // Les captures d'écran ne disent pas pourquoi le curseur est caché : ces mesures, si.
  const measures = () =>
    field.evaluate((node) => {
      const edges = ({ top, bottom }) => [top, bottom].map(Math.round);
      const { style } = document.documentElement;
      return JSON.stringify({
        page: [innerWidth, innerHeight],
        bars: ['--top', '--bottom', '--keyboard'].map((name) => style.getPropertyValue(name)),
        sheet: edges(node.closest('.sheet').getBoundingClientRect()),
        note: edges(node.getBoundingClientRect()),
        text: [node.scrollTop, node.clientHeight, node.scrollHeight].map(Math.round),
      });
    });
  const layouts = {
    portrait: [],
    'grand-texte': ['settings put system font_scale 1.5'],
    'petit-ecran': ['wm size 720x1280', 'wm density 320'],
    paysage: ['wm size reset', 'wm density reset', 'settings put system font_scale 1.0', 'settings put system accelerometer_rotation 0', 'settings put system user_rotation 1'],
  };
  for (const [name, commands] of Object.entries(layouts)) {
    commands.forEach(shell);
    await pause(2_000);
    if (!isKeyboardOpen()) {
      // Toucher la fin de la dernière ligne y met le curseur : le clavier ne doit pas le recouvrir.
      const point = await field.evaluate((node) => {
        node.scrollTop = node.scrollHeight;
        node.scrollIntoView({ block: 'nearest' });
        const { right, bottom } = node.getBoundingClientRect();
        return [right - 24, bottom - 22].map((value) => Math.round(value * devicePixelRatio)).join(' ');
      });
      shell(`input tap ${point}`);
      await until(`le clavier est ouvert, ${name}`, isKeyboardOpen);
      await pause(1_000);
      assert.ok(await isCaretVisible(field), `le curseur reste visible quand le clavier s'ouvre, ${name} : ${await measures()}`);
    }
    shell('input keyevent KEYCODE_MOVE_END');
    shell('input text x');
    written += 'x';
    await until(`la frappe arrive, ${name}`, async () => (await field.inputValue()) === written);
    await screenshot(`14-note-longue-${name}`);
    await seen(name);
    console.log(`  ${name} : ${await measures()}`);
    assert.ok(await isCaretVisible(field), `le curseur est visible, ${name} : ${await measures()}`);
    assert.deepEqual(await outOfReach(page), [], name);
  }
  shell('settings put system user_rotation 0');
  await pause(2_000);
  assert.equal(await field.inputValue(), written, 'la rotation garde la note');

  step('la note en cours part en entier quand on quitte l’app sans « Terminé »');
  await seen('avant HOME');
  shell('input keyevent HOME');
  for (const wait of [500, 2_000, 5_000]) {
    await pause(wait);
    await seen(`après HOME, devant : ${isInFront()}, file : ${shell(`run-as ${APP} ls files/outbox`).trim()}`);
  }
  // Changer la taille de l'écran cache un instant l'app, qui envoie alors la note déjà écrite.
  let unfinished;
  do {
    unfinished = await deliveredByAndroid();
    console.log(`  note de ${unfinished.note?.length} caractères sur ${written.length}`);
    assert.deepEqual([unfinished.type, unfinished.share_id], ['annotate', second.id]);
  } while (unfinished.note !== written);

  step('la fiche arrive app fermée, téléphone en veille profonde');
  const received = (what) => until(what, () => relay.waiting('tablette') === 0);
  const sendRecord = async (post, title) => {
    const entry = { ...entries[0], id: createHash('sha256').update(post).digest('hex').slice(0, 32), url: `https://www.instagram.com/reel/${post}/`, title, added_at: Math.floor(Date.now() / 1000) };
    await relay.send('tablette', { type: 'record', record_id: entry.id, updated_at: new Date().toISOString(), record: entry });
    return entry.id;
  };
  shell(`am start -W -a android.intent.action.SEND -t text/plain --es android.intent.extra.TEXT ${LINK}trois -n ${ACTIVITY}`);
  const followed = await relay.next();
  assert.equal(followed.text, `${LINK}trois`);
  const status = (state, more, id = followed.id) => relay.send('tablette', { type: 'share_status', share_id: id, state, updated_at: new Date().toISOString(), ...more });
  // Sans réponse du PC, l'app attendrait aussi les partages précédents.
  for (const { id } of [share, second]) await status('done', {}, id);
  // Débranché, Android applique ses limites de veille.
  shell('dumpsys battery unplug');
  shell('input keyevent HOME');
  await until("l'accueil est devant", () => !isInFront());
  await until('la réception a commencé', () => /active/.test(jobOf(FOLLOW)));
  shell('input keyevent SLEEP');
  shell('dumpsys deviceidle force-idle');
  assert.match(shell('dumpsys deviceidle get deep'), /IDLE/);
  const shared = Date.now();
  await status('running');
  await received("l'état du partage est reçu en veille");
  await status('done', { record_id: await sendRecord('ENVEILLE', 'Reçue en veille') });
  await received('la fiche est reçue en veille');
  console.log(`  reçue après ${Date.now() - shared} ms, état : ${jobOf(FOLLOW)}`);
  await until("la réception s'arrête une fois la fiche arrivée", () => /unknown/.test(jobOf(FOLLOW)));
  assert.ok(!isInFront(), "l'app est restée fermée");
  shell('dumpsys deviceidle unforce');
  shell('dumpsys battery reset');
  shell('input keyevent WAKEUP');
  shell('wm dismiss-keyguard');

  step('la vérification régulière reçoit une fiche ajoutée plus tard, après un arrêt de l’app');
  await kill();
  await sendRecord('PLUSTARD', 'Reçue plus tard');
  // L'arrêt de l'app peut faire perdre l'ordre, comme pour `deliveredByAndroid`.
  for (let attempt = 0; attempt < 4 && relay.waiting('tablette') > 0; attempt += 1) {
    shell(`cmd jobscheduler run -f ${APP} ${CHECK}`);
    await Promise.race([received('la fiche ajoutée plus tard est reçue').catch(() => {}), pause(4_000)]);
  }
  await received('la fiche ajoutée plus tard est reçue');
  assert.ok(!isInFront(), "l'app est restée fermée");
  await relay.down();
  shell(`am start -W -n ${ACTIVITY}`);
  page = await openPage();
  for (const title of ['Reçue en veille', 'Reçue plus tard']) await page.locator('.row', { hasText: title }).first().waitFor();
  await screenshot('13-recues-app-fermee');
  await relay.up();

  step('un PDF partagé depuis une autre app arrive entier, en deux morceaux');
  const pdf = Buffer.concat([Buffer.from('%PDF-1.4\n'), randomBytes(2 ** 20 + 5_000)]);
  const local = join(screenshots, 'guide.pdf');
  writeFileSync(local, pdf);
  adb('push', local, '/sdcard/Download/guide.pdf');
  rmSync(local);
  shell('content call --uri content://media/ --method scan_volume --arg external_primary');
  const [, media] = /_id=(\d+)/.exec(shell(`content query --uri content://media/external/file --projection _id --where "_display_name='guide.pdf'"`)) ?? [];
  assert.ok(media, 'le PDF est dans la médiathèque');
  const uri = `content://media/external/file/${media}`;
  // `am` n'accorde l'accès qu'au fichier donné par `-d` ; une vraie app l'accorde aussi au partage.
  shell(`am start -W -a android.intent.action.SEND -d ${uri} -t application/pdf --eu android.intent.extra.STREAM ${uri} --grant-read-uri-permission -n ${ACTIVITY}`);
  const content = [];
  let file = await relay.next();
  for (; file.type === 'share_part'; file = await relay.next()) content.push(Buffer.from(file.data, 'base64'));
  assert.deepEqual([file.type, file.name, file.mime, file.size, file.parts], ['share_file', 'guide.pdf', 'application/pdf', pdf.length, 2]);
  assert.ok(Buffer.concat(content).equals(pdf), 'le PDF reçu est identique');
  assert.equal(file.sha256, createHash('sha256').update(pdf).digest('hex'));

  // Le relais a le fichier avant que l'app ne l'ait noté : arrêtée entre les deux, elle le
  // renverrait au retour du réseau.
  page = await openPage();
  await until("l'app sait que le PDF est parti", () =>
    page.evaluate(
      () =>
        new Promise((done, failed) => {
          const opening = indexedDB.open('mnesie');
          opening.onerror = () => failed(opening.error);
          opening.onsuccess = () => {
            const counting = opening.result.transaction('outbox').objectStore('outbox').count();
            counting.onerror = () => failed(counting.error);
            counting.onsuccess = () => {
              opening.result.close();
              done(counting.result === 0);
            };
          };
        }),
    ),
  );

  step('les fiches restent consultables sans relais');
  await relay.down();
  shell(`am force-stop ${APP}`);
  shell(`am start -W -n ${ACTIVITY}`);
  page = await openPage();
  await page.locator('.row').first().waitFor();
  await page.locator('.synced', { hasText: 'Hors ligne' }).waitFor();
  await page.locator('.banner.only-phone').last().click();
  await page.getByText('En attente du PC').first().waitFor();
  await screenshot('6-envois-hors-ligne');
  await page.goBack();
  await page.locator('.adding').waitFor({ state: 'detached' });
  await page.locator('.row').first().click();
  await screenshot('7-fiche-hors-ligne');
  await relay.up();
  assert.doesNotMatch(shell('logcat -d chromium:I *:S'), /Refused to load/, "l'app a le droit de charger toutes ses images");
  console.log('Tout passe.');
} catch (error) {
  await screenshot('echec');
  await openPage()
    .then((page) => page.evaluate(() => `${location.hash}\n${document.body.innerText}`))
    .then(console.error, () => {});
  console.error(shell('dumpsys activity activities | grep -E "ResumedActivity|mCurrentFocus"'));
  console.error(jobState());
  console.error(shell('logcat -d -t 300 AndroidRuntime:E chromium:I System.err:W ActivityTaskManager:W UriGrantsManagerService:W *:S'));
  throw error;
} finally {
  await device?.close();
  await relay.down().catch(() => {});
}
process.exit();
