// Écrit un Référentiel de reels inventés, pour les tests et les captures d'écran.
// Usage : node packages/interface/test/demo.mjs <dossier>
// Puis : XDG_DATA_HOME=<dossier> XDG_CONFIG_HOME=<dossier>/config mnesie serve
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { createRequire } from 'node:module';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';

const SCREENS = {
  kpi: '<b style="font-size:92px">48 210 €</b><small>+12,4 % ce mois</small><svg viewBox="0 0 400 150"><path d="M0 130C60 120 90 60 150 80S250 30 300 45 370 10 400 8" stroke="#9aa3f5" stroke-width="5" fill="none"/></svg><div class="r"><i>312</i><i>4,8 %</i><i>27 j</i></div>',
  liste: Array.from({ length: 9 }, (_, n) => `<p class="l"><u style="border-color:${n % 3 ? '#555b66' : '#9aa3f5'}"></u><s style="width:${190 + ((n * 47) % 120)}px"></s><em></em></p>`).join(''),
  prompt: '<code># design.md<br><br>couleurs<br>- fond : #0f1011<br>- accent : #9aa3f5<br><br>règles<br>- un seul accent<br>- filets fins</code>',
  kanban: `<div class="k">${[4, 2, 3].map((n) => `<div>${'<q></q>'.repeat(n)}</div>`).join('')}</div>`,
  clients: `<div class="g">${Array.from({ length: 15 }, (_, n) => `<u style="background:${n < 5 ? '#9aa3f5' : '#2c2f36'}"></u>`).join('')}</div>`,
  vide: '<div class="v"><small>Aucun projet pour le moment</small><button>Créer un projet</button></div>',
  graph: `<div class="b">${[90, 74, 61, 44, 30, 22].map((n, i) => `<u style="height:${n * 4}px;background:${i ? '#343841' : '#9aa3f5'}"></u>`).join('')}</div>`,
  crepes: '<b style="font-size:70px">Pâte à crêpes</b><small>250 g farine, 4 œufs, 50 cl lait</small>',
};

const STYLE = `<style>*{box-sizing:border-box}body{margin:0;width:540px;height:960px;background:#23262e;color:#f7f8f8;font:400 30px Inter,Arial;display:grid;place-items:center}
main{width:460px;min-height:620px;background:#0f1011;border:1px solid #313235;border-radius:24px;padding:40px 32px;display:flex;flex-direction:column;gap:26px;justify-content:center}
small{color:#8a8f98}.r{display:flex;gap:12px}.r i{flex:1;background:#191a1b;border-radius:12px;padding:18px;font-style:normal}.l{display:flex;gap:16px;align-items:center;margin:0}.l u{width:20px;height:20px;border:4px solid;border-radius:50%}.l s{height:12px;background:#c3c7cf;border-radius:6px}.l em{margin-left:auto;width:50px;height:10px;background:#3a3d44;border-radius:5px}
code{font:26px/42px monospace;color:#c3c7cf}.k{display:flex;gap:14px;align-items:flex-start}.k div{flex:1;display:flex;flex-direction:column;gap:12px}.k q{quotes:none;height:86px;background:#22242a;border-radius:10px}.g{display:grid;grid-template-columns:repeat(5,1fr);gap:16px}.g u{aspect-ratio:1;border-radius:50%}
.v{border:3px dashed #3a3d44;border-radius:18px;padding:60px 20px;text-align:center;display:grid;gap:30px}button{background:#5e6ad2;color:#fff;border:0;border-radius:12px;padding:18px;font:500 28px Inter}.b{display:flex;align-items:end;gap:16px;height:400px}.b u{flex:1;border-radius:8px 8px 0 0}</style>`;

const DAY = 86_400;

