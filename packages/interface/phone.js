// Source de données du téléphone : une copie locale des fiches, tenue à jour par le
// relais. Le service worker utilise les mêmes fonctions pour recevoir un partage.
import { RelayError, connect, readPairing } from './relay.js';

/**
 * Une fiche telle que le téléphone la garde. `record` à `null` : le PC l'a retirée.
 * @typedef {{ record: Entry | null, updated_at: string, local?: { change: Change, updated_at: string } | null }} StoredRecord
 */
/** @typedef {{ blob: Blob, covers?: Record<string, Blob>, updated_at: string }} StoredImage */
/** @typedef {{ id: string, type: ToLaptop['type'], envelope: Uint8Array<ArrayBuffer>, queued_at: number }} Outgoing */
/** @typedef {{ name: string, mime: string, size: number, sha256: string, read: (index: number) => string }} SharedSource */
/** @typedef {ReturnType<typeof connect>} Relay */
/** @typedef {{ after: number, unreadable: number }} Progress */
/** @typedef {import('./relay.js').Envelope} Envelope */

// Présent dans l'app Android : voir apps/android/src/dev/niddam/mnesie/Bridge.java.
export const android = globalThis.MnesieAndroid;

const STORES = ['meta', 'records', 'thumbnails', 'sends', 'outbox'];
const REFUSED = new Set([400, 404, 409, 413]);
const RETRY_DELAY = 15_000;
const LISTEN_SECONDS = 25;
const PROGRESS_DELAY = 1_000;
// App fermée : au-delà, la fiche attend la prochaine vérification d'Android.
const PICKUP_MS = 2 * 60_000;
const FOLLOW_MS = 10 * 60_000;

/** @type {Promise<IDBDatabase> | undefined} */
let opened;
const database = () => {
  opened ??= /** @type {Promise<IDBDatabase>} */ (new Promise((resolve, reject) => {
    const request = indexedDB.open('mnesie', 1);
    request.onupgradeneeded = () => STORES.forEach((name) => request.result.createObjectStore(name));
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  }));
  return opened;
};

/**
 * @template T
 * @param {IDBRequest<T>} request
 * @returns {Promise<T>}
 */
const result = (request) =>
  new Promise((resolve, reject) => {
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });

/** @typedef {(name: string) => IDBObjectStore} Stores Une table de la base, par son nom. */

/**
 * Rend la main une fois l'écriture sur le disque : l'accusé de réception en dépend.
 * @template T
 * @param {string[]} names
 * @param {(store: Stores) => T} work
 */
const write = async (names, work) => {
  const transaction = (await database()).transaction(names, 'readwrite', { durability: 'strict' });
  const done = new Promise((resolve, reject) => {
    transaction.oncomplete = resolve;
    transaction.onerror = () => reject(transaction.error);
    transaction.onabort = () => reject(transaction.error);
  });
  const value = await work((name) => transaction.objectStore(name));
  await done;
  return value;
};

/**
 * @param {string} name
 * @param {IDBValidKey} key
 */
const get = async (name, key) => result((await database()).transaction(name).objectStore(name).get(key));
/** @param {string} name */
const all = async (name) => result((await database()).transaction(name).objectStore(name).getAll());

/**
 * @param {string} date
 * @param {string} [known]
 */
const isNewer = (date, known) => !known || Date.parse(date) >= Date.parse(known);
const now = () => new Date().toISOString();

export const pairing = () => get('meta', 'pairing');

