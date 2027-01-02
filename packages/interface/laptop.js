// Source de données du PC : le serveur local `mnesie serve`.
const LIBRARY_DELAY = 60_000;
// Après une demande de description, la personne en attend le résultat.
const DESCRIBING_DELAY = 5_000;
const DESCRIBING_WATCH = 600_000;
const ACTIVE = new Set(['queued', 'capturing', 'describing']);

const request = async (path, options) => {
  const response = await fetch(path, options);
  if (response.ok) return response;
  const body = await response.json().catch(() => null);
  throw new Error(body?.error?.message ?? `Mnésie a répondu ${response.status}`);
};

// Combien de changements ont abouti : une lecture partie avant le dernier est périmée.
let changes = 0;

const alter = async (path, options) => {
  try {
    return await request(path, options);
  } finally {
    changes += 1;
  }
};

const write = (method, path, body, options) =>
  alter(path, { method, headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body), ...options });

// Le relais, lui, répond 404. Une erreur du serveur local s'affiche dans l'app.
export const isLaptop = async () => {
  if (!['localhost', '127.0.0.1', '[::1]'].includes(location.hostname)) return false;
  try {
    const response = await fetch('/api/sends');
    return response.status !== 404 && response.headers.get('Content-Type') === 'application/json';
  } catch {
    return false;
  }
};