export const REELS = [
  { post: 'DEMO1', screen: 'kpi', ago: 0.02, theme: 'Dashboard', handle: 'studio.nord', duration: 42, video: true, frames: ['kpi', 'liste', 'graph', 'kanban', 'clients', 'vide'], title: 'Dashboard SaaS : une seule métrique en haut', summary: "Le dashboard montre un seul grand chiffre, sa courbe, puis trois indicateurs secondaires. L'auteur retire tout ce qui ne mène pas à une action.", points: ['Une métrique principale par écran.', 'La variation est à côté du chiffre, pas dessous.', 'Trois indicateurs secondaires au maximum.'], visual: 'Carte sombre, grand nombre en haut à gauche, courbe violette sur toute la largeur, trois tuiles alignées en bas.', tools: ['Recharts'], terms: ['tableau de bord', 'courbe violette', 'dark dashboard', 'kpi card'], caption: "Ton dashboard montre trop de choses. Commente DASH pour recevoir le modèle.\n\n#saas #dashboard", transcript: "Si tout est important sur ton dashboard, plus rien ne l'est. Regarde celui-ci : un chiffre, une courbe, et c'est tout. Les trois tuiles du bas répondent à la question suivante, jamais à la première. Et si une tuile ne change aucune décision, tu la retires. Fais l'exercice ce soir avec ton propre produit, tu vas en enlever la moitié." },
  { post: 'DEMO2', screen: 'liste', ago: 0.1, theme: 'Liste', handle: 'lea.interface', duration: 31, title: 'Listes denses : deux niveaux de gris suffisent', summary: 'Une liste reste lisible avec beaucoup de lignes si le titre est clair et le reste est gris. Les filets sont presque invisibles.', points: ['Titre en clair, métadonnées en gris.', "Une seule couleur, réservée à l'état."], visual: "Liste sombre, cercle d'état à gauche, titre, métadonnée alignée à droite, filets fins.", tools: [], terms: ['liste sombre', 'data table', 'dense list'], caption: 'Tes listes sont illisibles ? Le problème vient du contraste.', transcript: "Tu n'as pas besoin de plus d'espace, tu as besoin de moins de contrastes." },
  { post: 'DEMO3', screen: 'prompt', ago: 1.1, theme: "Design avec l'IA", handle: 'atelier.prompt', duration: 68, title: "Donner un design.md à l'IA avant de demander un écran", summary: "L'auteur écrit d'abord les couleurs, les tailles et les règles dans un fichier, puis demande un écran. Le résultat est plus cohérent.", points: ["Décrire les règles avant l'écran.", 'Corriger le fichier, pas chaque écran.'], visual: 'Éditeur de code sombre, fichier de règles à puces, puis un écran généré à côté.', tools: ['Claude Code', 'Figma'], terms: ["design avec l'IA", 'design system', 'prompt'], caption: 'Le fichier qui change tout.', transcript: 'Ne lui demande pas du beau, donne-lui des règles.' },
  { post: 'DEMO4', screen: 'kanban', ago: 1.3, theme: 'Liste', handle: 'lea.interface', images: 3, title: 'Kanban ou tableau : choisir selon la question posée', summary: 'Le kanban répond à « où en est-on ? », le tableau à « lequel choisir ? ». La même donnée est montrée dans les deux vues.', points: ['Kanban pour suivre un avancement.', 'Tableau pour comparer.'], visual: 'Trois colonnes de cartes compactes, puis la même donnée en tableau.', tools: [], terms: ['kanban board', 'vue tableau', 'liste sombre'], caption: 'Change de vue, pas de données.' },
  { post: 'DEMO5', screen: 'clients', ago: 6, theme: 'Conseil SaaS', handle: 'marc.construit', duration: 82, title: 'Trouver ses dix premiers clients sans publicité', summary: 'Dix conversations directes avec des personnes qui ont déjà le problème, avant toute page de vente.', points: ['Lister cinquante personnes précises.', 'Faire payer dès le début.'], visual: 'Grille de portraits, cinq mis en couleur.', tools: [], terms: ['premiers clients', 'first customers', 'prospection'], caption: 'Personne ne lit ta landing page.', transcript: 'Tes dix premiers clients ont un prénom.' },
  { post: 'DEMO6', screen: 'vide', ocr: 'Rien ici encore Ajouter un projet tella', ago: 9, theme: 'Interface', handle: 'lea.interface', duration: 26, title: 'État vide : montrer la prochaine action', summary: 'Un écran vide doit dire quoi faire, avec un seul bouton et un aperçu de ce qui apparaîtra.', points: ['Un seul bouton.', 'Montrer un aperçu du résultat.'], visual: 'Cadre en pointillés, phrase courte, bouton violet centré.', tools: [], terms: ['empty state', 'écran vide'], caption: 'Un écran vide est ton meilleur tutoriel.', transcript: 'Un écran vide est ton meilleur tutoriel.' },
  { post: 'DEMO7', screen: 'graph', ago: 40, theme: 'Dashboard', handle: 'studio.nord', duration: 39, frames: ['kpi', 'liste', 'graph'],
    detail: {
      sections: [
        { title: 'Hiérarchie', items: [
          { text: "Un seul chiffre domine l'écran, deux fois plus grand que les autres.", values: ['92 px', '48 px'], reason: "L'œil sait où commencer.", origin: 'written', frame: 2 },
          { text: 'La variation est à côté du chiffre.', values: ['+12,4 %'], reason: null, origin: null, frame: 4 },
        ] },
        { title: 'Espacements', items: [{ text: 'Le même écart sépare toutes les tuiles.', values: ['gap: 12px'], reason: null, origin: 'said', frame: null }] },
      ],
      screens: [{ text: '48 210 €\n+12,4 % ce mois\n312 | 4,8 % | 27 j', shows: 'Une carte avec un grand nombre et une courbe.', frame: 2 }],
      unspecified: ['La taille des titres sur mobile.'],
    }, title: 'Trois graphiques à éviter dans un dashboard', summary: 'Le camembert et les jauges cachent les écarts. Des barres triées répondent plus vite à la question.', points: ['Barres triées plutôt que camembert.', 'Pas de jauge pour un simple nombre.'], visual: 'Camembert et jauge barrés, histogramme avec une barre en couleur.', tools: ['Nivo'], terms: ['tableau de bord', 'bar chart', 'data visualization'], caption: 'Arrête les camemberts.', transcript: 'Un graphique doit répondre à une question.' },
  // Sans description du modèle : seule la légende est connue.
  { post: 'DEMO8', screen: 'crepes', garbled: 'Не матеріал малий алиатума тумака', ago: 41, handle: 'cuisine.rapide', images: 1, caption: 'La pâte à crêpes de ma grand-mère, sans grumeaux ! Laisse reposer une heure au frais avant de lancer la première.\n\n• 250 g de farine\n• 4 œufs' },
];

