// La recherche de l'app et celle de `mnesie knowledge search` rendent les mêmes
// posts, dans le même ordre, pour les mêmes raisons.
// Lancer avec `mnesie-app-test`, après `cargo build`.
import assert from 'node:assert/strict';
import { execFile, execFileSync, spawn } from 'node:child_process';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { after, before, test } from 'node:test';
import { promisify } from 'node:util';
import { STOP_WORDS, buildIndex, search } from '../search.js';
import { REELS, ownModel, writeLibrary } from './demo.mjs';

const run = promisify(execFile);
const MNESIE = resolve(process.env.MNESIE_BIN ?? 'target/debug/mnesie');
const PORT = 8452;
const home = mkdtempSync(join(tmpdir(), 'mnesie-search-'));
const env = { ...process.env, XDG_DATA_HOME: join(home, 'data'), XDG_CACHE_HOME: join(home, 'cache'), XDG_CONFIG_HOME: join(home, 'config') };
const images = Object.fromEntries(REELS.map(({ screen }) => [screen, Buffer.from(screen)]));

// Tirage reproductible, pour que l'échec d'une Requête se rejoue.
const random = (seed) => () => {
  seed = (seed * 1_103_515_245 + 12_345) % 2_147_483_648;
  return seed / 2_147_483_648;
};
const draw = random(7);
const words = [...new Set(REELS.flatMap((reel) => `${reel.caption} ${reel.transcript ?? ''} ${reel.visual ?? ''} ${(reel.terms ?? []).join(' ')}`.toLowerCase().match(/[\p{L}\d]+/gu)))];
const pick = () => words[Math.floor(draw() ** 1.6 * words.length)];
const text = (longest) => Array.from({ length: 3 + Math.floor(draw() * longest) }, pick).join(' ');

let server;
let index;
const library = async () => (await (await fetch(`http://localhost:${PORT}/api/library`)).json()).entries;
const ask = async (query) => JSON.parse((await run(MNESIE, ['knowledge', 'search', query, '--limit', '20'], { env })).stdout).results;

before(async () => {
  ownModel(env.XDG_CONFIG_HOME);
  const reels = Array.from({ length: 60 }, (_, rank) => ({
    ...REELS[0], post: `RANDOM${rank}`, video: false, ago: rank, title: text(5), caption: text(40), transcript: text(300), summary: text(20), points: [text(8), text(8)], visual: text(20), tools: [], terms: [text(2), text(2)],
    handle: `${pick()}.${pick()}`, ocr: rank % 3 ? undefined : text(30),
  }));
  writeLibrary(join(home, 'data'), images, [...REELS.map((reel) => ({ ...reel, video: false })), ...reels]);
  execFileSync(MNESIE, ['knowledge', 'index', 'rebuild'], { env });
  server = spawn(MNESIE, ['serve', '--port', String(PORT)], { env, stdio: ['ignore', 'pipe', 'inherit'] });
  await new Promise((ready, failed) => {
    server.stdout.once('data', ready);
    server.once('exit', (code) => failed(new Error(`mnesie serve s'est arrêté (${code})`)));
  });
  const entries = await library();
  assert.equal(entries.length, REELS.length + reels.length);
  // Une note change l'Index du PC sans autre commande.
  const annotate = (entry, note) =>
    fetch(`http://localhost:${PORT}/api/entries/${entry.id}`, { method: 'PUT', headers: { Origin: `http://localhost:${PORT}`, 'Content-Type': 'application/json' }, body: JSON.stringify({ note }) });
  assert.equal((await annotate(entries[3], 'Pour la refonte de Zanzibar, courbe violette')).status, 204);
  assert.equal((await annotate(entries[4], 'Zanzibar aussi')).status, 204);
  assert.equal((await annotate(entries[4], '')).status, 204);
  index = buildIndex(await library());
});

after(() => {
  server?.kill();
  rmSync(home, { recursive: true, force: true });
});

test('la recherche classe et explique comme `mnesie knowledge search`', async () => {
  const known = ['courbe violette', 'tableau de bord', 'Dashboards', 'ÉCRANS vides', 'premiers clients', 'de la', 'crêpes', 'crepe', "design avec l'IA", 'zzz', 'liste sombre avec des filets', 'studio nord', 'zanzibar', 'espacements', 'écart tuiles 12px', 'œil commencer', 'violette zzz yyy xxx www', 'violette courbe zzz yyy xxx',
    "j'avais gardé un truc avec une courbe violette parce que c'était trop beau", 'écran vide', 'tableaux de bords', 'courbes violettes', 'exemples de tableau de bord avec une courbe violette', 'crêpes du tableau de bord du tableau de bord', "euh le tableau de bord là que j'ai vu, avec l'AI", `violette courbe ${[...STOP_WORDS].join(' ')}`];
  const queries = [...known, ...Array.from({ length: 80 }, (_, rank) => [...Array.from({ length: 1 + Math.floor(draw() * 5) }, pick), ...(rank % 4 ? [] : ['zzz', 'yyy', 'xxx'])].join(' '))];
  const answers = new Map();
  const waiting = queries.values();
  const work = async () => {
    for (const query of waiting) answers.set(query, await ask(query));
  };
  await Promise.all(Array.from({ length: 4 }, work));
  for (const query of queries) {
    const expected = answers.get(query);
    const found = search(index, query, 20);
    assert.deepEqual(
      found.map(({ entry, match }) => `${entry.url} ${match.id}`),
      expected.map((result) => `${result.source.locator} ${result.statement_id}`),
      `Requête « ${query} »`,
    );
    found.forEach(({ score, why }, rank) => {
      const total = why.words.reduce((sum, { points }) => sum + points, why.phrase.points);
      assert.ok(Math.abs(total - score) < 1e-4, `« ${query} » : ${total} points pour ${score}`);
      const bare = ({ words, phrase, ...rest }) => ({ ...rest, phrase: phrase.found, words: words.map(({ points, ...one }) => one) });
      const reasons = expected[rank].why;
      assert.deepEqual(bare(why), bare(reasons), `Raisons de « ${query} »`);
      const points = (one) => [...one.words.map((each) => each.points), one.phrase.points];
      points(why).forEach((value, position) => assert.ok(Math.abs(value - points(reasons)[position]) < 1e-2));
    });
  }
});