export const openLaptop = () => {
  let changed = () => {};
  let timer;
  let readAt = 0;
  let describedAt = 0;
  const seen = {};
  /** @type {LaptopState} */
  const state = { kind: 'laptop', entries: [], themes: [], sends: [], details: [], setup: null, assistants: { known: [], sessions: [] }, online: true, loaded: false };

  // Compare le texte reçu : l'écran ne bouge que si le contenu a changé.
  const read = async (path) => {
    let text;
    let before;
    do {
      before = changes;
      text = await (await request(path)).text();
    } while (before !== changes);
    if (seen[path] === text) return false;
    seen[path] = text;
    Object.assign(state, JSON.parse(text));
    return true;
  };

  const readLibrary = async () => {
    const moved = await read('/api/library');
    readAt = Date.now();
    return moved;
  };

  const isDownloading = () => state.setup?.model.state === 'downloading';

  const isDescribing = () => Date.now() - describedAt < DESCRIBING_WATCH && state.entries.some(({ undescribed }) => undescribed === 'waiting');

  const refresh = async () => {
    clearTimeout(timer);
    let moved = false;
    try {
      // La bibliothèque est longue à lire : un Envoi qui avance l'annonce, sinon une
      // lecture par minute suffit.
      const wanted = !state.loaded || Boolean(state.failure) || Date.now() - readAt > (isDescribing() ? DESCRIBING_DELAY : LIBRARY_DELAY);
      const libraryFirst = wanted && (await readLibrary());
      const sendsMoved = await read('/api/sends');
      const libraryMoved = libraryFirst || (sendsMoved && !wanted && (await readLibrary()));
      const setupMoved = await read('/api/setup');
      const assistantsMoved = await read('/api/assistants');
      moved = sendsMoved || libraryMoved || setupMoved || assistantsMoved || !state.online || !state.loaded;
      state.online = true;
      state.loaded = true;
      state.failure = null;
    } catch (error) {
      moved = state.online || state.failure !== error.message;
      state.online = !(error instanceof TypeError);
      state.failure = error.message;
    }
    if (moved) changed();
    const active = state.sends.some((send) => ACTIVE.has(send.state)) || state.details.some(({ error }) => !error);
    timer = setTimeout(refresh, document.hidden ? 60_000 : active || isDownloading() || isDescribing() ? 2_000 : 10_000);
  };

  // Seule la fenêtre du PC en reçoit : un navigateur n'a pas ce canal.
  const files = globalThis.webkit?.messageHandlers?.files;

  return {
    state,
    /** Ajoute les fichiers de ces rangs dans le dernier dépôt, et dit ce que chacun est devenu. */
    sendFiles:
      files &&
      (async (ranks) => {
        const id = await files.postMessage(ranks);
        return (await (await write('POST', '/api/drops', { id })).json()).files;
      }),
    reload: () => {
      readAt = 0;
      return refresh();
    },
    start: (listener) => {
      changed = listener;
      document.addEventListener('visibilitychange', () => document.hidden || refresh());
      return refresh();
    },
    thumbnail: async (entry) => (entry.has_thumbnail ? `/api/thumbnails/${entry.capture_id}` : null),
    media: (entry) =>
      entry.media.map(({ artifact_id: id, mime }) => ({ mime, url: `/api/media/${entry.capture_id}/${id}` })),
    pictures: async (entry) => {
      const { images } = await (await request(`/api/key-images/${entry.capture_id}`)).json();
      return images.map((image) => ({ ...image, url: `/api/key-images/${entry.capture_id}/${image.artifact_id}` }));
    },
    /** Une image de cette Capture, réduite puis entière. */
    shot: (captureId, id) => ({ small: `/api/key-images/${captureId}/${id}`, full: `/api/media/${captureId}/${id}` }),
    detail: async (entry) => {
      await write('POST', `/api/details/${entry.capture_id}`);
      // La demande est acceptée : l'app le dit sans attendre la prochaine lecture.
      state.details = [...state.details.filter(({ capture_id: id }) => id !== entry.capture_id), { capture_id: entry.capture_id }];
      seen['/api/sends'] = null;
      changed();
      await refresh();
    },
    cover: async (entry, post) => (post.cover ? `/api/media/${entry.capture_id}/${post.cover}` : null),
    annotate: async (entry, change) => {
      // La demande va au bout même si la page se ferme.
      await write('PUT', `/api/entries/${entry.id}`, change, { keepalive: true });
      readAt = 0;
      await refresh();
    },
    remove: async (entry) => {
      await alter(`/api/entries/${entry.id}`, { method: 'DELETE' });
      readAt = 0;
      await refresh();
    },
    reread: async (entry) => {
      await alter(`/api/entries/${entry.id}/reread`, { method: 'POST' });
      await refresh();
    },
    restore: async (entry) => {
      await alter(`/api/entries/${entry.id}/restore`, { method: 'POST' });
      readAt = 0;
      await refresh();
    },
    /** Rend l'identifiant de la fiche si ce lien est déjà gardé. */
    send: async (text) => {
      const { known_entry_id: known } = await (await write('POST', '/api/sends', { url: text })).json();
      // Cette fiche a pu perdre sa signature, ou revenir d'un retrait.
      if (known) readAt = 0;
      await refresh();
      return known;
    },
    relayHealth: async () => (await (await request('/api/relay')).json()).health,
    /** Rend l'adresse du relais s'il peut servir. Rien ne change encore. */
    checkRelay: async (relay) => (await (await write('POST', '/api/relay/check', relay)).json()).url,
    changeRelay: async (relay) => {
      const outcome = await (await write('PUT', '/api/relay', relay)).json();
      await refresh();
      return outcome;
    },
    /** Les modèles d'Ollama sur ce PC qui lisent les images. */
    localModels: async () => (await request('/api/ai/local-models')).json(),
    /** Essaie une IA avec une image de Mnésie. Rien ne change encore. */
    checkAi: async (ai) => (await write('POST', '/api/ai/check', ai)).json(),
    connectAi: async (ai) => {
      await write('PUT', '/api/ai', ai);
      // Une fiche sans description dit autre chose.
      readAt = 0;
      await refresh();
    },
    /** Fait décrire des fiches déjà gardées, une par une. */
    describe: async (entries) => {
      await write('POST', '/api/ai/describe', { capture_ids: entries.map(({ capture_id: id }) => id) });
      describedAt = Date.now();
      readAt = 0;
      await refresh();
    },
    /** Envoie, ou garde ici, les documents des prochains partages. */
    sendDocuments: async (wanted) => {
      await write('PUT', '/api/ai/documents', { sends_documents: wanted });
      await refresh();
    },
    unplugAi: async () => {
      await alter('/api/ai', { method: 'DELETE' });
      readAt = 0;
      await refresh();
    },
    /** Reprend l'IA de config.toml. */
    restoreAi: async () => {
      await alter('/api/ai/restore', { method: 'POST' });
      readAt = 0;
      await refresh();
    },
    invite: async () => {
      const invitation = await (await alter('/api/devices', { method: 'POST' })).json();
      await refresh();
      return invitation;
    },
    /** Ouvre, ou non, la fenêtre à chaque ouverture de session. */
    openWithSession: async (wanted) => {
      await write('PUT', '/api/startup', { opens_with_session: wanted });
      await refresh();
    },
    connectAssistant: async (id) => {
      await alter(`/api/assistants/${id}`, { method: 'PUT' });
      await refresh();
    },
    disconnectAssistant: async (id) => {
      await alter(`/api/assistants/${id}`, { method: 'DELETE' });
      await refresh();
    },
    renameDevice: async (id, name) => {
      await write('PUT', `/api/devices/${id}`, { name });
      await refresh();
    },
    revoke: async (name) => {
      await alter(`/api/devices/${name}`, { method: 'DELETE' });
      await refresh();
    },
    forget: async (send) => {
      await alter(`/api/sends/${send.job_id}/${send.position}`, { method: 'DELETE' });
      await refresh();
    },
    retry: async (send) => {
      await write('POST', '/api/sends', { url: send.url });
      await refresh();
    },
  };
};