// Un profil : ses trois derniers posts, dont un déjà gardé (DEMO6).
export const PROFILE = {
  handle: 'lea.interface',
  title: "Léa Interface : écrans denses et états vides",
  summary: "Ce compte montre comment rendre une interface dense lisible. On y trouve des avant-après d'écrans, avec la règle appliquée.",
  points: ['Les listes : deux niveaux de gris et peu de filets.', 'Les états vides : une seule action, un aperçu du résultat.'],
  visual: 'Cartes sombres sur fond gris, un seul accent violet, texte court en haut de la couverture.',
  terms: ['designer interface', 'ui designer', 'avant après'],
  bio: 'Léa Interface\n\nJe rends tes écrans lisibles.\nUn avant-après par semaine.',
  posts: [
    { code: 'DEMO6', screen: 'vide', media_type: 2, caption: 'Un écran vide est ton meilleur tutoriel.' },
    { code: 'NEUF1', screen: 'kpi', media_type: 8, caption: 'Comment “KPI” and I’ll send you the file.\n\nUne carte, un chiffre. Voici comment choisir lequel garder quand tout semble important.' },
    { code: 'NEUF2', screen: 'graph', media_type: 1, caption: '' },
  ],
};

const sha256 = (data) => createHash('sha256').update(data).digest('hex');
const id = (kind, name) => `${kind}-${parseInt(sha256(name).slice(0, 12), 16)}`;

// Chaque image de `REELS`, rendue par le navigateur donné.
export const drawScreens = async (browser) => {
  const page = await browser.newPage({ viewport: { width: 540, height: 960 } });
  const images = {};
  for (const [name, content] of Object.entries(SCREENS)) {
    await page.setContent(`${STYLE}<main>${content}</main>`);
    images[name] = await page.screenshot({ type: 'jpeg', quality: 85 });
  }
  await page.close();
  return images;
};

const provider = { name: 'demo', version: '1', parameters: {}, dependencies: [] };
const snapshot = {
  duplicate_mode: 'reuse',
  limits: { max_depth: 2, max_sources: 50, max_download_bytes: 2 ** 31, max_disk_bytes: 10 * 2 ** 30, max_duration_secs: 1800, max_concurrency: 2 },
  allows_remote_calls: true,
  allowed_providers: ['ffmpeg', 'yt-dlp'],
};
const policy = { id: 'safe-web', version: 1, sha256: '0'.repeat(64), snapshot };