// Comment le PC reconnaît cet appareil. `K` : le modèle que Chrome cache derrière une autre demande.
/** @param {{ userAgent: string, userAgentData?: Navigator['userAgentData'], maxTouchPoints?: number }} [browser] */
export const describeDevice = async ({ userAgent: sent, userAgentData, maxTouchPoints } = navigator) => {
  // Un iPad se présente comme un Mac. Aucun Mac n'a d'écran tactile.
  const userAgent = /** @type {number} */ (maxTouchPoints) > 1 ? sent.replace('Macintosh', 'iPad') : sent;
  const isTablet = /iPad|Tablet/.test(userAgent) || (/Android/.test(userAgent) && !/Mobile/.test(userAgent));
  const kind = isTablet ? 'tablet' : /Android|iPhone/.test(userAgent) ? 'phone' : 'browser';
  const written = /Android [^;)]+; ([^;)]+?)(?: Build\/[^;)]*)?[;)]/.exec(userAgent)?.[1];
  const asked = written === 'K' ? await userAgentData?.getHighEntropyValues?.(['model']).catch(() => null) : null;
  const model = asked?.model || (/^(?:K|wv|Mobile|Tablet|rv:.*)$/.test(written ?? 'K') ? null : written);
  const machine = model ?? /** @type {[RegExp, string][]} */ ([[/iPad/, 'iPad'], [/iPhone/, 'iPhone'], [/Android/, 'Android'], [/Windows/, 'Windows'], [/Mac OS/, 'Mac'], [/Linux/, 'Linux']]).find(([pattern]) => pattern.test(userAgent))?.[1];
  if (android) return { name: machine ?? 'Android', kind };
  const program = /** @type {[RegExp, string][]} */ ([[/Edg/, 'Edge'], [/OPR/, 'Opera'], [/Firefox|FxiOS/, 'Firefox'], [/Chrome|CriOS/, 'Chrome'], [/Safari/, 'Safari']]).find(([pattern]) => pattern.test(userAgent))?.[1] ?? 'Navigateur';
  return { name: machine ? `${program} sur ${machine}` : program, kind };
};

// Dit au PC que cet appareil sert, et comment il s'appelle. Rarement : le message tient lieu de visite.
const VISIT_MS = 5 * 60_000;
const visit = async () => {
  const [device, known] = await Promise.all([describeDevice(), get('meta', 'visit')]);
  if (known?.name === device.name && known.kind === device.kind && Date.now() - known.at < VISIT_MS) return;
  await queue({ type: 'device', ...device }, undefined, ['meta'], (store) => store('meta').put({ ...device, at: Date.now() }, 'visit'));
};

class ShareError extends Error {}

