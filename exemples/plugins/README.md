# Exemples de plugins

Trois plugins complets et commentés, à copier pour démarrer. Chacun est un dossier
prêt à compresser en .zip (`manifest.json` à la racine).

| Dossier | Ce qu'il fait | Permissions |
|---|---|---|
| `nouveautes/` | Les dernières fiches arrivées au catalogue, par catégorie, avec « Ouvrir » | menu, home, catalogue, storage |
| `fin-de-telechargement/` | Une appli de l'Accueil qui prévient quand un téléchargement se termine | home, downloads, notify, storage |
| `etat-des-partages/` | Un résumé de Mes partages (prêts, en préparation, demandés) | menu, shares, notify |

Aucun ne demande `internet` : ils ne peuvent rien envoyer hors du PC.

## Essayer un exemple

```sh
cd exemples/plugins/nouveautes
zip -r ../nouveautes.zip .
```

Sous Windows : ouvrez le dossier, sélectionnez tout son contenu, clic droit ›
Compresser. Puis dans Veldra Mesh : Accueil › Boutique › Publier › Plugin ›
« Choisir l'archive .zip » › **Essayer sans publier**. Rien n'est envoyé.

Le guide complet (format, permissions, méthodes, isolement) est le bouton
« Comment créer mon plugin » de la Boutique ; la porte d'entrée des intégrations est
[docs/INTEGRATIONS.md](../../docs/INTEGRATIONS.md).
