# Exemples de plugins d'intégration

Trois plugins complets et commentés, à copier pour démarrer. Chacun se
compresse tel quel en .zip (le contenu du dossier à la racine de
l'archive) et s'essaie sans rien publier : Boutique › Publier › Plugin ›
« Essayer sans publier ».

| Dossier | Ce qu'il montre | Permissions |
|---|---|---|
| `nouveautes-catalogue/` | une page du menu qui liste les dernières fiches et les ouvre ; se met à jour avec l'événement `catalogue.changed` | `menu`, `catalogue` |
| `fin-de-telechargement/` | une appli de l'Accueil qui prévient quand un téléchargement se termine (`download.finished`), garde l'historique et montre l'état des partages (`shares.list`) | `home`, `downloads`, `shares`, `notify`, `storage` |
| `lecteur-jellyfin/` | relier Veldra Mesh à un lecteur multimédia : demande à un serveur Jellyfin de relire sa médiathèque quand un téléchargement se termine | `menu`, `downloads`, `storage`, `notify`, `internet` |

Faire l'archive (Linux, macOS) :

    cd nouveautes-catalogue && zip -r ../nouveautes-catalogue.zip . && cd ..

Sous Windows : sélectionner le contenu du dossier (pas le dossier),
clic droit › Compresser dans un fichier ZIP.

`js/veldra.js` est le même dans les trois : c'est le pont du chapitre 6
du guide, à copier tel quel.

Jellyfin : le serveur doit être joignable en https (un plugin ne parle
jamais en http) et accepter les demandes d'une page web (CORS), ce que
Jellyfin fait par défaut. Le plugin n'envoie que la clé d'API, jamais le
nom de ce qui a été téléchargé.

Voir aussi [INTEGRATIONS.md](../INTEGRATIONS.md) : ce qu'un plugin peut
lire et faire, avec quelles permissions, et ce qu'il ne pourra jamais
faire.
