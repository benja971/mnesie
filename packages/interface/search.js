// Recherche de l'app. Elle reprend celle de `mnesie knowledge search` (ADR-0009)
// pour que le téléphone trouve les mêmes reels, dans le même ordre, sans le laptop.
// `packages/interface/test/app.test.mjs` compare les deux classements.
import { englishStemmer, frenchStemmer } from './vendor/snowball.js';

const PHRASE_BOOST = 2;
const CLOSE_PHRASE_BOOST = 1;
const EXACT_BOOST = 2;
const TERMS_BOOST = 0.5;
const PEOPLE_BOOST = 0.5;
const SCREEN_BOOST = 0.5;
const DETAIL_BOOST = 0.5;
const K1 = 1.2;
const B = 0.75;
// Mots sans sujet, ignorés dans une Requête. Écrits sans accent, comme les tokens. Un mot
// qui a aussi un sujet n'y est pas : « son », « font », « sans », « about », « été ».
// `KNOWLEDGE_STOP_WORDS` de `apps/mnesie/src/agent.rs` garde la même liste.
export const STOP_WORDS = new Set(
  [
    // Articles, pronoms et déterminants.
    'a an au aux ca ce ceci cela celle celles celui ces cet cette ceux ci des dont du elle elles he',
    'his i il ils it its je la laquelle le lequel les lesquelles lesquels leur leurs lui ma me mes',
    'moi mon my nos notre nous on our plusieurs quel quelle quelles quelqu quelque quelquechose',
    'quelques quels qui quoi rien sa se ses she soi ta te tes that the their them these they this',
    'those toi ton tu un une vos votre vous we what which who y you your',
    // Lettres élidées, et contractions anglaises.
    'c d j jusqu l ll lorsqu m n puisqu qu re s t ve',
    // Liaisons.
    'ainsi alors and as at aussi avec because by chez comme comment dans de depuis donc en et for',
    'from how if in into is lorsque mais ni of or ou par parce pour pourquoi puis puisque quand que',
    'si so sur than then to vers when where why with',
    // Adverbes.
    'all any assez beaucoup bien dedans deja dessus encore here ici jamais just ne not pas peu plus',
    'plutot presque some souvent tellement there too toujours tous tout toute toutes tres trop very',
    'voici voila vraiment',
    // Être, avoir et auxiliaires.
    'aie aient ait am are auraient aurais aurait avaient avais avait avez avoir avons be been being',
    'can could did do does es est etaient etais etait etant etes etiez etions etre faire fais faisais',
    'faisait fait fallait fasse faut fera ferait get had has have having ont peut peuvent peux',
    'pouvais pouvait puisse sera serais serait seront should soient sois soit sommes sont suis va',
    'vais veut veux vont was were will would',
    // Hésitations et mots vagues.
    'bah ben bref chose choses euh hein heu hum machin something stuff thing things truc trucs',
    // Forme de la demande, qui n'est pas son sujet.
    'example examples exemple exemples',
    // Ce que dit la personne de son souvenir.
    'aimais cherchais cherche crois disais disait pensais rappelle sais savais souviens trouvais',
    'voulais',
  ].flatMap((line) => line.split(' ')),
);
// Dès trois mots utiles, un seul mot trouvé ne dit rien du sujet.
const LONG_QUERY = 3;
const LONG_QUERY_MATCHES = 2;
// « j'ai » n'est pas « AI » : seule la lettre élidée qui précède les distingue.
const BEFORE_HAVE = new Set(['j', 'l', 'n', 'y']);

const stemmer = (Stemmer) => {
  const engine = new Stemmer();
  const known = new Map();
  return (token) => {
    let stem = known.get(token);
    if (stem === undefined) {
      engine.setCurrent(token);
      engine.stem$esjava$0();
      stem = fold(engine.getCurrent());
      known.set(token, stem);
    }
    return stem;
  };
};

export const fold = (value) => value.normalize('NFD').replace(/\p{M}/gu, '');
export const rawTokens = (value) =>
  value.normalize('NFC').toLowerCase().split(/[^\p{Alphabetic}\p{N}]+/u).filter(Boolean);

const french = stemmer(frenchStemmer);
const english = stemmer(englishStemmer);

