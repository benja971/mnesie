// Client du relais : enveloppes chiffrées et routes HTTP, décrits dans relay/README.md.
const MAGIC = new TextEncoder().encode('SCR1');
const NONCE_BYTES = 12;
const LAPTOP = 'laptop';

export class RelayError extends Error {
  constructor(status) {
    super(`Le relais a répondu ${status}`);
    this.status = status;
  }
}

const fromBase64Url = (value) =>
  Uint8Array.from(atob(value.replaceAll('-', '+').replaceAll('_', '/')), (character) => character.charCodeAt(0));

const importKey = (bytes) => crypto.subtle.importKey('raw', bytes, 'AES-GCM', false, ['encrypt', 'decrypt']);

export const isPairingLink = (link) => /^https?:\/\/[^#]+#pair=v1\.[\w-]+\.[\w-]+\.[\w-]{43}$/.test(link);

// Lit `#pair=v1.<appareil>.<jeton>.<clé>`. La clé devient non exportable.
export const readPairing = async (hash) => {
  const [, value] = /^#pair=(.+)$/.exec(hash) ?? [];
  if (!value) return null;
  const [version, device, token, key, ...rest] = value.split('.');
  const bytes = version === 'v1' && device && token && key && !rest.length ? fromBase64Url(key) : [];
  if (bytes.length !== 32) throw new Error("Ce lien d'appairage est incomplet.");
  return { device, token, key: await importKey(bytes) };
};

const associated = (sender, recipient, messageId) =>
  new TextEncoder().encode(`${sender}\n${recipient}\n${messageId}`);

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

export const open = async (key, sender, recipient, messageId, envelope) => {
  if (MAGIC.some((byte, position) => envelope[position] !== byte)) throw new Error('Enveloppe inconnue');
  const iv = envelope.subarray(MAGIC.length, MAGIC.length + NONCE_BYTES);
  const additionalData = associated(sender, recipient, messageId);
  const sealed = envelope.subarray(MAGIC.length + NONCE_BYTES);
  const clear = await crypto.subtle.decrypt({ name: 'AES-GCM', iv, additionalData }, key, sealed);
  return JSON.parse(new TextDecoder().decode(clear));
};

export const connect = ({ device, token, key }) => {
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
    seal: (messageId, message) => seal(key, device, LAPTOP, messageId, message),
    deliver: (messageId, envelope) =>
      call(`devices/${LAPTOP}/messages/${messageId}`, { method: 'PUT', body: envelope }),
    list: async (after, wait, signal) =>
      (await (await call(`messages?after=${after}&wait=${wait}`, { signal })).json()).messages,
    read: async ({ seq, sender, message_id: messageId }) => {
      const response = await call(`messages/${seq}`);
      return open(key, sender, device, messageId, new Uint8Array(await response.arrayBuffer()));
    },
    acknowledge: ({ seq }) => call(`messages/${seq}`, { method: 'DELETE' }),
  };
};
