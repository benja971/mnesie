// Les souvenirs du mur, tous inventés, sur des photos libres. Un visuel par entrée, dans `cards/art.mjs`.
const reel = (id, color, title, source, pieces, summary, points, terms) => ({ id, color, title, source, pieces, summary, points, terms, tall: true });
const sheet = (...fields) => ({ ...reel(...fields), tall: false });

const SAID = 'Ce qui est dit';
const SEEN = 'Ce qu’on voit';
const WRITTEN = 'Ce qui est écrit';

export const MEMORIES = [
  reel('courbe', '#8790f5', 'Un tableau de bord, une seule métrique', '@studio.nord · 0:42', [[SAID, 'Si tout est important, plus rien ne l’est.'], [SEEN, 'Courbe violette sur fond sombre, grand chiffre'], [WRITTEN, '48 210 €, +12,4 %']], 'Un grand chiffre, sa courbe, puis trois indicateurs. Le reste est retiré.', ['Une métrique principale par écran', 'Trois indicateurs secondaires au plus'], ['dashboard', 'graphique', 'graphe', 'statistiques', 'chiffre', 'violet', 'mauve', 'courbe', 'saas', 'argent']),
  reel('crepe', '#f0a04b', 'La pâte à crêpes de ma grand-mère', '@cuisine.rapide · 0:38', [[SAID, 'La farine d’abord, le lait petit à petit.'], [SEEN, 'Une crêpe dorée dans une poêle carrée'], [WRITTEN, 'zéro grumeau']], 'La farine et les œufs d’abord, puis le lait en trois fois.', ['250 g de farine, 4 œufs, 50 cl de lait', 'Une heure de repos'], ['recette', 'cuisine', 'grumeaux', 'sans grumeaux', 'pancake', 'dessert', 'poêle', 'orange', 'jaune']),
  reel('tram', '#f4b91f', 'Le tram 28 avant la foule', '@valise.legere · 0:51', [[SAID, 'Prends-le avant huit heures.'], [SEEN, 'Un tramway jaune devant une façade claire'], [WRITTEN, 'Prazeres 28']], 'Le premier tram est presque vide et traverse les plus vieux quartiers.', ['Départ à Martim Moniz', 'Avant 8 h'], ['tramway', 'lisbonne', 'voyage', 'portugal', 'jaune', 'ville', 'transport']),
  reel('etoiles', '#6a9cf0', 'Photographier la Voie lactée', '@nuit.noire · 1:12', [[SAID, 'Trente secondes, pas plus, sinon les étoiles filent.'], [SEEN, 'Un ciel étoilé, une tente verte éclairée'], [WRITTEN, '30 secondes de pose']], 'Trépied, grande ouverture, trente secondes de pose.', ['Loin des villes', 'Mise au point à l’infini'], ['photo', 'étoile', 'ciel', 'nuit', 'camping', 'tente', 'montagne', 'astro', 'galaxie', 'bleu']),
  reel('mer', '#35c4b5', 'Nager en mer sans s’essouffler', '@longueur.utile · 0:47', [[SAID, 'Souffle sous l’eau, tout le temps.'], [SEEN, 'Un nageur de dos, de l’écume, une eau turquoise'], [WRITTEN, 'Rien à l’écran']], 'L’essoufflement vient de l’air gardé, pas du manque d’air.', ['Souffler dès que le visage est dans l’eau', 'Respirer tous les trois mouvements'], ['natation', 'nager', 'mer', 'vagues', 'crawl', 'sport', 'turquoise', 'eau', 'respiration']),
  reel('centrer', '#ec5a41', 'Arrête de tout centrer', '@studio.nord · 0:24', [[SAID, 'L’œil cherche un bord.'], [SEEN, 'Grand titre noir et rouge, aligné à gauche'], [WRITTEN, 'Arrête de tout centrer.']], 'Un bord commun à gauche rend une page plus facile à parcourir.', ['Choisir un bord et s’y tenir', 'Centrer seulement un texte très court'], ['typographie', 'design', 'alignement', 'titre', 'mise en page', 'rouge', 'texte']),
  reel('bouture', '#6fb765', 'Bouturer un ficus dans un verre d’eau', '@balcon.vert · 0:33', [[SAID, 'Coupe juste sous un nœud.'], [SEEN, 'Grand titre clair sur fond vert'], [WRITTEN, 'Coupe sous un nœud.']], 'Une tige coupée sous un nœud fait des racines en quelques semaines.', ['Changer l’eau chaque semaine', 'Lumière, mais pas de soleil direct'], ['plante', 'bouture', 'jardin', 'feuille', 'racine', 'vert', 'verre', 'jardinage']),
  reel('terminal', '#58d08c', 'Trouver le commit qui a tout cassé', '@ligne.de.code · 0:58', [[SAID, 'Laisse Git couper l’historique en deux.'], [SEEN, 'Un terminal, du texte vert et rouge'], [WRITTEN, 'git bisect start']], '« git bisect » trouve le commit fautif par dichotomie.', ['Marquer un bon et un mauvais commit', 'Tester, répondre, recommencer'], ['git', 'bug', 'code', 'terminal', 'commande', 'développement', 'bisect', 'programmation']),
  reel('ramen', '#ef8a3a', 'Un ramen du soir en vingt minutes', '@cuisine.rapide · 0:44', [[SAID, 'Six minutes pour l’œuf, montre en main.'], [SEEN, 'Un bol de près, un œuf coulant, des pousses de soja'], [WRITTEN, 'Rien à l’écran']], 'Un bouillon express au miso, des nouilles et un œuf mariné.', ['Œuf : 6 minutes', 'Miso hors du feu'], ['recette', 'nouilles', 'soupe', 'japonais', 'œuf', 'bol', 'cuisine', 'miso']),
  reel('bois', '#d99a6c', 'Poncer dans le sens du bois', '@copeaux · 1:20', [[SAID, 'La main sent les défauts avant l’œil.'], [SEEN, 'Une main sur une planche de noyer, des copeaux'], [WRITTEN, 'dans le sens du fil']], 'Suivre le fil, et passer tous les grains du plus gros au plus fin.', ['Grain 80, puis 120, puis 180', 'Vérifier à la main entre deux passes'], ['menuiserie', 'meuble', 'planche', 'noyer', 'bricolage', 'atelier', 'poncer', 'ponçage']),
  reel('cafe', '#7fb0c4', 'Un filtre qui n’est jamais amer', '@premiere.tasse · 0:36', [[SAID, 'Verse lentement, en trois fois.'], [SEEN, 'Une bouilloire noire, un filtre en papier, une carafe'], [WRITTEN, '93 degrés, pas plus']], 'Une eau trop chaude rend le café amer. 93 degrés suffisent.', ['15 g de café pour 250 g d’eau', 'Trois minutes au total'], ['café', 'filtre', 'boisson', 'matin', 'carafe', 'bouilloire', 'température', 'amer']),
  reel('echecs', '#dba964', 'Le gambit que personne ne voit', '@case.noire · 0:49', [[SAID, 'Il prend le pion, et c’est déjà perdu.'], [SEEN, 'Un fou clair et un pion foncé, en bois'], [WRITTEN, 'le gambit que personne ne voit']], 'Sacrifier un pion pour ouvrir le centre avant le roque adverse.', ['Développer avant de reprendre', 'Viser la case f7'], ['échecs', 'jeu', 'ouverture', 'pion', 'stratégie', 'échiquier', 'chess']),
  reel('escalier', '#e9a03f', 'Photographier un escalier vide', '@angle.droit · 0:29', [[SAID, 'Attends que plus personne ne passe.'], [SEEN, 'Un escalier carré vu d’en haut, des rampes jaunes'], [WRITTEN, 'Rien à l’écran']], 'Vu d’en haut, un escalier vide devient un motif.', ['Se placer juste au-dessus du centre', 'Attendre que tout le monde soit passé'], ['architecture', 'photo', 'escalier', 'marches', 'spirale', 'rampe', 'orange', 'motif']),
  reel('portrait', '#f0a45d', 'Parler au micro sans se figer', '@premiere.prise · 0:41', [[SAID, 'Parle à une seule personne, pas à un public.'], [SEEN, 'Un micro de studio doré, un fond orangé'], [WRITTEN, 'parle à une seule personne']], 'Imaginer un ami de l’autre côté du micro change la voix.', ['Sourire : ça s’entend', 'Garder la première prise'], ['podcast', 'voix', 'parler', 'micro', 'studio', 'public', 'présentation', 'oral']),
  reel('velo', '#e8636a', 'Régler un dérailleur sans démonter', '@roue.libre · 0:55', [[SAID, 'Un quart de tour, puis tu essaies.'], [SEEN, 'Des pignons, une chaîne, un cadre rouge'], [WRITTEN, 'un quart de tour, c’est tout']], 'La molette du câble suffit dans la plupart des cas.', ['Un quart de tour à la fois', 'Tester chaque vitesse'], ['vélo', 'réparation', 'vitesse', 'chaîne', 'mécanique', 'dérailleur', 'pignon', 'rouge']),
  reel('sentier', '#c9a0c8', 'Le col à l’heure où tout le monde dort', '@semelles · 1:04', [[SAID, 'Pars à cinq heures, tu seras seul au sommet.'], [SEEN, 'Un sommet enneigé et rosé, une pente violette'], [WRITTEN, 'le col, sans la foule']], 'Trois heures de montée, à commencer avant l’aube.', ['Lampe frontale', 'Départ à 5 h'], ['randonnée', 'montagne', 'marche', 'sommet', 'lever de soleil', 'aube', 'sentier', 'neige']),
  reel('kanban', '#9aa3f5', 'Kanban ou simple tableau ?', '@lea.interface · 0:35', [[SAID, 'Quelle question te poses-tu vraiment ?'], [SEEN, 'Trois colonnes de cartes sur fond sombre'], [WRITTEN, 'À faire, En cours, Fini']], 'Le kanban dit où on en est, le tableau aide à choisir.', ['Partir de la question', 'Garder peu de colonnes'], ['organisation', 'tâches', 'colonnes', 'projet', 'cartes', 'productivité', 'interface']),
  reel('liste', '#7ee0a8', 'Une liste dense qui reste lisible', '@lea.interface · 0:31', [[SAID, 'Moins de contrastes, pas plus d’espace.'], [SEEN, 'Une liste sombre, des cercles verts'], [WRITTEN, 'Réponses']], 'Titre clair, le reste en gris, une couleur réservée à l’état.', ['Deux niveaux de gris', 'Des filets presque invisibles'], ['liste', 'liste sombre', 'interface', 'lisible', 'design', 'gris', 'messages']),
  sheet('grille', '#5b8df5', 'Une grille CSS sans calcul', 'Page web · atelier-web.example', [['Titre', 'Une grille CSS sans calcul'], [SEEN, 'Quatre blocs de couleur'], ['Dans le texte', 'Laisse le navigateur répartir les colonnes.']], 'Le navigateur répartit les colonnes, sans point de rupture à écrire.', ['auto-fit et minmax', 'Aucun media query'], ['css', 'grille', 'web', 'article', 'colonnes', 'développement', 'site', 'code']),
  sheet('lune', '#7f9df0', 'S’endormir sans compter les moutons', 'Page web · sante-simple.example', [['Titre', 'S’endormir sans compter les moutons'], [SEEN, 'Une petite lune dans un ciel bleu nuit'], ['Dans le texte', 'Se lever à heure fixe compte plus que l’heure du coucher.']], 'L’heure du lever règle le sommeil mieux que l’heure du coucher.', ['Se lever à heure fixe', 'Pas d’écran au lit'], ['sommeil', 'dormir', 'lune', 'nuit', 'santé', 'article', 'insomnie']),
  sheet('carnet', '#f0d56a', 'Réunion du 12', 'Note · reunion-12.md', [['Titre', 'Réunion du 12'], ['Surligné', 'maquette jeudi'], ['Dans le texte', 'Couleur du sac, stand ou pas : à trancher.']], 'Budget validé, maquette attendue jeudi, deux points à trancher.', ['Paul rappelle l’imprimeur', 'Couleur du sac à choisir'], ['notes', 'réunion', 'compte rendu', 'markdown', 'budget', 'imprimeur', 'travail']),
  sheet('tarifs', '#57aab0', 'Guide des tarifs pour indépendants', 'PDF · 12 pages', [['Titre', 'Guide des tarifs'], ['Page 1', 'Site vitrine : 1 900 €'], ['Page 4', 'Une retouche se compte à l’heure.']], 'Des prix de départ par type de travail, et quand facturer à l’heure.', ['Logo : 600 €', 'Retouche : 45 € de l’heure'], ['prix', 'tarif', 'facture', 'freelance', 'pdf', 'devis', 'argent', 'document']),
  sheet('plan', '#6fa0f2', 'Le plan de l’appartement', 'PDF · 1 page', [['Titre', 'Plan de l’appartement'], [SEEN, 'Un plan blanc sur fond bleu, quatre pièces'], ['Coté', '8,40 m de large']], 'Quatre pièces, 8,40 m de large, la porte ouvre côté bain.', ['Séjour et cuisine au sud', '8,40 m de façade'], ['appartement', 'maison', 'plan', 'bleu', 'pdf', 'pièces', 'travaux', 'document', 'mesures']),
  sheet('lisbonne', '#ef6b55', 'Lisbonne en trois jours', 'Page web · carnet-de-route.example', [['Titre', 'Lisbonne en trois jours'], [SEEN, 'Une carte, trois points rouges'], ['Dans le texte', 'Finis chaque journée au bord de l’eau.']], 'Un quartier par jour, tout à pied, la fin au bord de l’eau.', ['Alfama le matin', 'Belém le dernier jour'], ['voyage', 'carte', 'itinéraire', 'portugal', 'ville', 'week-end', 'article', 'marche']),
];

