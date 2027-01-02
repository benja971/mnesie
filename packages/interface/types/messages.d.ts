// Les messages entre le PC et ses appareils, une fois déchiffrés : voir `apps/relay/README.md`.
// `record_id` est l'`id` d'une Entrée, `share_id` celui d'un Envoi.

/** La note et le thème : un champ absent garde sa valeur, un champ vide l'efface. */
interface Remark {
  note?: string;
  theme?: string;
  /** La note vient de la dictée : le PC peut la nettoyer. */
  dictated?: boolean;
}

interface SharedFile {
  name: string;
  mime: string;
  size: number;
  sha256: string;
}

/** Du téléphone au PC : `FromPhone` dans `src/agent/sync.rs`. */
type ToLaptop =
  | { type: 'share'; text: string; shared_at: string }
  | { type: 'share_part'; share_id: string; index: number; data: string }
  | ({ type: 'share_file'; parts: number; shared_at: string } & SharedFile)
  | ({ type: 'annotate'; record_id?: string; share_id?: string; updated_at: string } & Remark)
  | { type: 'retry'; share_id: string }
  | { type: 'reread'; record_id: string }
  | { type: 'resync' }
  | { type: 'device'; name: string; kind: string };

/** L'IA du PC, telle qu'un téléphone la montre. Un PC plus ancien ne nomme que la machine. */
interface SharedAi {
  host: string;
  service?: string;
  model?: string;
  is_on_this_pc?: boolean;
  sends_documents?: boolean;
}

/** Du PC au téléphone, par `type`. Le téléphone ignore un message plus ancien que ce qu'il sait. */
interface FromLaptop {
  share_status: {
    share_id: string;
    state: 'queued' | 'running' | 'done' | 'failed';
    record_id: string | null;
    error: string | null;
    url: string;
    title: string | null;
    sent_at: number;
    updated_at: string;
    is_reread?: boolean;
    capture_id?: string | null;
  };
  record: { record_id: string; updated_at: string; record: Entry };
  record_removed: { record_id: string; updated_at: string };
  /** `covers` : les couvertures des posts d'un profil, par nom d'artefact. */
  thumbnail: { record_id: string; updated_at: string; mime: string; data: string; covers?: Record<string, string> };
  settings: { model_host: string | null; ai?: SharedAi | null; updated_at: string };
  assistants: Assistants & { updated_at: string };
  library: { record_ids: string[]; updated_at: string };
}
