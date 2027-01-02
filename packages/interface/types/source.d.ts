// La source des données, telle que les écrans la voient : le serveur de ce PC (`laptop.js`) ou la
// copie du téléphone (`phone.js`). Une fonction facultative manque à l'une des deux.

/** Un Envoi, vu du PC ou du téléphone, ou une ligne que la fenêtre d'ajout écrit elle-même. */
interface Send {
  /** Sur le PC, `job_id` et `position` en tiennent lieu. */
  id?: string;
  job_id?: string;
  position?: number;
  /** `known` : la Source avait déjà sa Fiche. */
  state: LaptopSend['state'] | PhoneSend['state'] | 'known';
  url?: string | null;
  title?: string | null;
  entry_id?: string | null;
  capture_id?: string | null;
  error?: { code?: string; message: string } | null;
  sent_at?: number;
  known?: boolean;
  is_reread?: boolean;
}

/** L'état d'un PC ou d'un téléphone. Ce qu'un seul des deux donne est facultatif. */
interface AppState {
  kind: 'laptop' | 'phone';
  entries: Entry[];
  themes: string[];
  sends: Send[];
  assistants: Assistants;
  online: boolean;
  loaded: boolean;
  details?: LaptopState['details'];
  setup?: Setup | null;
  failure?: string | null;
  heardAt?: number;
  modelHost?: string | null;
  ai?: SharedAi | null;
  unreadable?: number;
  receiving?: boolean;
  revoked?: boolean;
}

/** Ce que la personne change sur une fiche. */
type Change = Partial<Pick<Entry, 'note' | 'theme'>> & { dictated?: boolean };

interface Source {
  state: AppState;
  start(listener: () => void): Promise<void>;
  thumbnail(entry: Entry): Promise<string | null>;
  cover(entry: Entry, post: ProfilePost): Promise<string | null>;
  media(entry: Entry): { mime: string; url: string }[];
  annotate(entry: { id: string }, change: Change, shareId?: string): Promise<void>;
  reread(entry: Entry): Promise<void>;
  /** Sur le PC. */
  describe?(entries: Entry[]): Promise<void>;
  /** Rend l'identifiant de la Fiche si ce lien est déjà gardé. Sur un téléphone, celui de l'Envoi. */
  send(text: string): Promise<string | null | undefined>;
  retry(send: Send): Promise<void>;
  forget(send: Send): Promise<void>;
  /** Sur un téléphone. */
  annotateShare?(id: string, change: Change): Promise<void>;
  resync?(): Promise<void>;
  push?(): Promise<void>;
  /** Dans la fenêtre du PC. */
  sendFiles?: false | null | ((ranks: number[]) => Promise<{ name: string; state: 'queued' | 'known' | 'refused'; entry_id?: string; reason?: string }[]>);
  /** Sur le PC. */
  reload?(): Promise<void>;
  pictures?(entry: Entry): Promise<KeyImage[]>;
  shot?(captureId: string, id: string): { small: string; full: string };
  detail?(entry: Entry): Promise<void>;
  remove?(entry: Entry): Promise<void>;
  restore?(entry: Entry): Promise<void>;
}

/** Le PC, avec ce que règlent ses Paramètres. */
type LaptopSource = ReturnType<typeof import('../laptop.js').openLaptop>;