// Champs de l'Index : forme comparée d'un mot, et poids de la correspondance.
const FIELDS = {
  text: { form: 'exact', boost: EXACT_BOOST },
  textFrench: { form: 'french', boost: 1 },
  textEnglish: { form: 'english', boost: 1 },
  termsFrench: { form: 'french', boost: TERMS_BOOST },
  termsEnglish: { form: 'english', boost: TERMS_BOOST },
  people: { form: 'exact', boost: PEOPLE_BOOST },
  screenFrench: { form: 'french', boost: SCREEN_BOOST },
  screenEnglish: { form: 'english', boost: SCREEN_BOOST },
  detailFrench: { form: 'french', boost: DETAIL_BOOST },
  detailEnglish: { form: 'english', boost: DETAIL_BOOST },
};

// Deux mots voisins comptent aussi sous une autre forme, moins : « graphique animé ».
const PHRASE_FIELDS = {
  text: { form: 'exact', boost: PHRASE_BOOST },
  textFrench: { form: 'french', boost: CLOSE_PHRASE_BOOST },
  textEnglish: { form: 'english', boost: CLOSE_PHRASE_BOOST },
};

// Un mot du titre ajoute ses points : il dit le sujet, une simple mention ne le dit pas.
const TITLE_FIELDS = {
  titleFrench: { form: 'french', boost: 1 },
  titleEnglish: { form: 'english', boost: 1 },
};

const word = (token) => ({ typed: token, exact: fold(token), french: french(token), english: english(token) });

const queryWords = (query) => {
  const words = rawTokens(query).map((token, position) => ({ ...word(token), position }));
  const isHave = (exact, position) => exact === 'ai' && BEFORE_HAVE.has(words[position - 1]?.exact);
  const useful = words.filter(({ exact }, position) => !STOP_WORDS.has(exact) && !isHave(exact, position));
  return useful.length ? useful : words;
};

// Deux mots utiles qui se suivent, avec les mots sans sujet qui les séparent : « tableau de bord ».
const queryPairs = (query, words) => {
  const tokens = rawTokens(query).map(word);
  return words.slice(1).map(({ position }, rank) => tokens.slice(words[rank].position, position + 1));
};

// Tantivy garde la longueur d'un champ sur un octet : exacte jusqu'à 40, puis
// arrondie vers le bas à quatre bits significatifs.
const storedLength = (length) => {
  if (length < 24) return length;
  const rest = length - 24;
  const shift = Math.max(0, 28 - Math.clz32(rest));
  return 24 + ((rest >> shift) << shift);
};

const field = (tokens) => {
  const positions = new Map();
  tokens.forEach((token, position) => {
    const known = positions.get(token);
    if (known) known.push(position);
    else positions.set(token, [position]);
  });
  return { positions, length: tokens.length, stored: storedLength(tokens.length) };
};

// Du plus parlant au moins parlant, comme `Origin` dans `apps/mnesie/src/agent/entries.rs`.
const ORIGINS = ['title', 'note', 'summary', 'point', 'tools', 'visual', 'detail', 'caption', 'transcript', 'uncertain_transcript', 'screen', 'text', 'author', 'terms', 'other'];

// Tout ce qui est comparé, dans l'ordre de `Entry::texts`.
/** @param {Entry} entry */
const texts = (entry) => [
  { origin: 'title', text: entry.title ?? '' },
  ...candidates(entry),
  ...[entry.author, entry.handle].filter(Boolean).map((text) => ({ origin: 'author', text })),
  ...entry.search_terms.map((text) => ({ origin: 'terms', text })),
];

// Une ligne par règle, avec les valeurs que sa phrase ne cite pas, comme `EntryDetail::rules`.
/** @param {Entry} entry */
const rules = ({ detail }) =>
  (detail?.sections ?? []).flatMap(({ title, items }) =>
    items.map(({ text, values, reason }) => `${title} : ${[text, ...values.filter((value) => !text.includes(value)), ...(reason ? [reason] : [])].join(' · ')}`),
  );

/** @param {Entry} entry */
const described = (entry) =>
  entry.note ? [...entry.statements, { id: 'note', text: entry.note, origin: 'note' }] : entry.statements;

/** @param {Entry} entry */
const candidates = (entry) => [...described(entry), ...rules(entry).map((text) => ({ id: 'detail', text, origin: 'detail' }))];

