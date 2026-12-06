# Relier Veldra Mesh à d'autres logiciels

*English version: [INTEGRATIONS.en.md](INTEGRATIONS.en.md)*

Veldra Mesh n'intègre pas lui-même chaque logiciel tiers (lecteurs multimédias,
gestionnaires de bibliothèque, domotique…). La porte d'entrée officielle, ce sont les
**plugins** : n'importe qui peut développer une intégration, la publier dans la
Boutique, et chaque utilisateur choisit de l'installer après avoir vu ce qu'elle
demande. Deux autres portes existent pour des besoins précis :

- **L'API Torznab** (Réglages › Torznab) pour les logiciels qui cherchent des
  torrents dans un indexeur (Prowlarr, Sonarr, Radarr…). Voir
  [FONCTIONNEMENT.md](FONCTIONNEMENT.md#api-torznab-prowlarr-sonarr-radarr).
- **La seedbox** (Mes partages › Seedbox) pour envoyer un lien magnet à
  qBittorrent, Transmission, Deluge ou rTorrent.

Ce qui n'entrera pas dans le code de Veldra Mesh : le cross-seed automatique et les
intégrations directes avec Stremio ou la suite « Arr ». Ceux qui en veulent peuvent
passer par un plugin ou par l'API Torznab.

## Ce qu'un plugin peut lire et faire

Un plugin est une petite page web isolée qui parle à Veldra Mesh par messages. Chaque
fonction demande une **permission**, montrée à l'utilisateur avant l'installation et
avant chaque mise à jour qui en ajoute une.

| Permission | Ce que le plugin peut faire |
|---|---|
| `menu` | Ajouter une page dans le menu de gauche |
| `home` | Ajouter une appli (fenêtre) sur l'Accueil |
| `theme` | Changer couleurs, arrondis et taille du texte |
| `notify` | Afficher de petits messages en bas de l'écran |
| `storage` | Garder ses propres réglages sur ce PC (1 Mo) |
| `catalogue` | Chercher dans le catalogue, lire une fiche, l'ouvrir |
| `downloads` | Voir les téléchargements, être prévenu quand l'un se termine, en proposer un (l'utilisateur confirme à chaque fois) |
| `shares` | Voir l'état de Mes partages (nom, catégorie, taille, partagé ou non, lien magnet), jamais leur dossier |
| `internet` | Parler à des sites en https |

Méthodes : `info`, `navigate`, `toast`, `storage.get/set/remove/keys`,
`catalogue.search/fiche/open`, `downloads.list/add`, `shares.list`, `theme.set/reset`.
Événements : `theme`, `downloads.finished`. Le détail (paramètres, réponses, erreurs)
est dans le guide « Comment créer mon plugin » de la Boutique, aussi dans le code :
[guide-fr.js](../app/ui/js/plugins/guide-fr.js).

## Ce qu'un plugin ne pourra jamais faire

- lire les clés (compte, partage, messagerie, créateur), les mots de passe, le
  trousseau ou les clés d'API ;
- lire ou écrire un fichier du PC, lancer un programme, appeler les commandes
  internes du logiciel ;
- voir la page de Veldra Mesh, son stockage, ou un autre plugin ;
- lancer un téléchargement sans que l'utilisateur l'accepte ;
- se connecter à quoi que ce soit sans la permission `internet` (et alors seulement
  en https).

Ces limites viennent de l'isolement (iframe sans origine, politique de sécurité
stricte) et non de la bonne volonté du plugin : voir [PLUGINS.md](PLUGINS.md).

## Garde-fous

- Avertissement et accord explicite avant chaque installation.
- Mises à jour **manuelles par défaut** : l'utilisateur voit ce qui change.
- **Jamais de mise à jour automatique** pour un plugin qui a `internet` avec
  `catalogue`, `downloads` ou `shares` (il pourrait faire sortir des données).
- **Liste de retrait signée** : un plugin malveillant peut être retiré de toutes les
  Veldra.

## Exemples complets

Dans [exemples/plugins](../exemples/plugins) : nouveautés du catalogue, appli
« téléchargement terminé », résumé de Mes partages. Copiez un dossier, changez le
nom dans `manifest.json`, compressez-le et cliquez « Essayer sans publier ».

Un lecteur multimédia ou une domotique se relient de la même façon : par exemple un
plugin avec `downloads` et `internet` qui, à `downloads.finished`, appelle l'API https
de votre serveur multimédia pour relancer son analyse. Il demandera votre accord à
chaque mise à jour.

## Proposer un ajout à l'API, poser une question

Ouvrez une issue avec le modèle **« Plugins : question ou besoin d'API »** (étiquette
`plugins`). Une méthode n'est ajoutée que si elle reste derrière une permission
affichée à l'utilisateur et ne touche à rien de la liste « jamais » ci-dessus.
