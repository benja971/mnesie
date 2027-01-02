# Brancher ton IA

Une IA écrit le titre, le résumé et la description des images de ce que tu gardes. Tu le retrouves
ensuite avec tes mots. Sans elle, Mnésie garde et cherche dans les légendes, les paroles et le texte.

Ouvre **Paramètres**, puis **IA**, et choisis :

| Service | Où vont tes contenus | Ce qu'il faut |
| --- | --- | --- |
| OpenAI | chez OpenAI | une clé, payée à l'usage |
| Anthropic | chez Anthropic | une clé, payée à l'usage |
| Ollama | nulle part, sauf avec un modèle hébergé par Ollama | un modèle qui lit les images |
| Un autre serveur | chez toi ou chez ton hébergeur | une adresse compatible avec l'API d'OpenAI |

Un abonnement ChatGPT ou Claude ne donne pas de clé.

**Tester** envoie une image de Mnésie, et rien de toi. Si ça ne marche pas, la page dit pourquoi.
**Brancher** s'applique aux prochains contenus : tes fiches déjà décrites ne sont
pas refaites. Celles qui attendaient encore leur description partent chez cette IA.

Les fiches gardées avant d'avoir une IA se décrivent à la demande, depuis la page IA ou la fiche. Elles
passent une par une.

Si ta clé expire ou si ton crédit s'épuise, rien n'est perdu : les fiches attendent, et la bibliothèque
te le dit. **Essayer de nouveau**, dans la page IA, donne la raison et relance les descriptions. **Débrancher** annule les descriptions que tu avais demandées toi-même.

## Ce qui part

- Les posts, les vidéos et les pages : légende, paroles, texte et images.
- Tes notes dictées, si tu as activé leur nettoyage.
- Les PDF et les documents, si tu laisses ce réglage activé : leur texte, jamais le fichier. Tu peux
  le couper à tout moment, et ceux que tu gardes déjà ne partent pas. Avec une IA réglée avant ce
  choix, ils restent sur ton PC tant que tu ne l'actives pas.

## Ta clé

Elle va dans le trousseau de ton PC, comme GNOME Keyring ou KWallet. Sans trousseau, elle va dans un
fichier que toi seul peux lire, et la page le dit. Elle n'est jamais réaffichée, ni envoyée au relais ou
à un téléphone. **Débrancher** l'efface.

## Et `config.toml` ?

Une IA déjà réglée dans la section [`[remote_derive]`](../derive-provider.md#provider-distant) continue de servir.
Le choix fait dans l'app passe avant, sans toucher au fichier, et tu peux y revenir depuis la page.