export const buildIndex = (entries) => {
  const documents = entries
    .filter((entry) => described(entry).length)
    .map((entry) => {
      const compared = texts(entry);
      const tokens = (selects) => rawTokens(compared.filter(({ origin }) => selects(origin)).map(({ text }) => text).join('\n'));
      const content = tokens((origin) => !['screen', 'uncertain_transcript', 'detail', 'author', 'terms'].includes(origin));
      const terms = tokens((origin) => origin === 'terms');
      const title = tokens((origin) => origin === 'title');
      const screen = tokens((origin) => origin === 'screen' || origin === 'uncertain_transcript');
      const detail = tokens((origin) => origin === 'detail');
      return {
        entry,
        fields: {
          text: field(content.map(fold)),
          textFrench: field(content.map(french)),
          textEnglish: field(content.map(english)),
          termsFrench: field(terms.map(french)),
          termsEnglish: field(terms.map(english)),
          titleFrench: field(title.map(french)),
          titleEnglish: field(title.map(english)),
          people: field(tokens((origin) => origin === 'author').map(fold)),
          screenFrench: field(screen.map(french)),
          screenEnglish: field(screen.map(english)),
          detailFrench: field(detail.map(french)),
          detailEnglish: field(detail.map(english)),
        },
      };
    });
  const averages = {};
  for (const name of Object.keys({ ...FIELDS, ...TITLE_FIELDS })) {
    const total = documents.reduce((sum, document) => sum + document.fields[name].length, 0);
    averages[name] = total / documents.length;
  }
  return { documents, averages, frequencies: new Map() };
};

const idf = (index, name, token) => {
  const key = `${name}\n${token}`;
  let value = index.frequencies.get(key);
  if (value === undefined) {
    const count = index.documents.filter(({ fields }) => fields[name].positions.has(token)).length;
    value = Math.log(1 + (index.documents.length - count + 0.5) / (count + 0.5));
    index.frequencies.set(key, value);
  }
  return value;
};

const bm25 = (index, name, stored, frequency, weight) =>
  (weight * (1 + K1) * frequency) /
  (frequency + K1 * (1 - B + (B * stored) / index.averages[name]));

const phraseFrequency = ({ positions }, tokens) => {
  const [first, ...rest] = tokens.map((token) => positions.get(token));
  if (!first || rest.some((found) => !found)) return 0;
  return first.filter((start) => rest.every((found, rank) => found.includes(start + rank + 1))).length;
};

const bestPoints = (index, document, wanted, fields) => {
  let best = 0;
  for (const [name, { form, boost }] of Object.entries(fields)) {
    const { positions, stored } = document.fields[name];
    const frequency = positions.get(wanted[form])?.length;
    if (frequency) {
      best = Math.max(best, boost * bm25(index, name, stored, frequency, idf(index, name, wanted[form])));
    }
  }
  return best;
};

const phrasePoints = (index, { fields }, pair) =>
  Math.max(
    ...Object.entries(PHRASE_FIELDS).map(([name, { form, boost }]) => {
      const phrase = pair.map((token) => token[form]);
      const frequency = phraseFrequency(fields[name], phrase);
      if (!frequency) return 0;
      const weight = phrase.reduce((sum, token) => sum + idf(index, name, token), 0);
      return boost * bm25(index, name, fields[name].stored, frequency, weight);
    }),
  );

// Les points de chaque mot classent la fiche, puis expliquent sa place.
const rank = (index, document, words, pairs) => {
  const points = words.map(
    (wanted) => bestPoints(index, document, wanted, FIELDS) + bestPoints(index, document, wanted, TITLE_FIELDS),
  );
  const matched = points.filter(Boolean).length;
  const paired = pairs.reduce((sum, pair) => sum + phrasePoints(index, document, pair), 0);
  return {
    entry: document.entry,
    points,
    paired,
    // La CLI compare des scores en simple précision : même arrondi, mêmes égalités.
    score: Math.fround(points.reduce((sum, value) => sum + value, paired)),
    kept: matched >= (words.length < LONG_QUERY ? 1 : LONG_QUERY_MATCHES),
    fallback: matched < Math.ceil(words.length / 2),
  };
};

const HOW = ['exact', 'close', 'related'];
const matchKind = (origin, wanted, token) => {
  const same = wanted.exact === token.exact;
  const close = wanted.french === token.french || wanted.english === token.english;
  if (origin === 'terms') return close ? 'related' : null;
  if (same) return 'exact';
  // Un nom ne se décline pas.
  return close && origin !== 'author' ? 'close' : null;
};

