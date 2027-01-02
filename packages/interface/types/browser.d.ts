// Ce que TypeScript ne sait pas de nos pages. Seule la vérification des types lit ce fichier.

/** Dans nos pages, un élément est du HTML ou du SVG : tous deux ont `dataset`, `focus` et `blur`. */
interface Element extends HTMLOrSVGElement {}

interface Window {
  /** Posé par `vendor/jsqr.js`. */
  jsQR?: (pixels: Uint8ClampedArray, width: number, height: number) => { data: string } | null;
}

interface WindowEventMap {
  /** Envoyé par la fenêtre du PC : voir `apps/desktop/src/files.rs`. */
  'mnesie-files': CustomEvent<{ step: string; files: { name: string; size?: number; isFolder?: boolean }[] }>;
  /** Reçus par `sw.js` seulement, comme les trois suivants. */
  install: ExtendableEvent;
  activate: ExtendableEvent;
  fetch: FetchEvent;
  sync: SyncEvent;
}

/** Chrome seulement. */
interface Navigator {
  userAgentData?: { getHighEntropyValues?: (names: string[]) => Promise<{ model?: string }> };
}

/** Chrome seulement. */
interface ServiceWorkerRegistration {
  sync?: { register: (tag: string) => Promise<void> };
}

/** Le `self` de `sw.js`. Les vrais types d'un service worker entrent en conflit avec ceux d'une page. */
interface WorkerScope extends EventTarget {
  clients: { claim: () => Promise<void> };
  registration: ServiceWorkerRegistration;
  skipWaiting: () => Promise<void>;
}

interface ExtendableEvent extends Event {
  waitUntil: (work: Promise<unknown>) => void;
}

interface FetchEvent extends ExtendableEvent {
  request: Request;
  respondWith: (response: Promise<Response>) => void;
}

interface SyncEvent extends ExtendableEvent {
  tag: string;
}

/** La fenêtre du PC (WebKitGTK) : voir `apps/desktop`. Absente d'un navigateur. */
declare var webkit: { messageHandlers?: Partial<Record<'files' | 'mnesie' | 'frame' | 'copy', { postMessage: (message: unknown) => any }>> } | undefined;

/** Posé par `keepNotes`, appelé par la fenêtre du PC. */
declare var saveNotes: (() => Promise<unknown>) | undefined;

/** Le pont de l'app Android : voir `apps/android/src/dev/niddam/mnesie/Bridge.java`. */
interface AndroidBridge {
  pair: (link: string) => boolean;
  keep: (id: string, envelope: string) => void;
  delivered: (id: string) => void;
  received: (retry: boolean) => void;
  shares: () => string;
  shareRead: (id: string) => void;
  readPart: (id: string, offset: number, length: number) => string;
  follow: () => void;
  insets: () => string;
  showKeyboard: () => void;
  copy: (text: string) => boolean;
  tap: () => void;
  leave: () => void;
}

/** Dans l'app Android seulement. */
declare var MnesieAndroid: AndroidBridge | undefined;
