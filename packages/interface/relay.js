// Client du relais : enveloppes chiffrées et routes HTTP, décrits dans apps/relay/README.md.
const MAGIC = new TextEncoder().encode('SCR1');
const NONCE_BYTES = 12;
const LAPTOP = 'laptop';

/** @typedef {{ device: string, token: string, key: CryptoKey }} Pairing */
/** @typedef {{ seq: number, sender: string, message_id: string, received_at: number }} Envelope Un message en attente au relais. */

export class RelayError extends Error {
  /** @param {number} status */
  constructor(status) {
    super(`Le relais a répondu ${status}`);
    this.status = status;
  }
}

/** @param {string} value */
const fromBase64Url = (value) =>
  Uint8Array.from(atob(value.replaceAll('-', '+').replaceAll('_', '/')), (character) => character.charCodeAt(0));

/** @param {Uint8Array<ArrayBuffer>} bytes */
const importKey = (bytes) => crypto.subtle.importKey('raw', bytes, 'AES-GCM', false, ['encrypt', 'decrypt']);

/** @param {string} link */
export const isPairingLink = (link) => /^https?:\/\/[^#]+#pair=v1\.[\w-]+\.[\w-]+\.[\w-]{43}$/.test(link);

/**
 * Lit `#pair=v1.<appareil>.<jeton>.<clé>`. La clé devient non exportable.
 * @param {string} hash
 */
export const readPairing = async (hash) => {
  const [, value] = /^#pair=(.+)$/.exec(hash) ?? [];
  if (!value) return null;
  const [version, device, token, key, ...rest] = value.split('.');
  const bytes = version === 'v1' && device && token && key && !rest.length ? fromBase64Url(key) : [];
  if (bytes.length !== 32) throw new Error("Ce lien d'appairage est incomplet.");
  return { device, token, key: await importKey(/** @type {Uint8Array<ArrayBuffer>} */ (bytes)) };
};

/**
 * @param {string} sender
 * @param {string} recipient
 * @param {string} messageId
 */
const associated = (sender, recipient, messageId) =>
  new TextEncoder().encode(`${sender}\n${recipient}\n${messageId}`);

/**
 * @param {CryptoKey} key
 * @param {string} sender
 * @param {string} recipient
 * @param {string} messageId
 * @param {unknown} message
 * @param {Uint8Array<ArrayBuffer>} [nonce]
 */
export const seal = async (key, sender, recipient, messageId, message, nonce) => {
  const iv = nonce ?? crypto.getRandomValues(new Uint8Array(NONCE_BYTES));
  const additionalData = associated(sender, recipient, messageId);
  const clear = new TextEncoder().encode(JSON.stringify(message));
  const sealed = new Uint8Array(await crypto.subtle.encrypt({ name: 'AES-GCM', iv, additionalData }, key, clear));
  const envelope = new Uint8Array(MAGIC.length + iv.length + sealed.length);
  envelope.set(MAGIC);
  envelope.set(iv, MAGIC.length);
  envelope.set(sealed, MAGIC.length + iv.length);
  return envelope;
};

/**
 * @param {CryptoKey} key
 * @param {string} sender
 * @param {string} recipient
 * @param {string} messageId
 * @param {Uint8Array<ArrayBuffer>} envelope
 */
export const open = async (key, sender, recipient, messageId, envelope) => {
  if (MAGIC.some((byte, position) => envelope[position] !== byte)) throw new Error('Enveloppe inconnue');
  const iv = envelope.subarray(MAGIC.length, MAGIC.length + NONCE_BYTES);
  const additionalData = associated(sender, recipient, messageId);
  const sealed = envelope.subarray(MAGIC.length + NONCE_BYTES);
  const clear = await crypto.subtle.decrypt({ name: 'AES-GCM', iv, additionalData }, key, sealed);
  return JSON.parse(new TextDecoder().decode(clear));
};

/** @param {Pairing} pairing */
export const connect = ({ device, token, key }) => {
  /**
   * @param {string} path
   * @param {RequestInit} [options]
   */
  const call = async (path, options = {}) => {
    const response = await fetch(`/v1/${path}`, {
      ...options,
      cache: 'no-store',
      headers: { Authorization: `Bearer ${token}` },
    });
    if (!response.ok) throw new RelayError(response.status);
    return response;
  };
  return {
    /**
     * @param {string} messageId
     * @param {unknown} message
     */
    seal: (messageId, message) => seal(key, device, LAPTOP, messageId, message),
    /**
     * @param {string} messageId
     * @param {Uint8Array<ArrayBuffer>} envelope
     */
    deliver: (messageId, envelope) =>
      call(`devices/${LAPTOP}/messages/${messageId}`, { method: 'PUT', body: envelope }),
    /**
     * @param {number} after
     * @param {number} wait
     * @param {AbortSignal} [signal]
     * @returns {Promise<{ messages: Envelope[], expired_at?: number | null }>}
     */
    list: async (after, wait, signal) => (await call(`messages?after=${after}&wait=${wait}`, { signal })).json(),
    /** @param {Envelope} message */
    read: async ({ seq, sender, message_id: messageId }) => {
      const response = await call(`messages/${seq}`);
      return open(key, sender, device, messageId, new Uint8Array(await response.arrayBuffer()));
    },
    /** @param {Envelope} message */
    acknowledge: ({ seq }) => call(`messages/${seq}`, { method: 'DELETE' }),
  };
};
