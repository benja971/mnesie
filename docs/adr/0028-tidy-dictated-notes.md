# Nettoyer une note dictée, sans perdre ce qui a été dit

## Status

proposed

La dictée du clavier écrit aussi les hésitations et les reprises. Le PC demande donc au modèle distant de nettoyer une note dictée, et garde à côté le texte d'origine.

- **Au choix de la personne.** L'interrupteur « Nettoyer ma dictée » de la feuille de partage est éteint au départ, dit où part la note, et chaque appareil retient son choix. Éteint, aucune note ne part. Le téléphone ne distingue pas une dictée d'une frappe : allumé, il vaut pour toute note donnée au partage. Une note écrite sur une Fiche, sur le téléphone ou le PC, ne part jamais.
- **La note brute arrive d'abord.** Elle est lisible et cherchable tout de suite. Le PC la remplace quand le modèle répond, et redemande plus tard s'il ne répond pas. L'attente est écrite dans l'Annotation : un arrêt ne la perd pas.
- **L'original reste.** La Fiche le montre et peut le remettre. Il contient toute la note : si un Renvoi la complète, le nettoyage repart du texte d'origine entier. Une analyse qui lirait la note devrait lire cet original.
- **Une consigne prudente.** En cas de doute, le modèle garde. Sur 17 textes, dont trois vraiment dictés, `qwen4-35b-a3b` en a déformé un, et a laissé trois reprises. Une consigne plus courte rendait un texte plus fluide, mais faisait dire le contraire à l'un des trois.

La note part aussi sans « Terminé » : app quittée, geste retour, autre partage. Le PC retient la note déjà posée par chaque Envoi, et sa version suivante la remplace.

## Considered Options

- Un service de dictée, comme Wispr Flow ou Rambler de Gboard : rejeté. La voix ou le texte part chez un tiers.
- Enregistrer la voix et la transcrire sur le PC : remis à plus tard. La personne ne verrait aucun texte au partage, et c'est utile surtout si des mots sont mal reconnus.
- Refuser une réponse qui contient un mot nouveau : rejeté. Les erreurs vues sont des mots perdus, et cette règle refusait de bons nettoyages. Seuls un texte vide, nettement plus long ou écrit dans un autre alphabet sont refusés.

## Consequences

Le modèle distant reçoit un nouveau contenu, plus personnel qu'un post. Une note dictée qui complète une note écrite part avec elle.

Sans `[remote_derive]` dans la configuration, l'interrupteur n'a pas d'effet : le téléphone ne sait pas si son PC a un modèle.

Le texte de l'interrupteur nomme Qwen chez Weaverize, le modèle du PC de Benjamin. Le téléphone ne connaît pas le réglage de son PC : ce texte est à revoir avant de donner l'app à quelqu'un qui a un autre modèle.