export const writeLibrary = (dataHome, images, reels = REELS) => {
  const root = join(dataHome, 'mnesie', 'v2');
  const now = Math.floor(Date.now() / 1000);
  mkdirSync(join(root, 'jobs'), { recursive: true });
  for (const reel of reels) {
    const url = `https://www.instagram.com/reel/${reel.post}/`;
    const captureId = id('capture', reel.capture ?? reel.post);
    const directory = join(root, 'captures', captureId);
    const at = Math.floor(now - reel.ago * DAY);
    const file = (path, data) => {
      mkdirSync(join(directory, path, '..'), { recursive: true });
      writeFileSync(join(directory, path), data);
      return { path, sha256: sha256(data), size_bytes: Buffer.byteLength(data), created_at: at };
    };
    const link = { kind: 'url', value: url };
    const metadata = file('proofs/instagram-metadata.json', JSON.stringify({ id: reel.post, duration: reel.unknown_duration ? null : (reel.duration ?? null) }));
    const proof = { ...metadata, artifact_id: 'proof-instagram-metadata', mime: 'application/json', locator: link };
    const extraction = (artifactId, data, mime, content) => ({ ...content, artifact_id: artifactId, mime, locator: link, provider, proof_artifact_id: proof.artifact_id });
    const image = images[reel.screen];
    const extractions = [extraction('extraction-caption', reel.caption, 'text/plain', file('extractions/caption.txt', reel.caption))];
    const artifacts = [];
    if (reel.duration) {
      let video = Buffer.from(reel.post);
      if (reel.video) {
        const still = join(dataHome, 'still.jpg');
        writeFileSync(still, image);
        execFileSync('ffmpeg', ['-v', 'error', '-y', '-loop', '1', '-i', still, '-t', '2', '-r', '10', '-c:v', 'libvpx', '-b:v', '200k', join(dataHome, 'demo.webm')]);
        video = readFileSync(join(dataHome, 'demo.webm'));
      }
      artifacts.push({ ...file('proofs/media-0.webm', video), artifact_id: 'media-0', mime: 'video/webm', locator: link, order: 0 });
      extractions.push(extraction('extraction-media-0-transcription', reel.transcript, 'text/plain', file('extractions/media-0/transcription.txt', reel.transcript)));
      extractions.push(extraction('extraction-media-0-frame-0001', image, 'image/jpeg', file('extractions/media-0/frames/0001.jpg', image)));
    }
    (reel.frames ?? []).forEach((screen, order) => {
      const name = String(order + 2).padStart(4, '0');
      const frame = extraction(`extraction-media-0-frame-${name}`, images[screen], 'image/jpeg', file(`extractions/media-0/frames/${name}.jpg`, images[screen]));
      extractions.push({ ...frame, proof_artifact_id: 'media-0', locator: { kind: 'media-timestamp', timestamps_secs: [(order + 1) * 6] } });
    });
    if (reel.garbled) extractions.push(extraction('extraction-media-0-uncertain-transcription', reel.garbled, 'text/plain', file('extractions/media-0/uncertain-transcription.txt', reel.garbled)));
    if (reel.ocr) extractions.push(extraction('extraction-media-0-frame-0001-ocr', reel.ocr, 'text/plain', file('extractions/ocr/0001.txt', reel.ocr)));
    for (let order = 0; order < (reel.images ?? 0); order += 1) {
      const data = order ? images[order === 1 ? 'liste' : 'graph'] : image;
      artifacts.push({ ...file(`proofs/media-${order}.jpg`, data), artifact_id: `media-${order}`, mime: 'image/jpeg', locator: link, order });
    }
    writeFileSync(
      join(directory, 'manifest.json'),
      JSON.stringify({
        format_version: 1,
        capture_id: captureId,
        source: { locator: url, sha256: sha256(url) },
        policy,
        published_at: at,
        proof,
        extractions,
        artifacts,
        remote_provenance: { requested_url: url, final_url: url, mime: 'application/json', sha256: proof.sha256, size_bytes: proof.size_bytes, redirect_chain: [url], canonical_url: url, platform: 'instagram', post_id: reel.post, author: reel.handle, account_handle: reel.handle, published_at: '20261201' },
      }),
    );
    writeFileSync(join(directory, 'ledger.jsonl'), '');
    writeCard({ reel, directory, captureId, extractions, at });
    if (reel.detail) {
      const image = (frame) => {
        const known = extractions.find(({ artifact_id: name }) => name === `extraction-media-0-frame-${String(frame).padStart(4, '0')}`);
        return known ? { capture_id: captureId, artifact_id: known.artifact_id, sha256: known.sha256, locator: known.locator } : null;
      };
      const sections = reel.detail.sections.map((section) => ({ ...section, items: section.items.map(({ frame, ...item }) => ({ ...item, image: image(frame) })) }));
      const screens = reel.detail.screens.map(({ frame, ...screen }) => ({ ...screen, image: image(frame) }));
      writeDerivative({ name: `${reel.post}-detail`, kind: 'detail', content: { format_version: 1, recipe: 'detail', detail: { ...reel.detail, sections, screens } }, directory, captureId, at });
    }
  }
};

