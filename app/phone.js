// Source de données du téléphone : une copie locale des fiches, tenue à jour par le
// relais. Le service worker utilise les mêmes fonctions pour recevoir un partage.
import { RelayError, connect, readPairing } from './relay.js';

// Présent dans l'app Android : voir android/src/dev/niddam/scriptor/Bridge.java.
export const android = globalThis.ScriptorAndroid;

const STORES = ['meta', 'records', 'thumbnails', 'sends', 'outbox'];
const REFUSED = new Set([400, 404, 409, 413]);
const RETRY_DELAY = 15_000;
const LISTEN_SECONDS = 25;

let opened;
const database = () => {
  opened ??= new Promise((resolve, reject) => {
    const request = indexedDB.open('scriptor', 1);
    request.onupgradeneeded = () => STORES.forEach((name) => request.result.createObjectStore(name));
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
  return opened;
};

const result = (request) =>
  new Promise((resolve, reject) => {
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });

// Rend la main une fois l'écriture sur le disque : l'accusé de réception en dépend.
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

const get = async (name, key) => result((await database()).transaction(name).objectStore(name).get(key));
const all = async (name) => result((await database()).transaction(name).objectStore(name).getAll());

const isNewer = (date, known) => !known || Date.parse(date) >= Date.parse(known);
const now = () => new Date().toISOString();

export const pairing = () => get('meta', 'pairing');

class ShareError extends Error {}

const linkIn = (text) => /https?:\/\/[^\s"<>]+/.exec(text)?.[0] ?? null;

// Même identifiant que `entries::entry_id_for_url` : il lie un partage à sa fiche.
const entryIdFor = async (link) => {
  const post = /^https?:\/\/(?:www\.)?instagram\.com\/(?:[^/]+\/)?(?:p|reels?|tv)\/(?!audio\/)([^/?#]+)/.exec(link ?? '')?.[1];
  if (!post) return null;
  const digest = await crypto.subtle.digest('SHA-256', new TextEncoder().encode(`social:instagram:${post}`));
  return [...new Uint8Array(digest)].map((byte) => byte.toString(16).padStart(2, '0')).join('').slice(0, 32);
};

const toBase64 = (bytes) => btoa(Array.from(bytes, (byte) => String.fromCharCode(byte)).join(''));

// Chiffre puis range un message : il partira dès que le réseau le permet.
const queue = async (message, id = crypto.randomUUID(), alongside = [], change = () => {}) => {
  const known = await pairing();
  if (!known) throw new Error("Ce téléphone n'est pas appairé.");
  const envelope = await connect(known).seal(id, { v: 1, ...message });
  await write(['outbox', ...alongside], (store) => {
    store('outbox').put({ id, type: message.type, envelope, queued_at: Date.now() }, id);
    return change(store);
  });
  android?.keep(id, toBase64(envelope));
  return id;
};

export const share = async (text, id = crypto.randomUUID()) => {
  const link = linkIn(text);
  if (!link) throw new ShareError('Aucun lien dans ce partage.');
  const send = { id, url: link, entry_id: await entryIdFor(link), state: 'waiting_network', sent_at: Date.now() / 1000 };
  await queue({ type: 'share', text, shared_at: now() }, id, ['sends'], (store) => store('sends').put(send, id));
  return id;
};

// Lit les partages gardés par Android. Un partage déjà rangé n'est pas chiffré deux fois :
// le relais refuserait la seconde enveloppe. Rend la route du dernier.
export const readAndroidShares = async () => {
  let route = null;
  for (const { id, text } of JSON.parse(android.shares())) {
    try {
      if (!(await get('sends', id))) await share(text, id);
      route = `#/partage/${id}`;
    } catch (error) {
      if (!(error instanceof ShareError)) throw error;
      route = `#/partage-refuse/${encodeURIComponent(error.message)}`;
    }
    android.shareRead(id);
  }
  return route;
};

// Le service worker envoie aussi : l'app ouverte apprend ainsi que l'état a changé.
const SENT = 'scriptor-sent';
const announceSent = () => {
  const channel = new BroadcastChannel(SENT);
  channel.postMessage(null);
  channel.close();
};

// Envoie ce qui attend, dans l'ordre. Le verrou évite un double envoi entre l'app et
// le service worker.
export const flush = () =>
  navigator.locks.request('scriptor-outbox', async () => {
    const known = await pairing();
    if (!known) return;
    const relay = connect(known);
    const waiting = (await all('outbox')).sort((left, right) => left.queued_at - right.queued_at);
    for (const { id, type, envelope } of waiting) {
      let refused = null;
      try {
        await relay.deliver(id, envelope);
      } catch (error) {
        if (!(error instanceof RelayError) || !REFUSED.has(error.status)) throw error;
        refused = error.message;
      }
      // D'abord Android : coupée entre les deux, l'app renverra et le relais reconnaîtra l'envoi.
      android?.delivered(id);
      await write(['outbox', 'sends'], async (store) => {
        store('outbox').delete(id);
        const send = type === 'share' && (await result(store('sends').get(id)));
        if (send?.state !== 'waiting_network') return;
        send.state = refused ? 'failed' : 'waiting_laptop';
        send.error = refused ? { message: refused } : null;
        store('sends').put(send, id);
      });
    }
    if (waiting.length) announceSent();
  });

const STATES = { queued: 'queued', running: 'capturing', done: 'done', failed: 'failed' };

const toBlob = ({ mime, data }) =>
  new Blob([Uint8Array.from(atob(data), (character) => character.charCodeAt(0))], { type: mime });

const APPLY = {
  share_status: async (store, message) => {
    // Un Envoi parti d'un autre appareil arrive avec son lien.
    const elsewhere = message.url && { id: message.share_id, url: message.url, state: 'waiting_laptop', sent_at: message.sent_at };
    const send = (await result(store('sends').get(message.share_id))) ?? elsewhere;
    if (!send || !isNewer(message.updated_at, send.updated_at)) return;
    const error = typeof message.error === 'string' ? { message: message.error } : (message.error ?? null);
    store('sends').put(
      {
        ...send,
        state: STATES[message.state] ?? send.state,
        entry_id: message.record_id ?? send.entry_id,
        error,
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
  thumbnail: async (store, { record_id: id, updated_at: date, ...image }) => {
    const known = await result(store('thumbnails').get(id));
    if (isNewer(date, known?.updated_at)) store('thumbnails').put({ blob: toBlob(image), updated_at: date }, id);
  },
  library: async (store, { record_ids: ids, updated_at: date }) => {
    const kept = new Set(ids);
    for (const id of await result(store('records').getAllKeys())) {
      if (!kept.has(id)) await APPLY.record_removed(store, { record_id: id, updated_at: date });
    }
  },
};

const CONTENT = ['records', 'thumbnails', 'sends', 'meta'];

// Reçoit tout ce qui attend. Rend `true` si la copie locale a changé.
const receive = (relay, progress, wait, signal) =>
  navigator.locks.request('scriptor-inbox', { signal }, async () => {
    let moved = false;
    for (;;) {
      const messages = await relay.list(progress.after, wait, signal);
      if (!messages.length) return moved;
      for (const message of messages) {
        let content;
        try {
          content = await relay.read(message);
        } catch (error) {
          if (error instanceof RelayError && error.status !== 404) throw error;
          if (error instanceof TypeError) throw error;
          // Illisible : il reste au relais, et l'app le signale.
          if (!(error instanceof RelayError)) progress.unreadable += 1;
          progress.after = message.seq;
          continue;
        }
        await write(CONTENT, async (store) => {
          await APPLY[content.type]?.(store, content);
          store('meta').put(message.received_at, 'heard_at');
        });
        await relay.acknowledge(message);
        progress.after = message.seq;
        moved = true;
      }
      wait = 0;
    }
  });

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
  let listening;
  let timer;
  const images = new Map();
  const progress = { after: 0, unreadable: 0 };
  const state = { kind: 'phone', entries: [], themes: [], sends: [], online: navigator.onLine, loaded: false };

  const load = async () => {
    const [records, sends, heard] = await Promise.all([all('records'), all('sends'), get('meta', 'heard_at')]);
    state.entries = records
      .filter(({ record }) => record)
      .map(({ record, local }) => ({ ...record, ...local?.change }))
      .sort((left, right) => right.added_at - left.added_at || left.id.localeCompare(right.id));
    state.themes = ['Dashboard', 'Liste', 'Interface', "Design avec l'IA", 'Conseil SaaS', 'Autre'];
    state.sends = sends.sort((left, right) => right.sent_at - left.sent_at);
    state.heardAt = heard;
    state.unreadable = progress.unreadable;
    state.loaded = true;
    changed();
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
        await flush();
        const moved = await receive(relay, progress, wait, control.signal);
        wait = LISTEN_SECONDS;
        const back = !state.online || state.revoked;
        state.online = true;
        state.revoked = false;
        if (moved || back) await load();
      }
    } catch (error) {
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

  return {
    state,
    start: async (listener) => {
      changed = listener;
      await load();
      document.addEventListener('visibilitychange', () => {
        if (document.hidden) listening?.abort();
        else load().then(listen);
      });
      window.addEventListener('online', listen);
      new BroadcastChannel(SENT).addEventListener('message', load);
      listen();
    },
    thumbnail: async (entry) => {
      const stored = await get('thumbnails', entry.id);
      if (!stored) return null;
      const known = images.get(entry.id);
      if (known?.date === stored.updated_at) return known.url;
      if (known) URL.revokeObjectURL(known.url);
      const url = URL.createObjectURL(stored.blob);
      images.set(entry.id, { url, date: stored.updated_at });
      return url;
    },
    // Les vidéos restent sur le laptop.
    media: () => [],
    annotate: async (entry, change) => {
      const date = now();
      await queue({ type: 'annotate', record_id: entry.id, ...change, updated_at: date }, undefined, ['records'], async (store) => {
        const known = await result(store('records').get(entry.id));
        if (known) {
          known.local = { change: { ...known.local?.change, ...change }, updated_at: date };
          store('records').put(known, entry.id);
        }
      });
      push();
    },
    annotateShare: async (id, change) => {
      await queue({ type: 'annotate', share_id: id, ...change, updated_at: now() });
      push();
    },
    send: async (text) => {
      const id = await share(text);
      push();
      return id;
    },
    retry: async (send) => {
      await queue({ type: 'retry', share_id: send.id }, undefined, ['sends'], (store) =>
        store('sends').put({ ...send, state: 'waiting_laptop', error: null }, send.id),
      );
      push();
    },
    resync: async () => {
      await queue({ type: 'resync' });
      push();
    },
    push,
  };
};
