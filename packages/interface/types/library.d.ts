// Ce que le PC donne à l'app. Les noms suivent `CONTEXT.md` ; chaque type cite son modèle en Rust.
// Un champ facultatif (`?`) peut manquer, `null` est une valeur reçue.

/** Une Entrée, avec sa Fiche et ce que la personne y a ajouté : `Entry` dans `src/agent/entries.rs`. */
interface Entry {
  id: string;
  capture_id: string;
  url: string | null;
  /** Un profil arrive en `reel`, avec ses `posts` : voir `kindOf`. */
  kind: 'reel' | 'page' | 'pdf' | 'text';
  site: string | null;
  file_name: string | null;
  page_count: number | null;
  platform: string | null;
  author: string | null;
  handle: string | null;
  published_at: string | null;
  /** En secondes, comme `captured_at`. */
  added_at: number;
  captured_at: number;
  /** L'Agent qui l'a ajoutée. */
  added_by?: string;
  title: string;
  theme: string;
  described: boolean;
  undescribed?: 'no_model' | 'waiting' | 'blocked' | 'failed' | 'not_asked';
  summary: string | null;
  points: string[];
  tools: string | null;
  detail?: Detail;
  visual: string | null;
  caption: string | null;
  transcript: string | null;
  transcript_uncertain: boolean;
  voice?: string;
  text: string | null;
  duration_secs: number | null;
  media: { artifact_id: string; mime: string }[];
  has_thumbnail: boolean;
  note: string | null;
  dictation?: { state: 'waiting' } | { state: 'tidied'; original: string };
  statements: { id: string; text: string; origin: string }[];
  search_terms: string[];
  /** Les derniers posts d'un profil. */
  posts?: ProfilePost[];
  /** Les versions d'avant d'une page relue. */
  earlier?: { capture_id: string; captured_at: number; summary: string | null; points: string[]; text: string | null }[];
  /** Ajoutées par l'app, le temps de copier la Fiche pour Claude. */
  pictures?: KeyImage[];
}

/** `ProfilePost` dans `src/agent/entries.rs`. */
interface ProfilePost {
  id: string;
  url: string;
  kind: 'reel' | 'carousel' | 'image';
  caption: string;
  published_at?: number;
  cover?: string;
}

/** La partie détaillée : `EntryDetail` dans `src/agent/entries.rs`. */
interface Detail {
  capture_id: string;
  sections: { title: string; items: DetailItem[] }[];
  screens: { artifact_id: string; time_secs?: number; text: string; shows: string }[];
  unspecified: string[];
}

interface DetailItem {
  text: string;
  values: string[];
  reason?: string;
  origin?: 'said' | 'written';
  artifact_id?: string;
  time_secs?: number;
}

/** Ce que l'app lit de `KeyImage` dans `src/agent/key_images.rs`, avec l'adresse qu'elle lui donne. */
interface KeyImage {
  artifact_id: string;
  time_secs?: number;
  path: string;
  url?: string;
  /** Rang parmi les images proposées, la plus utile en premier. */
  rank: number;
}

/** Un Envoi vu du PC : `Send` dans `src/agent/sends.rs`. */
interface LaptopSend {
  job_id: string;
  position: number;
  url: string | null;
  title: string | null;
  state: 'queued' | 'capturing' | 'describing' | 'done' | 'failed';
  entry_id: string | null;
  capture_id: string | null;
  error: { code: string; message: string } | null;
  sent_at: number;
  is_reread: boolean;
}

/** Un Envoi gardé par le téléphone, qui le suit depuis le partage. */
interface PhoneSend {
  id: string;
  state: 'waiting_network' | 'waiting_laptop' | 'queued' | 'capturing' | 'done' | 'failed';
  entry_id: string | null;
  sent_at: number;
  url?: string;
  title?: string | null;
  error?: { message: string } | null;
  /** La Source avait déjà sa Fiche. */
  known?: boolean;
  is_reread?: boolean;
  capture_id?: string | null;
  forgotten?: boolean;
  /** En millisecondes : quand il est parti vers le relais. */
  left_at?: number;
  updated_at?: string;
}

/** Une session d'un Agent : `Session` dans `src/agent/sessions.rs`. */
interface Session {
  id: string;
  assistant: string;
  folder: string | null;
  started_at: number;
  seen_at: number;
  ended_at: number | null;
  searches: string[];
  records: { entry_id: string; action: 'read' | 'edited' | 'added' }[];
}

/** `Overview` dans `src/agent/assistants.rs`. */
interface Assistants {
  known: { id: string; name: string; is_installed: boolean; is_connected: boolean }[];
  sessions: Session[];
}

/** L'IA branchée sur le PC : `Known` dans `src/agent/own_ai.rs`. */
interface Ai {
  service: 'openai' | 'anthropic' | 'ollama' | 'compatible';
  host: string | null;
  base_url: string | null;
  model: string;
  is_on_this_pc: boolean;
  key: 'keyring' | 'private_file' | 'config_file' | null;
  has_failed_trial: boolean;
  sends_documents: boolean;
}

/** `Device` dans `src/agent/devices.rs`. Les dates sont en secondes. */
interface Device {
  id: string;
  name: string | null;
  kind: 'phone' | 'tablet' | 'browser' | 'other' | null;
  added_at: number | null;
  seen_at: number | null;
}

/** Les réglages du PC : `read_setup` dans `src/agent/serve.rs`. */
interface Setup {
  model: { state: 'ready' } | { state: 'downloading'; percent: number; total_bytes: number } | { state: 'failed'; message: string };
  relay: { url: string; is_public: boolean; origin: 'app' | 'config' | null; configured_url: string | null };
  ai: { current: Ai | null; configured: Ai | null };
  devices: Device[];
  here: string | null;
  /** `null` : la fenêtre n'est pas installée sur ce PC. */
  opens_with_session: boolean | null;
}

/** Ce que les écrans affichent, sur le PC. */
interface LaptopState {
  kind: 'laptop';
  entries: Entry[];
  themes: string[];
  sends: LaptopSend[];
  /** Les parties détaillées demandées et pas encore là. */
  details: { capture_id: string; error?: { message: string } | null }[];
  setup: Setup | null;
  assistants: Assistants;
  online: boolean;
  loaded: boolean;
  /** Pourquoi la dernière lecture a échoué. */
  failure?: string | null;
}

/** Ce que les écrans affichent, sur un téléphone ou dans un navigateur relié. */
interface PhoneState {
  kind: 'phone';
  entries: Entry[];
  themes: string[];
  sends: PhoneSend[];
  assistants: Assistants;
  online: boolean;
  loaded: boolean;
  /** Dernier message reçu du PC, en secondes. */
  heardAt?: number;
  /** `undefined` : le PC ne l'a pas encore dit. `null` : il n'a pas de modèle distant. */
  modelHost?: string | null;
  ai?: SharedAi | null;
  unreadable?: number;
  receiving?: boolean;
  /** Le PC a retiré cet appareil. */
  revoked?: boolean;
}