/** @param {string} text */
const linkIn = (text) => /https?:\/\/[^\s"<>]+/.exec(text)?.[0] ?? null;

// Même règle que `instagram_profile::username`, dont la liste RESERVED.
const NOT_PROFILES = 'about accounts api challenge developer direct directory explore legal login p popular press privacy reel reels share stories terms tv web'.split(' ');
/** @param {string | null} link */
const profileIn = (link) => {
  const name = /^https?:\/\/(?:www\.)?instagram\.com\/([\w.]{1,30})(?:\/(?:reels|tagged))?\/?(?:[?#]|$)/i.exec(link ?? '')?.[1].toLowerCase();
  return name && !NOT_PROFILES.includes(name) ? `@${name}` : null;
};

// Mêmes règles que `youtube_capture::Target`.
const VIDEO = /^https?:\/\/(?:(?:[\w-]+\.)*youtube\.com\/(?:watch\?(?:[^#]*&)?v=|(?:shorts|live|embed)\/)|(?:www\.)?youtu\.be\/)([\w-]{11})(?![\w-])/i;
const YOUTUBE_POST = /^https?:\/\/(?:[\w-]+\.)*youtube\.com\/post\/(Ug[\w-]{18,62})\/?(?:[?#]|$)/i;
/** @param {string | null} link */
const identityOf = (link) => {
  const video = (VIDEO.exec(link ?? '') ?? YOUTUBE_POST.exec(link ?? ''))?.[1];
  if (video) return `youtube:${video}`;
  const post = /^https?:\/\/(?:www\.)?instagram\.com\/(?:[^/]+\/)?(?:p|reels?|tv)\/(?!audio\/)([^/?#]+)/.exec(link ?? '')?.[1] ?? profileIn(link);
  return post && `instagram:${post}`;
};

/**
 * Même identifiant que `entries::entry_id_for_url` : il lie un partage à sa fiche.
 * @param {string} link
 */
const entryIdFor = async (link) => {
  const identity = identityOf(link);
  if (!identity) return null;
  const digest = await crypto.subtle.digest('SHA-256', new TextEncoder().encode(`social:${identity}`));
  return hex(new Uint8Array(digest)).slice(0, 32);
};

// Même règle que `entries::address`, dont `is_tracking` et REFERRERS.
const TRACKING = /^(?:utm_.*|fbclid|gclid|igsh|mc_cid|mc_eid|msclkid|srsltid|ref|ref_src|si)$/;
/** @param {string} link */
const addressOf = (link) => {
  if (!URL.canParse(link)) return null;
  const url = new URL(link);
  const path = `${url.host.replace(/^www\./, '')}${url.pathname}`;
  const post = path.startsWith('linkedin.com/') && /\d{15,}/.exec(path)?.[0];
  if (post) return post;
  const query = url.search.slice(1).split('&').filter((pair) => pair && !TRACKING.test(pair.split('=')[0])).join('&');
  const page = /^#[/!]/.test(url.hash) ? url.hash : '';
  return `${path.replace(/\/+$/, '')}${query && `?${query}`}${page.replace(/\/+$/, '')}`;
};

/**
 * L'identifiant de la fiche déjà gardée ici pour ce lien ou ce contenu, sinon `null`.
 * @param {string | null} entryId
 * @param {string | null} [link]
 */
const savedId = async (entryId, link) => {
  const saved = (/** @type {StoredRecord[]} */ (await all('records'))).filter(({ record }) => record).map(({ record }) => /** @type {Entry} */ (record));
  const address = link && addressOf(link);
  const entry = /** @type {Entry | undefined} */ (saved.find(({ id }) => id === entryId) ?? (address && saved.find(({ url }) => url && addressOf(url) === address)));
  return entry?.id ?? null;
};
/** @param {string} sha256 */
const entryIdForContent = async (sha256) => hex(new Uint8Array(await crypto.subtle.digest('SHA-256', new TextEncoder().encode(`source:${sha256}`)))).slice(0, 32);

/** @param {Uint8Array} bytes */
const toBase64 = (bytes) => btoa(Array.from(bytes, (byte) => String.fromCharCode(byte)).join(''));

/**
 * Chiffre puis range un message : il partira dès que le réseau le permet.
 * @param {ToLaptop} message
 * @param {string} [id]
 * @param {string[]} [alongside]
 * @param {(store: Stores) => unknown} [change]
 */
const queue = async (message, id = crypto.randomUUID(), alongside = [], change = () => {}) => {
  const known = await pairing();
  if (!known) throw new Error("Cet appareil n'est pas appairé.");
  const envelope = await connect(known).seal(id, { v: 1, ...message });
  await write(['outbox', ...alongside], (store) => {
    store('outbox').put({ id, type: message.type, envelope, queued_at: Date.now() }, id);
    return change(store);
  });
  android?.keep(id, toBase64(envelope));
  return id;
};

/**
 * @returns {PhoneSend}
 * @param {string} id
 * @param {Partial<PhoneSend>} known
 */
const newSend = (id, known) => ({ id, entry_id: null, state: 'waiting_network', sent_at: Date.now() / 1000, ...known });

const PART_BYTES = 2 ** 20;
/** @param {number} size */
export const partsOf = (size) => Math.max(1, Math.ceil(size / PART_BYTES));

/**
 * Envoie un fichier par morceaux, puis son nom et son empreinte. L'Envoi n'existe qu'une
 * fois tout rangé : interrompu avant, le partage recommence du début.
 * @param {SharedSource} file
 * @param {string} id
 */
const shareFile = async ({ name, mime, size, sha256, read }, id) => {
  const parts = partsOf(size);
  for (let index = 0; index < parts; index += 1) {
    await queue({ type: 'share_part', share_id: id, index, data: await read(index) }, `${id}-${index}`);
  }
  const saved = await savedId(await entryIdForContent(sha256));
  const send = newSend(id, { title: name, ...(saved && { entry_id: saved, known: true }) });
  await queue({ type: 'share_file', name, mime, size, sha256, parts, shared_at: now() }, id, ['sends'], (store) => store('sends').put(send, id));
};

/** @param {Uint8Array} bytes */
const hex = (bytes) => [...bytes].map((byte) => byte.toString(16).padStart(2, '0')).join('');

/**
 * Un texte partagé sans lien est gardé comme un document.
 * @param {string} text
 * @param {string} title
 * @param {string} id
 */
const shareNote = async (text, title, id) => {
  const bytes = new TextEncoder().encode(text);
  const name = (title || text.trim().split('\n')[0]).replace(/[\\/]+/g, ' ').slice(0, 80);
  const sha256 = hex(new Uint8Array(await crypto.subtle.digest('SHA-256', bytes)));
  const read = (/** @type {number} */ index) => toBase64(bytes.subarray(index * PART_BYTES, (index + 1) * PART_BYTES));
  await shareFile({ name: `${name}.txt`, mime: 'text/plain', size: bytes.length, sha256, read }, id);
};

/**
 * @param {string} text
 * @param {string} [id]
 * @param {string} [title]
 */
export const share = async (text, id = crypto.randomUUID(), title = '') => {
  const link = linkIn(text);
  if (!link && !text.trim()) throw new ShareError('Ce partage est vide.');
  if (!link) await shareNote(text, title, id);
  else {
    const entryId = await entryIdFor(link);
    const saved = await savedId(entryId, link);
    const send = newSend(id, { url: link, entry_id: saved ?? entryId, ...(saved && { known: true }), ...(title && !entryId && { title }) });
    await queue({ type: 'share', text, shared_at: now() }, id, ['sends'], (store) => store('sends').put(send, id));
  }
  return id;
};

// Lit les partages gardés par Android. Un partage déjà rangé n'est pas chiffré deux fois :
// le relais refuserait la seconde enveloppe. Rend la route du dernier.
export const readAndroidShares = () => navigator.locks.request('mnesie-shares', readShares);

const readShares = async () => {
  let route = null;
  for (const { id, text, title, file, error: problem } of JSON.parse(/** @type {AndroidBridge} */ (android).shares())) {
    try {
      if (problem) throw new ShareError(problem);
      if (!(await get('sends', id))) {
        if (file) await shareFile({ ...file, read: (/** @type {number} */ index) => /** @type {AndroidBridge} */ (android).readPart(id, index * PART_BYTES, PART_BYTES) }, id);
        else await share(text, id, title);
      }
      route = `#/partage/${id}`;
    } catch (error) {
      if (!(error instanceof ShareError)) throw error;
      route = `#/partage-refuse/${encodeURIComponent(error.message)}`;
    }
    /** @type {AndroidBridge} */ (android).shareRead(id);
  }
  return route;
};

// Le service worker envoie aussi, et l'app Android reçoit aussi en arrière-plan : l'app ouverte
// apprend ainsi que l'état a changé.
const CHANGED = 'mnesie-changed';
const announceChange = () => {
  const channel = new BroadcastChannel(CHANGED);
  channel.postMessage(null);
  channel.close();
};

/**
 * L'Envoi dont ce message change l'état. Un morceau ne compte que s'il est refusé, sauf s'il
 * était déjà reçu (409).
 * @param {string} id
 * @param {ToLaptop['type']} type
 * @param {{ status: number } | null} refused
 */
const sendTouchedBy = (id, type, refused) => {
  if (type === 'share' || type === 'share_file' || type === 'reread') return id;
  if (type === 'share_part' && refused && refused.status !== 409) return id.replace(/-\d+$/, '');
  return null;
};

// Envoie ce qui attend, dans l'ordre. Le verrou évite un double envoi entre l'app et
// le service worker.
export const flush = () =>
  navigator.locks.request('mnesie-outbox', async () => {
    const known = await pairing();
    if (!known) return;
    const relay = connect(known);
    // Rangés dans la même milliseconde, les morceaux passent avant l'annonce du fichier.
    const isPart = (/** @type {Outgoing} */ { type }) => Number(type === 'share_part');
    const waiting = (/** @type {Outgoing[]} */ (await all('outbox'))).sort((left, right) => left.queued_at - right.queued_at || isPart(right) - isPart(left));
    for (const { id, type, envelope } of waiting) {
      let refused = null;
      try {
        await relay.deliver(id, envelope);
      } catch (error) {
        if (!(error instanceof RelayError) || !REFUSED.has(error.status)) throw error;
        refused = error;
      }
      // D'abord Android : coupée entre les deux, l'app renverra et le relais reconnaîtra l'envoi.
      android?.delivered(id);
      await write(['outbox', 'sends'], async (store) => {
        store('outbox').delete(id);
        const target = sendTouchedBy(id, type, refused);
        const send = target && (await result(store('sends').get(target)));
        if (send?.state !== 'waiting_network') return;
        send.state = refused ? 'failed' : 'waiting_laptop';
        send.error = refused ? { message: refused.message } : null;
        send.left_at = Date.now();
        store('sends').put(send, send.id);
      });
    }
    if (waiting.length) announceChange();
  });

/** @type {Record<FromLaptop['share_status']['state'], PhoneSend['state']>} */
const STATES = { queued: 'queued', running: 'capturing', done: 'done', failed: 'failed' };

/** @param {{ mime: string, data: string }} image */
const toBlob = ({ mime, data }) =>
  new Blob([Uint8Array.from(atob(data), (character) => character.charCodeAt(0))], { type: mime });

/** @type {{ [Type in keyof FromLaptop]: (store: Stores, message: FromLaptop[Type]) => Promise<void> }} */
const APPLY = {
  share_status: async (store, message) => {
    // Un Envoi parti d'un autre appareil arrive avec son lien.
    const elsewhere = (message.url || message.title) && { id: message.share_id, url: message.url, title: message.title, state: 'waiting_laptop', sent_at: message.sent_at };
    const send = (await result(store('sends').get(message.share_id))) ?? elsewhere;
    if (!send || !isNewer(message.updated_at, send.updated_at)) return;
    const error = typeof message.error === 'string' ? { message: message.error } : (message.error ?? null);
    store('sends').put(
      {
        ...send,
        state: STATES[message.state] ?? send.state,
        title: message.title ?? send.title,
        entry_id: message.record_id ?? send.entry_id,
        error,
        // Datée par le PC, une relecture se compare à la date de la page.
        ...(message.is_reread && { is_reread: true, capture_id: message.capture_id, sent_at: message.sent_at }),
        // Un échec oublié ne revient que si le PC reprend cet Envoi.
        forgotten: send.forgotten && message.state === 'failed',
        updated_at: message.updated_at,
      },
      send.id,
    );
  },
  record: async (store, { record_id: id, updated_at: date, record }) => {
    const known = await result(store('records').get(id));
    if (!isNewer(date, known?.updated_at)) return;
    const local = known?.local && !isNewer(date, known.local.updated_at) ? known.local : null;
    store('records').put({ record, updated_at: date, local }, id);
  },
  record_removed: async (store, { record_id: id, updated_at: date }) => {
    const known = await result(store('records').get(id));
    if (!isNewer(date, known?.updated_at)) return;
    store('records').put({ record: null, updated_at: date }, id);
    store('thumbnails').delete(id);
  },
  thumbnail: async (store, { record_id: id, updated_at: date, covers = {}, ...image }) => {
    const known = await result(store('thumbnails').get(id));
    if (isNewer(date, known?.updated_at)) {
      const posts = Object.fromEntries(Object.entries(covers).map(([name, data]) => [name, toBlob({ mime: image.mime, data })]));
      store('thumbnails').put({ blob: toBlob(image), covers: posts, updated_at: date }, id);
    }
  },
  settings: async (store, { model_host: host, ai, updated_at: date }) => {
    const known = await result(store('meta').get('settings'));
    if (isNewer(date, known?.updated_at)) store('meta').put({ model_host: host, ai, updated_at: date }, 'settings');
  },
  assistants: async (store, { known, sessions, updated_at: date }) => {
    const before = await result(store('meta').get('assistants'));
    if (isNewer(date, before?.updated_at)) store('meta').put({ known, sessions, updated_at: date }, 'assistants');
  },
  library: async (store, { record_ids: ids, updated_at: date }) => {
    const kept = new Set(ids);
    for (const id of /** @type {string[]} */ (await result(store('records').getAllKeys()))) {
      if (!kept.has(id)) await APPLY.record_removed(store, { record_id: id, updated_at: date });
    }
  },
};

// Un PC éteint n'annonce pas la fin de ses sessions : après ce délai, le téléphone ne les dit plus en cours.
const LIVE_MS = 3_600_000;
/**
 * @param {Assistants & { updated_at?: string }} [received]
 * @returns {Assistants}
 */
export const assistantsFrom = ({ known, sessions, updated_at: date } = { known: [], sessions: [] }) => {
  const isOld = Date.now() - Date.parse(/** @type {string} */ (date)) > LIVE_MS;
  return { known, sessions: sessions.map((session) => ({ ...session, ended_at: session.ended_at ?? (isOld ? session.seen_at : null) })) };
};

const CONTENT = ['records', 'thumbnails', 'sends', 'meta'];

// Chaque aller-retour avec le relais coûte cher en 4G : on lit plusieurs messages à la fois.
const TOGETHER = 8;

/**
 * Lit des messages qui se suivent, et s'arrête au premier que le réseau n'a pas rendu.
 * @param {Relay} relay
 * @param {Envelope[]} messages
 */
const readTogether = async (relay, messages) => {
  const results = await Promise.allSettled(messages.map((message) => relay.read(message)));
  /** @type {{ message: Envelope, content: any }[]} */
  const read = [];
  let unreadable = 0;
  for (const [index, { value, reason }] of /** @type {{ value?: any, reason?: unknown }[]} */ (results).entries()) {
    if (value) read.push({ message: messages[index], content: value });
    // Déjà acquitté ailleurs.
    else if (reason instanceof RelayError && reason.status === 404) continue;
    else if (reason instanceof RelayError || reason instanceof TypeError) return { read, unreadable, interrupted: reason };
    // Illisible : il reste au relais, et l'app le signale.
    else unreadable += 1;
  }
  return { read, unreadable, interrupted: null };
};

/**
 * Le relais a effacé des messages restés trop longtemps sans être lus : le PC renvoie tout.
 * @param {number | null} [expiredAt]
 */
const askAgain = async (expiredAt) => {
  if (!expiredAt || expiredAt === (await get('meta', 'expired_at'))) return;
  await queue({ type: 'resync' }, undefined, ['meta'], (store) => store('meta').put(expiredAt, 'expired_at'));
  await flush();
};

/**
 * Reçoit tout ce qui attend. Rend `true` si la copie locale a changé.
 * @param {Relay} relay
 * @param {Progress} progress
 * @param {number} wait
 * @param {AbortSignal | undefined} signal
 * @param {() => unknown} advanced
 */
const receive = (relay, progress, wait, signal, advanced) =>
  navigator.locks.request('mnesie-inbox', { signal }, async () => {
    let moved = false;
    for (;;) {
      const { messages, expired_at: expiredAt } = await relay.list(progress.after, wait, signal);
      await askAgain(expiredAt);
      if (!messages.length) return moved;
      for (let start = 0; start < messages.length; start += TOGETHER) {
        const { read, unreadable, interrupted } = await readTogether(relay, messages.slice(start, start + TOGETHER));
        if (read.length) {
          await write(CONTENT, async (store) => {
            for (const { content } of read) await /** @type {((store: Stores, message: any) => Promise<void>) | undefined} */ (APPLY[/** @type {keyof FromLaptop} */ (content.type)])?.(store, content);
            store('meta').put(/** @type {(typeof read)[number]} */ (read.at(-1)).message.received_at, 'heard_at');
          });
          // Jamais avant l'écriture : le relais efface ce qui est acquitté.
          await Promise.all(read.map(({ message }) => relay.acknowledge(message)));
          moved = true;
          await advanced();
        }
        if (interrupted) throw interrupted;
        progress.unreadable += unreadable;
        progress.after = messages[Math.min(start + TOGETHER, messages.length) - 1].seq;
      }
      wait = 0;
    }
  });

// Une fiche partagée d'ici va-t-elle arriver bientôt ? Un PC éteint ne prend pas le partage.
const isExpecting = async () =>
  (/** @type {PhoneSend[]} */ (await all('sends'))).some(({ state, left_at: leftAt }) => {
    if (state === 'waiting_network') return true;
    const age = Date.now() - /** @type {number} */ (leftAt);
    return state === 'waiting_laptop' ? age < PICKUP_MS : ['queued', 'capturing'].includes(state) && age < FOLLOW_MS;
  });

// Reçoit tout ce qui attend, puis les fiches des derniers partages, sans écran : voir
// apps/android/src/dev/niddam/mnesie/InboxJob.java. Rend `true` s'il faut réessayer.
export const receiveInBackground = async () => {
  const known = await pairing();
  if (!known) return false;
  const relay = connect(known);
  const progress = { after: 0, unreadable: 0 };
  let wait = 0;
  try {
    do {
      await flush();
      await receive(relay, progress, wait, undefined, announceChange);
      wait = LISTEN_SECONDS;
    } while (await isExpecting());
    return false;
  } catch (error) {
    console.warn(`Réception en arrière-plan : ${error.message}`);
    return error.status !== 401;
  }
};

export const pairFromLink = async () => {
  const known = await readPairing(location.hash);
  if (!known) return false;
  history.replaceState(null, '', '/');
  // Une autre clé vient d'un autre appairage : la copie précédente ne vaut plus.
  await write(STORES, (store) => {
    STORES.forEach((name) => store(name).clear());
    store('meta').put(known, 'pairing');
  });
  await navigator.storage?.persist?.();
  return true;
};

export const openPhone = () => {
  let changed = () => {};
  /** @type {AbortController | null | undefined} */
  let listening;
  /** @type {number | undefined} */
  let timer;
  /** @type {Map<string, { url: string, date: string }>} */
  const images = new Map();
  const progress = { after: 0, unreadable: 0 };
  /** @type {PhoneState} */
  const state = { kind: 'phone', entries: [], themes: [], sends: [], assistants: assistantsFrom(), online: navigator.onLine, loaded: false };

  const load = async () => {
    const [records, sends, heard, settings, assistants] = await Promise.all([/** @type {Promise<StoredRecord[]>} */ (all('records')), /** @type {Promise<PhoneSend[]>} */ (all('sends')), get('meta', 'heard_at'), get('meta', 'settings'), get('meta', 'assistants')]);
    state.entries = records
      .filter(({ record }) => record)
      .map(({ record, local }) => (/** @type {Entry} */ ({ ...record, ...local?.change })))
      .sort((left, right) => right.added_at - left.added_at || left.id.localeCompare(right.id));
    state.themes = ['Dashboard', 'Liste', 'Interface', "Design avec l'IA", 'Conseil SaaS', 'Agents et outils IA', 'Outils et open source', 'Autre'];
    state.sends = sends.filter((send) => !send.forgotten).sort((left, right) => right.sent_at - left.sent_at);
    state.heardAt = heard;
    // `undefined` : le PC ne l'a pas encore dit. `null` : il n'a pas de modèle distant.
    state.modelHost = settings?.model_host;
    // Un PC plus ancien ne nomme que la machine.
    state.ai = settings?.ai ?? (settings?.model_host ? { host: settings.model_host } : settings?.model_host);
    state.assistants = assistantsFrom(assistants);
    state.unreadable = progress.unreadable;
    state.loaded = true;
    changed();
  };

  // Une bibliothèque entière prend du temps : ce qui est arrivé se voit sans attendre la fin.
  let shownAt = 0;
  const showProgress = async () => {
    if (Date.now() - shownAt < PROGRESS_DELAY) return;
    state.receiving = true;
    await load();
    shownAt = Date.now();
  };

  const listen = async () => {
    clearTimeout(timer);
    if (listening || document.hidden) return;
    const control = new AbortController();
    listening = control;
    try {
      const relay = connect(await pairing());
      // Une première lecture sans attente dit tout de suite si le relais répond.
      let wait = 0;
      while (!control.signal.aborted) {
        // Sans elle, les fiches arrivent quand même.
        await visit().catch((error) => console.warn(`Visite pas annoncée : ${error.message}`));
        await flush();
        const moved = await receive(relay, progress, wait, control.signal, showProgress);
        state.receiving = false;
        wait = LISTEN_SECONDS;
        const back = !state.online || state.revoked;
        state.online = true;
        state.revoked = false;
        if (moved || back) await load();
      }
    } catch (error) {
      state.receiving = false;
      if (!control.signal.aborted) {
        state.online = error instanceof RelayError;
        state.revoked = error.status === 401;
        await load();
        timer = setTimeout(listen, RETRY_DELAY);
      }
    } finally {
      listening = null;
    }
    if (control.signal.aborted && !document.hidden) listen();
  };

  // Le message est déjà sur le disque : personne n'attend le réseau.
  const push = async () => {
    await load();
    const registration = await navigator.serviceWorker?.getRegistration();
    await registration?.sync?.register('outbox').catch(() => {});
    try {
      await flush();
      state.online = true;
    } catch (error) {
      state.online = error instanceof RelayError;
    }
    await load();
  };

  /**
   * Adresse d'une image gardée ici, renouvelée quand le PC en envoie une autre.
   * @param {string} id
   * @param {(stored: StoredImage) => Blob | undefined} choose
   * @param {string} [key]
   */
  const picture = async (id, choose, key = id) => {
    const stored = await get('thumbnails', id);
    const blob = stored && choose(stored);
    if (!blob) return null;
    const known = images.get(key);
    if (known?.date === stored.updated_at) return /** @type {{ url: string }} */ (known).url;
    if (known) URL.revokeObjectURL(known.url);
    const url = URL.createObjectURL(blob);
    images.set(key, { url, date: stored.updated_at });
    return url;
  };

  return {
    state,
    start: async (/** @type {() => void} */ listener) => {
      changed = listener;
      await load();
      document.addEventListener('visibilitychange', () => {
        if (document.hidden) {
          listening?.abort();
          if (android) isExpecting().then((expecting) => expecting && android.follow());
        } else load().then(listen);
      });
      window.addEventListener('online', listen);
      new BroadcastChannel(CHANGED).addEventListener('message', load);
      listen();
    },
    thumbnail: /** @param {Entry} entry */ (entry) => picture(entry.id, (stored) => stored.blob),
    cover: /** @type {Source['cover']} */ (entry, { cover }) => picture(entry.id, (stored) => stored.covers?.[/** @type {string} */ (cover)], `${entry.id}/${cover}`),
    // Les vidéos restent sur le laptop.
    media: /** @type {Source['media']} */ () => [],
    /**
     * `shareId` : l'Envoi qui a mené à cette fiche déjà gardée.
     * @param {{ id: string }} entry
     * @param {Change} change
     * @param {string} [shareId]
     */
    annotate: async (entry, change, shareId) => {
      const date = now();
      await queue(/** @type {ToLaptop} */ ({ type: 'annotate', record_id: entry.id, ...(shareId && { share_id: shareId }), ...change, updated_at: date }), undefined, ['records'], async (store) => {
        const known = await result(store('records').get(entry.id));
        if (known) {
          known.local = { change: { ...known.local?.change, ...change }, updated_at: date };
          store('records').put(known, entry.id);
        }
      });
      push();
    },
    /**
     * @param {string} id
     * @param {Change} change
     */
    annotateShare: async (id, change) => {
      await queue(/** @type {ToLaptop} */ ({ type: 'annotate', share_id: id, ...change, updated_at: now() }));
      push();
    },
    /** @param {Entry} entry */
    reread: async (entry) => {
      const id = crypto.randomUUID();
      const send = newSend(id, { url: /** @type {string} */ (entry.url), entry_id: entry.id, is_reread: true });
      await queue({ type: 'reread', record_id: entry.id }, id, ['sends'], (store) => store('sends').put(send, id));
      await load();
      push();
    },
    /** @param {string} text */
    send: async (text) => {
      const id = await share(text);
      push();
      return id;
    },
    /** @param {Send} send */
    retry: async (send) => {
      await queue({ type: 'retry', share_id: /** @type {string} */ (send.id) }, undefined, ['sends'], (store) =>
        store('sends').put({ ...send, state: 'waiting_laptop', error: null, left_at: Date.now() }, /** @type {string} */ (send.id)),
      );
      push();
    },
    /** @param {Send} send */
    forget: async (send) => {
      await write(['sends'], (store) => store('sends').put({ ...send, forgotten: true }, /** @type {string} */ (send.id)));
      await load();
    },
    resync: async () => {
      await queue({ type: 'resync' });
      push();
    },
    push,
  };
};
