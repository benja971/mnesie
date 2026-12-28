export const REPO = 'https://github.com/benja971/scriptor';
export const WEB_APP = 'https://app-scriptor.benjamin-niddam.dev';

/**
 * Le relais ouvert à tous. Tant que `open` vaut `false`, le site n'en parle pas et
 * `/confidentialite.html` n'existe pas. `SCRIPTOR_RELAY=open` montre ces textes pendant les essais.
 */
export const RELAY = { open: process.env.SCRIPTOR_RELAY === 'open', host: 'hébergeur à préciser' };

/**
 * Les adresses des fichiers de la dernière version publiée, ou `null` pour un fichier qu'elle n'a pas.
 * Le site ne porte ainsi aucun numéro de version : il suffit de le reconstruire quand un fichier apparaît.
 * `SCRIPTOR_FILES`, une liste de noms, remplace la question à GitHub pendant les essais.
 */
export const findDownloads = async (names) => {
  const known = await publishedFiles();
  return names.map((name) => (known.includes(name) ? `${REPO}/releases/latest/download/${name}` : null));
};

const publishedFiles = async () => {
  if (process.env.SCRIPTOR_FILES !== undefined) return process.env.SCRIPTOR_FILES.split(',');
  try {
    const response = await fetch('https://api.github.com/repos/benja971/scriptor/releases/latest', {
      headers: process.env.GITHUB_TOKEN ? { authorization: `Bearer ${process.env.GITHUB_TOKEN}` } : {},
    });
    if (!response.ok) throw new Error(`GitHub répond ${response.status}`);
    return (await response.json()).assets.map(({ name }) => name);
  } catch (error) {
    // En ligne, un bouton manquant passerait inaperçu : mieux vaut ne pas publier.
    if (process.env.CI) throw error;
    console.warn(`Dernière version inconnue (${error.message}) : les téléchargements s'affichent « bientôt ».`);
    return [];
  }
};