test('un souvenir imprécis donne des posts, un seul mot commun sur trois n\'en donne pas', () => {
  const found = search(index, 'violette courbe zzz yyy xxx');
  assert.ok(found.length > 1);
  assert.ok(found.every(({ why }) => why.fallback));
  assert.deepEqual(found[0].why.missing, ['zzz', 'yyy', 'xxx']);

  assert.ok(search(index, 'violette zzz').length > 0);
  assert.deepEqual(search(index, 'violette zzz yyy'), []);
  assert.deepEqual(search(index, 'zzz'), []);
});

test('la note, le compte et le titre retrouvent un post et disent pourquoi', () => {
  const [noted, ...others] = search(index, 'zanzibar');
  assert.equal(others.length, 0, 'une note effacée ne répond plus');
  assert.equal(noted.match.origin, 'note');
  assert.deepEqual(noted.why.words[0].origins, ['note']);
  assert.ok(search(index, 'nord').some(({ entry }) => entry.handle === 'studio.nord'));
  const [titled] = search(index, 'kanban');
  assert.equal(titled.why.words[0].origins[0], 'title');
  assert.equal(titled.why.words[0].how, 'exact');
});

const card = (title, text) => ({ title, search_terms: [], statements: [{ id: 'point', text, origin: 'point' }], captured_at: 0 });

test('une phrase complète trouve comme ses mots-clés', () => {
  const charts = card('Bibliothèque de graphiques', 'Des courbes animées pour React');
  const talk = card('Comment parler à un client', "Je dis ce que j'ai fait, parce que c'était trop long et qu'ils étaient perdus");
  const others = ['Tarifs', 'Boutons', 'Polices', 'Couleurs'].map((title) => card(title, 'Un exemple de page'));
  const cards = buildIndex([talk, charts, ...others]);
  for (const query of ['graphiques animés', "des graphiques trop sympas parce qu'ils étaient animés", "euh j'avais gardé un truc là, avec des graphiques animés"]) {
    assert.equal(search(cards, query)[0].entry, charts, query);
  }
});

test('la fiche la plus proche du sujet passe devant, même avec moins de la moitié des mots', () => {
  const subject = card('Palettes de couleurs', 'Palettes de couleurs prêtes à copier');
  const vague = card('Méthode de travail', 'Ensemble, mettre au propre, garder, ranger');
  const others = Array.from({ length: 8 }, (_, rank) => card(`Article ${rank}`, 'Mettre, garder, ranger ensemble'));
  const [first] = search(buildIndex([vague, subject, ...others]), 'palettes couleurs mettre garder ranger ensemble');
  assert.equal(first.entry, subject);
  assert.ok(first.why.fallback);
});

test('deux mots qui se suivent comptent, même au milieu d\'une requête plus longue', () => {
  const together = card('Une bibliothèque', 'Elle dessine des graphiques animés pour le web');
  const apart = card('Une autre', 'Des graphiques pour le web, des boutons animés, des menus animés');
  const cards = buildIndex([apart, together, ...['Tarifs', 'Polices', 'Couleurs'].map((title) => card(title, 'Une page'))]);
  for (const query of ['graphiques animés', 'exemple de graphique animé', 'exemples de graphiques animés', 'un site avec des graphiques animés']) {
    const [first] = search(cards, query);
    assert.equal(first.entry, together, query);
    assert.ok(first.why.phrase.found);
  }
});

test("« j'ai » n'est pas « AI »", () => {
  const cards = buildIndex([card('AI agents', 'Build agents'), card('Cartes', 'Une carte du monde')]);
  assert.equal(search(cards, 'AI').length, 1);
  assert.deepEqual(search(cards, "j'ai vu une carte").map(({ entry }) => entry.title), ['Cartes']);
});

test('un choix écarte des fiches avant la coupe, sans changer les points', () => {
  const [first, second] = search(index, 'dashboard');
  const [next, ...rest] = search(index, 'dashboard', 1, (entry) => entry.id !== first.entry.id);

  assert.equal(next.entry.id, second.entry.id);
  assert.equal(next.score, second.score);
  assert.deepEqual(rest, []);
});

test('un mot du titre passe devant des mentions répétées', () => {
  const subject = card('Cinq palettes de couleurs', 'Chaque palette donne ses codes');
  const mention = card('Méthode de conception', 'Choisir les couleurs, tester les couleurs, documenter les couleurs');
  const others = ['Graphiques', 'Tarifs', 'Boutons'].map((title) => card(title, 'Un exemple de bibliothèque'));
  const [first, second] = search(buildIndex([mention, subject, ...others]), 'couleurs');
  assert.equal(first.entry, subject);
  assert.equal(second.entry, mention);
});
