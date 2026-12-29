// Les visuels du mur : des photos libres (`photos/SOURCES.md`), et des écrans inventés. `render.mjs` en fait des images.
const line = (x, y, w, color, h = 8) => `<rect x="${x}" y="${y}" width="${w}" height="${h}" rx="${h / 2}" fill="${color}"/>`;
const box = (x, y, w, h, color, r = 0) => `<rect x="${x}" y="${y}" width="${w}" height="${h}" rx="${r}" fill="${color}"/>`;
const text = (value, x, y, size, color, weight = 600, anchor = 'start', extra = '') =>
  `<text x="${x}" y="${y}" font-size="${size}" fill="${color}" font-weight="${weight}" text-anchor="${anchor}" ${extra}>${value}</text>`;
const times = (count, draw) => Array.from({ length: count }, (_, n) => draw(n)).join('');
const shade = (id, stops, attributes = 'x1="0" y1="0" x2="0" y2="1"') =>
  `<linearGradient id="${id}" ${attributes}>${stops.map(([at, color]) => `<stop offset="${at}" stop-color="${color}"/>`).join('')}</linearGradient>`;
const glow = (id, stops, attributes = '') =>
  `<radialGradient id="${id}" ${attributes}>${stops.map(([at, color]) => `<stop offset="${at}" stop-color="${color}"/>`).join('')}</radialGradient>`;
const ground = (fill, h = 640) => `<rect width="360" height="${h}" fill="${fill}"/>`;
// Le sous-titre incrusté, comme dans un reel.
const said = (words, y = 540, dark = false) => {
  const size = Math.min(23, 500 / words.length);
  const width = words.length * size * 0.56 + 36;
  return `<g>${box(180 - width / 2, y - 30, width, 44, dark ? '#14110fe8' : '#fffffff0', 10)}${text(words, 180, y, size, dark ? '#fff' : '#14110f', 700, 'middle')}</g>`;
};
const star = (n) => {
  const x = (n * 137.5) % 360;
  const y = (n * 89.3) % 430;
  return `<circle cx="${x}" cy="${y}" r="${0.7 + ((n * 7) % 10) / 6}" fill="#fff" opacity="${0.35 + ((n * 13) % 60) / 100}"/>`;
};

const REEL = 640;
const SHEET = 480;

// Les photos viennent de `photos/`, `render.mjs` les insère.
const photo = (id, h = REEL) => `<image href="photo:${id}" width="360" height="${h}" preserveAspectRatio="xMidYMid slice"/>`;

