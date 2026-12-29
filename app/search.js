// Recherche de l'app. Elle reprend celle de `scriptor knowledge search` (ADR-0009)
// pour que le téléphone trouve les mêmes reels, dans le même ordre, sans le laptop.
// `app/test/app.test.mjs` compare les deux classements.
import { englishStemmer, frenchStemmer } from './vendor/snowball.js';

const PHRASE_BOOST = 2;
const EXACT_BOOST = 2;
const TERMS_BOOST = 0.5;
const K1 = 1.2;
const B = 0.75;
const STOP_WORDS = new Set(
  ('a an and au aux avec ce ces cette d dans de des du en est et for in is l la le les ma mes mon my of ' +
    'on or ou par pour qu que qui s sur the to un une with').split(' '),
);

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
};

const word = (token) => ({ exact: fold(token), french: french(token), english: english(token) });

const queryWords = (query) => {
  const words = rawTokens(query).map(word);
  const useful = words.filter(({ exact }) => !STOP_WORDS.has(exact));
  return useful.length ? useful : words;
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

const candidates = (entry) =>
  entry.note ? [...entry.statements, { id: 'note', text: entry.note, origin: 'note' }] : entry.statements;

export const buildIndex = (entries) => {
  const documents = entries
    .filter((entry) => candidates(entry).length)
    .map((entry) => {
      const content = rawTokens(candidates(entry).map(({ text }) => text).join('\n'));
      const terms = rawTokens(entry.search_terms.join('\n'));
      return {
        entry,
        fields: {
          text: field(content.map(fold)),
          textFrench: field(content.map(french)),
          textEnglish: field(content.map(english)),
          termsFrench: field(terms.map(french)),
          termsEnglish: field(terms.map(english)),
        },
      };
    });
  const averages = {};
  for (const name of Object.keys(FIELDS)) {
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

const score = (index, document, words, phrase) => {
  let total = 0;
  let matched = 0;
  for (const wanted of words) {
    let best = 0;
    for (const [name, { form, boost }] of Object.entries(FIELDS)) {
      const token = wanted[form];
      const { positions, stored } = document.fields[name];
      const frequency = positions.get(token)?.length;
      if (frequency) {
        best = Math.max(best, boost * bm25(index, name, stored, frequency, idf(index, name, token)));
      }
    }
    if (best) {
      matched += 1;
      total += best;
    }
  }
  if (matched < Math.ceil(words.length / 2)) return 0;
  if (phrase.length > 1) {
    const { text } = document.fields;
    const frequency = phraseFrequency(text, phrase);
    if (frequency) {
      const weight = phrase.reduce((sum, token) => sum + idf(index, 'text', token), 0);
      total += PHRASE_BOOST * bm25(index, 'text', text.stored, frequency, weight);
    }
  }
  return total;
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

export const search = (index, query, limit = 20) => {
  const phrase = rawTokens(query).map(fold);
  if (!phrase.length || !index.documents.length) return [];
  const words = queryWords(query);
  // La CLI compare des scores en simple précision : même arrondi, mêmes égalités.
  return index.documents
    .map((document) => ({ entry: document.entry, score: Math.fround(score(index, document, words, phrase)) }))
    .filter((result) => result.score > 0)
    .sort((left, right) => right.score - left.score || newestFirst(left.entry, right.entry))
    .slice(0, limit)
    .map((result) => ({ ...result, match: bestCandidate(result.entry, words) }));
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