// Huit colonnes de trois, répétées autour pour que le mur n'ait pas de bord.
const COLUMNS = [
  ['terminal', 'lune', 'velo'],
  ['ramen', 'plan', 'kanban'],
  ['etoiles', 'centrer', 'bouture'],
  ['tarifs', 'courbe', 'crepe'],
  ['mer', 'sentier', 'grille'],
  ['echecs', 'carnet', 'portrait'],
  ['cafe', 'tram', 'liste'],
  ['bois', 'lisbonne', 'escalier'],
];
const SIDES = 16;
const DEPTH = 7;
const GAP = 0.075;
const OFFSETS = [0, -0.5, -0.2, -0.75, -0.1, -0.6, -0.35, -0.85];

const byId = new Map(MEMORIES.map((memory) => [memory.id, memory]));
const ratio = (memory) => (memory.tall ? 16 / 9 : 4 / 3);

/** Les colonnes du mur, et la place de chaque souvenir, en largeurs de carte. */
export const layWall = () => {
  const places = new Map();
  const columns = Array.from({ length: SIDES }, (_, column) => {
    const kind = (column + 4) % 8;
    const cards = Array.from({ length: DEPTH }, (_, row) => byId.get(COLUMNS[kind][row % 3]));
    const start = OFFSETS[kind];
    let y = start;
    cards.forEach((memory, row) => {
      const height = ratio(memory);
      // Seul l'exemplaire central est visé : il reste des cartes de chaque côté.
      if (column >= 4 && column < 12 && row >= 2 && row < 5) {
        places.set(memory.id, { x: column * (1 + GAP) + 0.5, y: y + height / 2 });
      }
      y += height + GAP;
    });
    return { start, cards };
  });
  return { columns, places };
};
