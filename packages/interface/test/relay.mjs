// Relais en mémoire, pour les tests : les routes de apps/relay/README.md dont l'app se sert.
// `MNESIE_RELAY` désigne un vrai binaire du relais, testé à la place.
import { spawn } from 'node:child_process';
import { createHash, randomBytes, webcrypto } from 'node:crypto';
import { once } from 'node:events';
import { mkdtempSync, readFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { extname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { open, seal } from '../relay.js';

const APP = fileURLToPath(new URL('..', import.meta.url));
const MIMES = { '.html': 'text/html', '.css': 'text/css', '.js': 'text/javascript', '.svg': 'image/svg+xml', '.png': 'image/png', '.woff2': 'font/woff2', '.webmanifest': 'application/manifest+json' };
const PORT = 8431;
const sha256 = (value) => createHash('sha256').update(value).digest('hex');

const serve = (state) => async (request, response) => {
  const url = new URL(request.url, 'http://relay');
  const reply = (status, body = '', type = 'application/json') => response.writeHead(status, { 'Content-Type': type }).end(body);
  const chunks = [];
  for await (const chunk of request) chunks.push(chunk);
  const body = Buffer.concat(chunks);
  const [, version, resource, first, , last] = url.pathname.split('/');
  if (version !== 'v1') {
    if (request.method !== 'GET') return reply(405);
    const file = url.pathname === '/' ? '/index.html' : url.pathname;
    try {
      return reply(200, readFileSync(join(APP, file)), MIMES[extname(file)]);
    } catch {
      return reply(404);
    }
  }
  const token = sha256((request.headers.authorization ?? '').replace('Bearer ', ''));
  if (resource === 'relay') return reply(200, '{"signup":"open"}');
  if (resource === 'accounts') {
    state.devices.set('laptop', token);
    return reply(201);
  }
  const caller = [...state.devices].find(([, known]) => known === token)?.[0];
  if (!caller) return reply(401);
  if (resource === 'account') {
    if (request.method === 'GET') return reply(200, JSON.stringify({ id: 'essai', created_at: 0, devices: state.devices.size - 1, stored_bytes: 0 }));
    state.devices.clear();
    return reply(204);
  }
  if (resource === 'devices' && last) {
    const known = state.messages.find((message) => message.sender === caller && message.message_id === last);
    if (known) return reply(known.body.equals(body) ? 200 : 409);
    state.messages.push({ seq: (state.seq += 1), message_id: last, sender: caller, recipient: first, size: body.length, received_at: Math.floor(Date.now() / 1000), body });
    state.wake.splice(0).forEach((wake) => wake());
    return reply(201);
  }
  if (resource === 'devices') {
    if (request.method === 'DELETE') return reply(state.devices.delete(first) ? 204 : 404);
    state.devices.set(first, JSON.parse(body).token_sha256);
    return reply(201);
  }
  const mine = () => state.messages.filter((message) => message.recipient === caller && !message.gone);
  if (first) {
    const message = mine().find(({ seq }) => seq === Number(first));
    if (!message) return reply(404);
    if (request.method !== 'DELETE') return reply(200, message.body, 'application/octet-stream');
    message.gone = true;
    return reply(204);
  }
  const waiting = () => mine().filter(({ seq }) => seq > Number(url.searchParams.get('after')));
  const deadline = Date.now() + Number(url.searchParams.get('wait')) * 1000;
  while (!waiting().length && Date.now() < deadline && !response.destroyed) {
    await new Promise((resolve) => {
      const timer = setTimeout(resolve, deadline - Date.now());
      state.wake.push(() => (clearTimeout(timer), resolve()));
      response.on('close', () => (clearTimeout(timer), resolve()));
    });
  }
  return reply(200, JSON.stringify({ expired_at: state.expiredAt, messages: waiting().slice(0, 100).map(({ body: _, recipient: __, gone: ___, ...message }) => message) }));
};

const startFake = (laptopToken) => {
  const state = { seq: 0, devices: new Map([['laptop', sha256(laptopToken)]]), messages: [], wake: [] };
  let server;
  return {
    expire: () => (state.expiredAt = Math.floor(Date.now() / 1000)),
    waiting: (device) => state.messages.filter(({ recipient, gone }) => recipient === device && !gone).length,
    up: async () => {
      server = createServer(serve(state)).listen(PORT, '127.0.0.1');
      await once(server, 'listening');
    },
    down: async () => {
      if (!server?.listening) return;
      server.close();
      server.closeAllConnections();
      await once(server, 'close');
    },
  };
};

const startReal = (binary, laptopToken) => {
  const env = {
    ...process.env,
    MNESIE_RELAY_LAPTOP_TOKEN_SHA256: sha256(laptopToken),
    MNESIE_RELAY_LISTEN: `127.0.0.1:${PORT}`,
    MNESIE_RELAY_DATABASE: join(mkdtempSync(join(tmpdir(), 'relay-')), 'relay.db'),
    MNESIE_RELAY_APP: APP,
    MNESIE_RELAY_SIGNUP: 'open',
  };
  let running;
  return {
    up: async () => {
      running = spawn(binary, { env, stdio: ['ignore', 'ignore', 'inherit'] });
      while (!(await fetch(`http://localhost:${PORT}/health`).catch(() => null))?.ok) await new Promise((resolve) => setTimeout(resolve, 50));
    },
    down: async () => {
      if (!running || running.signalCode || running.exitCode !== null) return;
      running.kill('SIGKILL');
      await once(running, 'exit');
    },
  };
};

// Un relais et le laptop qui lui parle, avec les mêmes enveloppes que l'app.
export const startRelay = async () => {
  const token = randomBytes(32).toString('base64url');
  const relay = process.env.MNESIE_RELAY ? startReal(process.env.MNESIE_RELAY, token) : startFake(token);
  await relay.up();
  const origin = `http://localhost:${PORT}`;
  // Sans `Connection: close`, l'appel suivant reprendrait la connexion d'un relais arrêté.
  const call = async (path, options) => {
    const response = await fetch(`${origin}/v1/${path}`, { ...options, headers: { Connection: 'close', Authorization: `Bearer ${token}`, 'Content-Type': 'application/json' } });
    if (!response.ok) throw new Error(`${path} : ${response.status}`);
    return response;
  };
  const keys = new Map();
  let after = 0;
  return {
    ...relay,
    origin,
    pair: async (device) => {
      const deviceToken = randomBytes(32).toString('base64url');
      const bytes = randomBytes(32);
      keys.set(device, await webcrypto.subtle.importKey('raw', bytes, 'AES-GCM', false, ['encrypt', 'decrypt']));
      await call(`devices/${device}`, { method: 'PUT', body: JSON.stringify({ token_sha256: sha256(deviceToken) }) });
      return `${origin}/#pair=v1.${device}.${deviceToken}.${bytes.toString('base64url')}`;
    },
    revoke: (device) => call(`devices/${device}`, { method: 'DELETE' }),
    send: async (device, message) => {
      const id = webcrypto.randomUUID();
      const body = await seal(keys.get(device), 'laptop', device, id, { v: 1, ...message });
      await call(`devices/${device}/messages/${id}`, { method: 'PUT', body });
    },
    // Attend le prochain message du téléphone, par tranches de 10 secondes. Sa visite, qui part
    // à chaque ouverture, n'est pas une demande : elle est lue au passage.
    next: async function next(tries = 1) {
      let message;
      for (let left = tries; !message && left; left -= 1) {
        [message] = (await (await call(`messages?after=${after}&wait=10`)).json()).messages;
      }
      if (!message) throw new Error(`Aucun message du téléphone en ${tries * 10} secondes`);
      after = message.seq;
      const envelope = new Uint8Array(await (await call(`messages/${message.seq}`)).arrayBuffer());
      const content = await open(keys.get(message.sender), message.sender, 'laptop', message.message_id, envelope);
      await call(`messages/${message.seq}`, { method: 'DELETE' });
      return content.type === 'device' ? next(tries) : { id: message.message_id, ...content };
    },
  };
};

// Un relais qui demande un code pour inscrire un PC, sans rien de plus.
export const startCodeRelay = async (code) => {
  const server = createServer(async (request, response) => {
    const chunks = [];
    for await (const chunk of request) chunks.push(chunk);
    if (request.url === '/v1/relay') return response.end('{"signup":"code"}');
    const isRight = JSON.parse(Buffer.concat(chunks).toString() || '{}').code === code;
    return response.writeHead(isRight ? 201 : 403).end(isRight ? '{}' : '{"error":"wrong_code"}');
  }).listen(0, '127.0.0.1');
  await once(server, 'listening');
  return { url: `http://127.0.0.1:${server.address().port}`, close: () => (server.closeAllConnections(), server.close()) };
};