/** Le profil de démonstration, comme `instagram_profile.rs` le publie. */
export const writeProfile = (dataHome, images, profile = PROFILE) => {
  const url = `https://www.instagram.com/${profile.handle}/`;
  const captureId = id('capture', profile.handle);
  const directory = join(dataHome, 'mnesie', 'v2', 'captures', captureId);
  const at = Math.floor(Date.now() / 1000) - 60;
  const link = { kind: 'url', value: url };
  const file = (path, data, artifactId, mime) => {
    mkdirSync(join(directory, path, '..'), { recursive: true });
    writeFileSync(join(directory, path), data);
    return { artifact_id: artifactId, path, mime, sha256: sha256(data), size_bytes: Buffer.byteLength(data), created_at: at, locator: link };
  };
  // Un `pk` commence par la date du média.
  const pk = (rank) => String((BigInt((at - rank * 3 * DAY) * 1000) - 1314220021721n) << 23n);
  const edges = profile.posts.map(({ code, media_type, caption }, rank) => ({ node: { pk: pk(rank), code, media_type, caption: { text: caption } } }));
  const metadata = JSON.stringify({ profile: { username: profile.handle }, timeline: { edges } });
  const proof = file('proofs/instagram-metadata.json', metadata, 'proof-instagram-metadata', 'application/json');
  const text = (artifactId, name, content) => ({ ...file(`extractions/${name}.txt`, content, artifactId, 'text/plain'), provider, proof_artifact_id: proof.artifact_id });
  const extractions = [text('extraction-caption', 'caption', profile.bio), text('extraction-posts', 'posts', profile.posts.map(({ caption }) => caption).join('\n\n'))];
  const artifacts = [
    { ...file('proofs/profile-picture.jpg', images.crepes, 'profile-picture', 'image/jpeg'), order: 0 },
    ...profile.posts.map(({ screen }, rank) => ({ ...file(`proofs/media-${rank}.jpg`, images[screen], `media-${rank}`, 'image/jpeg'), order: rank + 1 })),
  ];
  writeFileSync(
    join(directory, 'manifest.json'),
    JSON.stringify({
      format_version: 1,
      capture_id: captureId,
      source: { locator: url, sha256: sha256(url) },
      policy,
      published_at: at,
      proof,
      extractions,
      artifacts,
      remote_provenance: { requested_url: url, final_url: url, mime: 'application/json', sha256: proof.sha256, size_bytes: proof.size_bytes, redirect_chain: [url], canonical_url: url, platform: 'instagram', post_id: `@${profile.handle}`, author: 'Léa Interface', account_handle: profile.handle },
    }),
  );
  writeFileSync(join(directory, 'ledger.jsonl'), '');
  writeCard({ reel: { ...profile, post: profile.handle, theme: 'Interface', tools: [] }, directory, captureId, extractions, at });
};

const writeCard = ({ reel, directory, captureId, extractions, at }) => {
  const anchor = (artifactId) => {
    const known = extractions.find((extraction) => extraction.artifact_id === artifactId);
    return known ? [{ reference: { capture_id: captureId, artifact_id: artifactId, sha256: known.sha256, locator: known.locator } }] : [];
  };
  const described = reel.summary
    ? [
        ['description-resume', reel.summary],
        ...reel.points.map((point, rank) => [`description-point-${rank + 1}`, point]),
        ...(reel.tools.length ? [['description-outils', `Outils cités : ${reel.tools.join(', ')}`]] : []),
        ['description-visuel', reel.visual],
      ].map(([statement, text]) => ({ id: statement, kind: 'observation', text, anchors: anchor('extraction-caption') }))
    : [];
  const quoted = [
    ['statement-1', reel.caption, 'extraction-caption'],
    ['statement-2', reel.transcript, 'extraction-media-0-transcription'],
    ['statement-3', reel.ocr, 'extraction-media-0-frame-0001-ocr'],
  ]
    .filter(([, text]) => text)
    .map(([statement, text, artifact]) => ({ id: statement, kind: 'attributed-declaration', text: `La Source indique : ${text.replace(/\s+/g, ' ')}`, anchors: anchor(artifact) }));
  const content = {
    format_version: 1,
    recipe: 'knowledge-card',
    knowledge_core: { coverage: [], statements: [...described, ...quoted], search_terms: reel.terms ?? [], ...(reel.title && { title: reel.title, theme: reel.theme }) },
  };
  writeDerivative({ name: reel.capture ?? reel.post, kind: 'knowledge-card', content, directory, captureId, at });
};

