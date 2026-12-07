# Intégrations tierces par les plugins

Issue #63. Les intégrations avec d'autres logiciels (lecteur multimédia,
serveur de médias, domotique, tableau de bord…) ne sont plus ajoutées
dans le code de Veldra Mesh : elles se font **en plugins**, développés et
publiés par n'importe qui dans la Boutique. Ce document dit ce qu'un
plugin d'intégration peut lire et faire, avec quelles permissions, et ce
qu'il ne pourra jamais faire. Le guide complet des créateurs (format,
isolement, toutes les méthodes) est le bouton « Comment créer mon
plugin » de la Boutique (`app/ui/js/plugins/guide-fr.js`) ; le contrat
interne est [PLUGINS.md](PLUGINS.md).

## Ce qu'un plugin peut lire et faire

| Besoin | Méthode ou événement | Permission |
|---|---|---|
| Chercher dans le catalogue (titre, année, catégorie, taille, note, partageur) | `catalogue.search` | `catalogue` |
| Lire une fiche complète (description, lien magnet…) | `catalogue.fiche` | `catalogue` |
| Ouvrir une fiche dans Veldra Mesh | `catalogue.open` | `catalogue` |
| Savoir que de nouvelles fiches sont arrivées | événement `catalogue.changed` | `catalogue` |
| Voir les téléchargements (nom, état, avancement, vitesses) | `downloads.list` | `downloads` |
| Savoir qu'un téléchargement vient de se terminer | événement `download.finished` | `downloads` |
| Proposer un téléchargement (l'utilisateur confirme **à chaque fois**) | `downloads.add` | `downloads` |
| Voir l'état des partages (nom, état, taille, avancement ; **jamais le chemin**) | `shares.list` | `shares` |
| Afficher un message en bas de l'écran | `toast` | `notify` |
| Garder ses réglages sur ce PC (1 Mo) | `storage.*` | `storage` |
| Parler à un autre logiciel ou service en https | `fetch` | `internet` |
| Ajouter une page au menu, une appli à l'Accueil | manifeste | `menu`, `home` |
| Changer l'apparence | `theme.*` | `theme` |

Les événements ne partent que vers les plugins affichés (page du menu
ouverte une fois, ou appli de l'Accueil ouverte) qui ont la permission.

## Ce qu'un plugin ne pourra jamais faire

- lire ou utiliser les clés (partage, messagerie, créateur), les mots de
  passe, le trousseau, les clés d'API de Veldra Mesh ;
- lire, écrire ou lancer des fichiers du PC, ni connaître les chemins
  des partages ou du dossier de téléchargement ;
- appeler les commandes internes du logiciel, lire sa page, son stockage
  ou un autre plugin ;
- lancer un téléchargement sans que l'utilisateur l'accepte ;
- parler en http (seulement https), ni à quoi que ce soit sans la
  permission `internet`.

## Garde-fous (inchangés)

- Avertissement et liste des permissions avant l'installation, case à
  cocher obligatoire.
- Mises à jour manuelles par défaut (#37) : l'utilisateur voit ce qui
  change avant d'accepter.
- **Jamais de mise à jour automatique pour un plugin qui peut faire
  sortir des données** : `internet` avec `catalogue`, `downloads` ou
  `shares` (`plugin::can_leak`).
- Liste de retrait signée : un plugin malveillant peut être retiré de
  toutes les Veldra (voir PLUGINS.md).

## Exemples complets

Dans [exemples-plugins/](exemples-plugins/) : les nouveautés du
catalogue dans une page, une notification quand un téléchargement se
termine, et Veldra Mesh relié à un serveur Jellyfin.

## Proposer un ajout à l'API, poser une question

Ouvrir une issue avec le modèle « Plugins : question ou ajout à l'API »
(étiquette `plugins`). Un ajout est accepté s'il répond à un besoin
courant, s'il passe par une permission montrée à l'utilisateur, et s'il
ne donne accès à rien de la liste « jamais » ci-dessus.

## Compatibilité

`shares`, `catalogue.changed`, `download.finished` et les champs ajoutés
à `catalogue.search` (taille, note, partageur, version) arrivent avec
cette version. Un plugin qui demande `shares` est refusé par les Veldra
plus anciennes (permission inconnue) : sans besoin des partages, mieux
vaut ne pas la demander.
