# Un Envoi passe avant ce qui complète une Capture

## Status

proposed

Deux Jobs tournent ensemble. Ils partaient du plus ancien au plus récent, et leur délai de 30 minutes
courait dès la demande. Une longue série d'analyses retenait donc chaque nouvel Envoi, et sa fin
échouait sans avoir été tentée.

- **Les nouveaux contenus d'abord** : une Capture, un lot et les Jobs de ce lot partent avant les
  Fiches redemandées, les Parties détaillées et les réextractions.
- **Une place leur reste** : ces compléments ne tournent qu'un à la fois. Une longue série va jusqu'à
  deux fois moins vite, mais un Envoi n'attend pas la fin d'une analyse pour démarrer.
- **Le délai part du démarrage** : l'attente n'en fait plus partie.