const writeDerivative = ({ name, kind, content: output, directory, captureId, at }) => {
  const content = JSON.stringify(output);
  const deriveId = id('derive', name);
  const path = `derivatives/${deriveId}/content`;
  mkdirSync(join(directory, 'derivatives', deriveId), { recursive: true });
  writeFileSync(join(directory, path), content);
  const artifact = { artifact_id: `${deriveId}-content`, path, mime: 'application/json', sha256: sha256(content), size_bytes: Buffer.byteLength(content), locator: null, created_at: at };
  writeFileSync(
    join(directory, 'derivatives', deriveId, 'manifest.json'),
    JSON.stringify({
      derive_id: deriveId,
      capture_id: captureId,
      job_id: id('job', name),
      recipe: { kind, target: { kind: 'capture', capture_id: captureId } },
      provider,
      inputs: [],
      artifact,
      reference: { capture_id: captureId, artifact_id: artifact.artifact_id, sha256: artifact.sha256, locator: null },
      capability: { name: 'derive', state: 'succeeded', provider, error: null },
      created_at: at,
    }),
  );
};

// Un lot par Envoi, comme `knowledge batch --source`.
export const writeSends = (dataHome, worker = process.pid) => {
  const now = Math.floor(Date.now() / 1000);
  const jobs = join(dataHome, 'mnesie', 'v2', 'jobs');
  const base = { policy, capture_id: null, error: null };
  const batch = (name, url, ago, state, item) => {
    const job = { ...base, job_id: id('job', name), state, source: 'knowledge-batch', operation: { kind: 'knowledge_batch', sources: [url], derive_policy: base.policy, provider: 'mnesie-remote-derive' }, created_at: now - ago, updated_at: now - ago, worker_pid: item || state !== 'running' ? null : worker, batch_items: item ? [{ source: url, capture_job_id: null, capture_id: null, derive_job_id: null, derive_id: null, reference: null, error: null, ...item }] : [] };
    writeFileSync(join(jobs, `${job.job_id}.json`), JSON.stringify(job));
    return job;
  };
  const link = (post) => `https://www.instagram.com/reel/${post}/`;
  batch('sending-1', link('EXEMPLE9'), 5, 'running');
  const describing = batch('sending-2', link('EXEMPLE10'), 130, 'running');
  const capture = { ...base, job_id: id('job', 'capture-2'), state: 'succeeded', source: link('EXEMPLE10'), operation: { kind: 'capture' }, created_at: describing.created_at, updated_at: now, worker_pid: null, capture_id: id('capture', 'EXEMPLE10') };
  writeFileSync(join(jobs, `${capture.job_id}.json`), JSON.stringify(capture));
  batch('sending-3', link('EXEMPLE11'), 840, 'partial', { error: { code: 'invalid_request', message: 'yt-dlp Instagram metadata extraction failed: This post is private', capability: null } });
  for (const [rank, post] of ['DEMO1', 'DEMO2'].entries()) {
    const captureId = id('capture', post);
    batch(`sent-${post}`, link(post), 1700 + rank * 7000, 'succeeded', { capture_id: captureId, reference: { capture_id: captureId, artifact_id: 'card', sha256: '0'.repeat(64), locator: null } });
  }
};

/** Un autre Modèle que celui de Mnésie dans la configuration : rien n'est téléchargé pendant un test. */
export const ownModel = (config) => {
  mkdirSync(join(config, 'mnesie'), { recursive: true });
  writeFileSync(join(config, 'mnesie', 'config.toml'), 'model = "essai"\n');
};

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  const { chromium } = createRequire(import.meta.url)('playwright');
  const browser = await chromium.launch();
  const images = await drawScreens(browser);
  await browser.close();
  writeLibrary(process.argv[2], images);
  writeProfile(process.argv[2], images);
  // PID 1 : les Envois en cours le restent après ce programme.
  writeSends(process.argv[2], 1);
  ownModel(join(process.argv[2], 'config'));
}