export const ART = {
  courbe: [REEL, `<defs>${shade('a', [[0, '#22253c'], [1, '#0c0d14']])}${shade('b', [[0, '#9aa3f570'], [1, '#9aa3f500']])}</defs>${ground('url(#a)')}
    ${text('Revenu du mois', 32, 128, 17, '#8f95ad', 500)}${text('48 210 €', 30, 186, 58, '#fff', 650, 'start', 'letter-spacing="-2"')}${box(32, 206, 86, 28, '#9aa3f526', 14)}${text('+12,4 %', 75, 226, 15, '#b9c0ff', 600, 'middle')}
    <path d="M0 420C50 410 78 330 126 346S196 296 232 306 286 236 360 214V470H0Z" fill="url(#b)"/><path d="M0 420C50 410 78 330 126 346S196 296 232 306 286 236 360 214" fill="none" stroke="#a9b1ff" stroke-width="6" stroke-linecap="round"/><circle cx="286" cy="253" r="10" fill="#fff"/><circle cx="286" cy="253" r="20" fill="#a9b1ff40"/>
    ${[['312', 'clients'], ['4,8 %', 'départs'], ['27 j', 'essai']].map(([value, name], n) => `${box(32 + n * 101, 500, 92, 84, '#ffffff0d', 14)}${text(value, 46 + n * 101, 538, 22, '#fff')}${text(name, 46 + n * 101, 564, 14, '#8f95ad', 500)}`).join('')}`],
  crepe: [REEL, `${photo('crepe')}${said('zéro grumeau', 96)}`],
  tram: [REEL, `${photo('tram')}`],
  etoiles: [REEL, `${photo('etoiles')}${said('30 secondes de pose', 104)}`],
  mer: [REEL, `${photo('mer')}`],
  centrer: [REEL, `${ground('#efe7d8')}${text('Arrête', 28, 200, 84, '#1a1714', 800, 'start', 'letter-spacing="-5"')}${text('de tout', 28, 284, 84, '#1a1714', 800, 'start', 'letter-spacing="-5"')}${text('centrer.', 28, 368, 84, '#d8432b', 800, 'start', 'letter-spacing="-5"')}<path d="M28 60V580" stroke="#d8432b" stroke-width="2" stroke-dasharray="7 7"/>${line(28, 430, 210, '#1a171440', 12)}${line(28, 456, 160, '#1a171440', 12)}`],
  bouture: [REEL, `${ground('#1f3a2a')}${text('Coupe', 28, 200, 84, '#eef3dc', 800, 'start', 'letter-spacing="-5"')}${text('sous', 28, 284, 84, '#eef3dc', 800, 'start', 'letter-spacing="-5"')}${text('un nœud.', 28, 358, 72, '#8fd07f', 800, 'start', 'letter-spacing="-4"')}${line(28, 430, 230, '#eef3dc40', 12)}${line(28, 456, 170, '#eef3dc40', 12)}`],
  terminal: [REEL, `${ground('#0b0f14')}<g font-family="monospace">${[['$ git bisect start', '#e8edf2'], ['$ git bisect bad', '#e8edf2'], ['$ git bisect good v1.4', '#e8edf2'], ['', ''], ['Bisecting: 12 revisions', '#7f8b99'], ['left to test after this', '#7f8b99'], ['', ''], ['$ cargo test', '#e8edf2'], ['test panier ... FAILED', '#ff8d74'], ['$ git bisect bad', '#e8edf2'], ['', ''], ['a41c9e is the first', '#7ee0a8'], ['bad commit', '#7ee0a8']].map(([value, color], n) => text(value, 26, 122 + n * 34, 21, color, 500)).join('')}</g>${said('trouve le bug en 4 essais', 610)}`],
  ramen: [REEL, `${photo('ramen')}`],
  bois: [REEL, `${photo('bois')}${said('dans le sens du fil', 590)}`],
  cafe: [REEL, `${photo('cafe')}${said('93 degrés, pas plus', 588)}`],
  echecs: [REEL, `${photo('echecs')}${said('le gambit que personne ne voit', 98)}`],
  escalier: [REEL, `${photo('escalier')}`],
  portrait: [REEL, `${photo('portrait')}${said('parle à une seule personne', 580)}`],
  velo: [REEL, `${photo('velo')}${said('un quart de tour, c’est tout', 100)}`],
  sentier: [REEL, `${photo('sentier')}${said('le col, sans la foule', 594)}`],
  kanban: [REEL, `${ground('#14161b')}${[['À faire', 4, '#8a8f98'], ['En cours', 2, '#9aa3f5'], ['Fini', 3, '#7ee0a8']].map(([name, count, color], c) => `<circle cx="${30 + c * 112}" cy="112" r="6" fill="${color}"/>${text(name, 44 + c * 112, 118, 16, '#d6d9de')}${times(count, (n) => `${box(20 + c * 112, 140 + n * 102, 100, 90, '#20232a', 10)}${line(32 + c * 112, 160 + n * 102, 70, '#c3c7cf')}${line(32 + c * 112, 178 + n * 102, 48, '#5b606b')}<circle cx="${104 + c * 112}" cy="${212 + n * 102}" r="8" fill="${color}" opacity=".7"/>`)}`).join('')}${said('ou un simple tableau ?', 606)}`],
  liste: [REEL, `${ground('#101215')}${text('Réponses', 28, 100, 30, '#fff', 650)}${['Livraison en retard', 'Facture de mars', 'Accès au compte', 'Changer d’adresse', 'Code perdu', 'Remboursement', 'Question sur le devis', 'Nouvelle adresse', 'Relance'].map((name, n) => `<path d="M0 ${128 + n * 52}H360" stroke="#24272d"/><circle cx="38" cy="${154 + n * 52}" r="8" fill="none" stroke="${n % 3 ? '#565b66' : '#7ee0a8'}" stroke-width="3"/>${text(name, 60, 161 + n * 52, 18, '#e6e8ec', 500)}${text(`${n + 1} j`, 332, 161 + n * 52, 15, '#7b808b', 500, 'end')}`).join('')}`],
  grille: [SHEET, `${ground('#fbfaf6', SHEET)}${box(0, 0, 360, 38, '#e6e3da')}<circle cx="18" cy="19" r="5" fill="#c9c4b7"/><circle cx="34" cy="19" r="5" fill="#c9c4b7"/>${box(56, 9, 230, 20, '#fff', 10)}${text('atelier-web.example', 68, 24, 12, '#6f6a5f', 500)}${text('Une grille CSS', 26, 96, 32, '#1b1a17', 750)}${text('sans calcul', 26, 132, 32, '#1b1a17', 750)}
    ${[[26, 160, 98, 122, '#2f6fed'], [132, 160, 202, 56, '#ffb02e'], [132, 226, 96, 56, '#f2606a'], [236, 226, 98, 56, '#31b58d']].map(([x, y, w, h, c]) => box(x, y, w, h, c, 8)).join('')}${[300, 288, 306, 240, 296, 180].map((w, n) => line(26, 312 + n * 22, w, '#c8c3b6')).join('')}`],
  lune: [SHEET, `${ground('#f7f6fb', SHEET)}${box(0, 0, 360, 38, '#e3e2ee')}${box(56, 9, 230, 20, '#fff', 10)}${text('sante-simple.example', 68, 24, 12, '#6b6980', 500)}<svg y="38" width="360" height="196" viewBox="150 20 200 109">${photo('lune', 202)}</svg>${text('S’endormir sans', 26, 282, 28, '#1c1b2b', 750)}${text('compter les moutons', 26, 314, 28, '#1c1b2b', 750)}${[300, 280, 306, 200].map((w, n) => line(26, 344 + n * 22, w, '#cfcde0')).join('')}`],
  carnet: [SHEET, `${ground('#fffef9', SHEET)}${times(17, (n) => `<path d="M0 ${60 + n * 25}H360" stroke="#cfdff0" stroke-width="1.5"/>`)}<path d="M52 0V480" stroke="#f0a3a0" stroke-width="2"/><g font-family="monospace">${[['# Réunion du 12', 24, '#1c1b19', 700], ['', 0, '', 0], ['- budget validé', 19, '#33312c', 500], ['- Paul rappelle', 19, '#33312c', 500], ['  l’imprimeur', 19, '#33312c', 500], ['- maquette jeudi', 19, '#33312c', 500], ['', 0, '', 0], ['## À trancher', 22, '#1c1b19', 700], ['- couleur du sac', 19, '#33312c', 500], ['- stand ou pas ?', 19, '#33312c', 500]].map(([value, size, color, weight], n) => value && text(value.replaceAll('  ', '\u00a0\u00a0'), 68, 78 + n * 37.5, size, color, weight)).join('')}</g><path d="M66 266h178" stroke="#f7d94c" stroke-width="22" opacity=".45"/>`],
  tarifs: [SHEET, `${ground('#ffffff', SHEET)}${box(0, 0, 360, 92, '#14343b')}${text('Guide des tarifs', 26, 50, 28, '#fff', 700)}${text('Indépendants, 2026', 26, 74, 15, '#9fc4c6', 500)}${[['Logo', '600 €'], ['Site vitrine', '1 900 €'], ['Affiche', '350 €'], ['Photo, demi-journée', '480 €'], ['Retouche', '45 € / h'], ['Illustration', '290 €']].map(([name, price], n) => `${n % 2 ? '' : box(18, 116 + n * 48, 324, 48, '#eef4f3', 6)}${text(name, 32, 146 + n * 48, 18, '#1d2b2d', 500)}${text(price, 328, 146 + n * 48, 18, '#1d2b2d', 700, 'end')}`).join('')}${line(26, 432, 220, '#c9d3d3')}${line(26, 450, 150, '#c9d3d3')}`],
  plan: [SHEET, `${ground('#1f4fa3', SHEET)}${times(15, (n) => `<path d="M${n * 26} 0V480M0 ${n * 34}H360" stroke="#ffffff16"/>`)}<g fill="none" stroke="#eaf2ff" stroke-width="7"><path d="M44 70H316V410H44Z"/><path d="M44 230H150M200 230H316M190 70V160M190 300V410"/></g><path d="M150 230a50 50 0 0 1 50 -50v50" fill="none" stroke="#eaf2ff" stroke-width="2"/>${text('Séjour', 72, 330, 19, '#eaf2ff', 500)}${text('Cuisine', 218, 330, 19, '#eaf2ff', 500)}${text('Chambre', 66, 150, 19, '#eaf2ff', 500)}${text('Bain', 232, 150, 19, '#eaf2ff', 500)}<path d="M44 440H316M44 432v16M316 432v16" stroke="#ffd45c" stroke-width="2"/>${text('8,40 m', 180, 464, 16, '#ffd45c', 600, 'middle')}`],
  lisbonne: [SHEET, `${ground('#f3efe4', SHEET)}<path d="M0 330C80 300 120 360 200 330S310 280 360 300V480H0Z" fill="#8fc7dd"/>${times(7, (n) => `<path d="M${n * 62 - 40} 0L${n * 54 + 10} 330" stroke="#fff" stroke-width="9"/>`)}${times(5, (n) => `<path d="M0 ${40 + n * 62}Q180 ${10 + n * 66} 360 ${56 + n * 56}" stroke="#fff" stroke-width="9" fill="none"/>`)}${box(196, 96, 74, 62, '#bcdcae', 10)}<path d="M52 288C90 230 130 260 160 190S240 176 292 84" stroke="#e8513a" stroke-width="6" fill="none" stroke-dasharray="2 12" stroke-linecap="round"/>${[[52, 288, '1'], [160, 190, '2'], [292, 84, '3']].map(([x, y, n]) => `<path d="M${x} ${y}c-26 -30 -24 -58 0 -58s26 28 0 58Z" fill="#e8513a"/>${text(n, x, y - 28, 18, '#fff', 700, 'middle')}`).join('')}${box(20, 392, 320, 66, '#ffffff', 14)}${text('Lisbonne en trois jours', 38, 424, 20, '#22211d', 700)}${text('à pied, sans voiture', 38, 446, 14, '#77736a', 500)}`],
};