const explain = ({ entry, points, paired, fallback }, words) => {
  const place = ({ origin }) => ORIGINS.indexOf(origin);
  const tokens = texts(entry)
    .sort((left, right) => place(left) - place(right))
    .flatMap(({ origin, text }) => rawTokens(text).map((token) => ({ origin, token: word(token) })));
  const found = words.flatMap((wanted, position) => {
    if (!points[position]) return [];
    const hits = tokens
      .map(({ origin, token }) => ({ origin, token, how: matchKind(origin, wanted, token) }))
      .filter(({ how }) => how);
    const [how] = HOW.filter((kind) => hits.some((hit) => hit.how === kind));
    return [
      {
        query: wanted.typed,
        found: hits.find((hit) => hit.how === how).token.typed,
        how,
        origins: [...new Set(hits.map(({ origin }) => origin))],
        points: points[position],
      },
    ];
  });
  return {
    words: found,
    missing: words.filter((_, position) => !points[position]).map(({ typed }) => typed),
    phrase: { found: paired > 0, points: paired },
    fallback,
  };
};

// L'Énoncé qui contient le plus de mots explique le résultat. Un mot proche
// compte, un mot exact départage, puis le premier Énoncé gagne.
const bestCandidate = (entry, words) => {
  let best;
  for (const candidate of candidates(entry)) {
    const tokens = rawTokens(candidate.text).map(word);
    const count = (matches) => words.filter((wanted) => tokens.some((token) => matches(wanted, token))).length;
    const exact = count((wanted, token) => wanted.exact === token.exact);
    const close = count(
      (wanted, token) =>
        wanted.exact === token.exact || wanted.french === token.french || wanted.english === token.english,
    );
    const value = close * (words.length + 1) + exact;
    if (!best || value > best.value) best = { ...candidate, value };
  }
  return best;
};

const newestFirst = (left, right) =>
  (right.published_at ?? '').localeCompare(left.published_at ?? '') || right.captured_at - left.captured_at;

/**
 * `keeps` écarte des fiches avant la coupe, sans changer les points des autres.
 * @param {(entry: Entry) => boolean} [keeps]
 */
export const search = (index, query, limit = 20, keeps = () => true) => {
  const words = queryWords(query);
  if (!words.length || !index.documents.length) return [];
  const pairs = queryPairs(query, words);
  // Les points seuls classent : une phrase complète contient toujours des mots absents
  // de la bonne fiche, qui ne doit pas passer derrière pour autant.
  return index.documents
    .filter(({ entry }) => keeps(entry))
    .map((document) => rank(index, document, words, pairs))
    .filter(({ kept }) => kept)
    .sort((left, right) => right.score - left.score || newestFirst(left.entry, right.entry))
    .slice(0, limit)
    .map((found) => ({
      entry: found.entry,
      score: found.score,
      match: bestCandidate(found.entry, words),
      why: explain(found, words),
    }));
};

// Extrait centré sur le premier mot trouvé, pour les légendes longues.
export const excerpt = (text, query, length = 170) => {
  const flat = text.replace(/\s+/g, ' ').trim();
  if (flat.length <= length) return flat;
  const words = queryWords(query);
  let position = 0;
  for (const found of flat.matchAll(/[\p{Alphabetic}\p{N}]+/gu)) {
    const [token] = rawTokens(found[0]).map(word);
    if (token && words.some((wanted) => wanted.french === token.french || wanted.english === token.english)) {
      position = found.index;
      break;
    }
  }
  let start = Math.min(Math.max(0, position - 50), flat.length - length);
  if (start > 0) start = flat.indexOf(' ', start) + 1;
  const cut = flat.slice(start, start + length);
  const end = start + length < flat.length ? cut.lastIndexOf(' ') : cut.length;
  return `${start > 0 ? '… ' : ''}${cut.slice(0, end)}${end < cut.length || start + length < flat.length ? ' …' : ''}`;
};

/** Découpe un texte en morceaux `[texte, trouvé]`, pour montrer les mots de la Requête. */
export const marks = (text, query) => {
  const words = rawTokens(query).length ? queryWords(query) : [];
  const parts = [];
  for (const piece of text.split(/([\p{Alphabetic}\p{N}]+)/u)) {
    const [token] = rawTokens(piece).map(word);
    const found = Boolean(token) && words.some((wanted) => wanted.exact === token.exact || wanted.french === token.french || wanted.english === token.english);
    if (parts.at(-1)?.[1] === found) parts.at(-1)[0] += piece;
    else if (piece) parts.push([piece, found]);
  }
  return parts;
};
