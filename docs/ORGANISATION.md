<div align="center">

<a href="ORGANISATION.md"><img src="images/vitrine/langue-fr-actif.svg" alt="Français (page actuelle)" height="64"></a>&nbsp;&nbsp;&nbsp;<a href="ORGANISATION.en.md"><img src="images/vitrine/langue-en.svg" alt="Read this page in English" height="64"></a>

### 🇬🇧 English speaker? **[This page is in English here → ORGANISATION.en.md](ORGANISATION.en.md)**

# Comment on travaille sur Veldra Mesh

**Tester d'abord, publier ensuite.** Rien n'arrive sur GitHub sans avoir été
compilé et testé sur nos propres machines de test, sous Windows et sous Linux.

</div>

---

## Le circuit en 3 étapes

```mermaid
flowchart LR
    A["1 · Chantier<br/>une issue + une branche"] --> B["2 · Tests sur nos machines<br/>Linux + Windows, via Forgejo"]
    B -->|tout est vert| C["Branche dev<br/>le lot de la semaine"]
    C --> D["Vérifications avant publication<br/>sur la machine de test Windows"]
    D -->|tout est vert| E["3 · Une seule PR sur GitHub<br/>« Semaine du … »"]
    E -->|fusion| F["main"]
    F -->|accord du mainteneur| G["Version publiée"]
```

1. **On code sur une branche**, une par chantier, chacune liée à une issue.
2. **On teste sur nos machines** : un serveur [Forgejo](https://forgejo.org)
   privé reçoit chaque push et lance la compilation et les tests sous Linux et
   sous Windows (une vraie machine Windows, pas une machine virtuelle de CI).
   Les chantiers verts rejoignent la branche **`dev`**, qui regroupe le travail
   de la semaine.
3. **Une seule PR propre sur GitHub**, seulement quand tout est vert. `main`
   ne reçoit que ce qui est prêt à sortir. **Aucune branche d'essai ne part sur
   GitHub.**

## Une issue par chantier

Chaque chantier, même petit, a son issue : c'est elle qui fait avancer la
[feuille de route](https://github.com/users/Veldra-opensource/projects/1) toute
seule. Le commit qui le termine la ferme (`Closes #123`).

| Étiquette | Sens |
|---|---|
| 🔴 `urgent` | à traiter tout de suite (plantage, perte de données, sécurité) |
| 🟡 `important` | pour la prochaine version |
| 🔵 `plus tard` | bonne idée, quand on aura le temps |
| 🟢 `retour utilisateur` | signalé par un utilisateur |

Un problème en utilisant Veldra Mesh ? Le modèle
[**Retour utilisateur**](https://github.com/Veldra-opensource/veldra-mesh/issues/new/choose)
demande la version, le système et le journal (`journal-veldra.txt`), pour
corriger plus vite.

## Une version par semaine

Plutôt que plusieurs versions le même jour, **une version par semaine, le
samedi** ([calendrier](#calendrier-des-versions)), qui regroupe le lot de `dev`. Chaque changement est noté, en
français et en anglais, dans le [**CHANGELOG**](../CHANGELOG.md).

Une version n'est publiée qu'après la liste ci-dessous, et avec l'accord du
mainteneur.

## Calendrier des versions

**Une version sort chaque samedi**, s'il y a quelque chose de prêt et vérifié.
Elle arrive toute seule par la mise à jour automatique de l'application.

### Prochaine version : v0.3.15, samedi 12 décembre 2026

- Partages : un fichier supprimé du dossier partagé n'est plus recréé au
  démarrage suivant ([#184](https://github.com/Veldra-opensource/veldra-mesh/issues/184)).
- Installateur Windows : le service est arrêté avant la mise à jour.
- Nouvelle organisation : tests sur nos machines avant GitHub, modèle d'issue
  « Retour utilisateur ».

Ce qui est en cours : [feuille de route](https://github.com/users/Veldra-opensource/projects/1)
et [issues `important`](https://github.com/Veldra-opensource/veldra-mesh/issues?q=is%3Aopen+label%3Aimportant).

### Dernières sorties

| Version | Date | Résumé |
|---|---|---|
| [v0.3.14](https://github.com/Veldra-opensource/veldra-mesh/releases/tag/v0.3.14) | 9 décembre 2026 | Torznab : un film est retrouvé quel que soit son titre |
| [v0.3.13](https://github.com/Veldra-opensource/veldra-mesh/releases/tag/v0.3.13) | 9 décembre 2026 | Réglages › Serveur en onglets, pare-feu |
| [v0.3.12](https://github.com/Veldra-opensource/veldra-mesh/releases/tag/v0.3.12) | 9 décembre 2026 | Page web du serveur allumée depuis l'application ; Torznab joignable depuis Docker ou un NAS |

Le détail de chaque version : [CHANGELOG](../CHANGELOG.md).

## À vérifier avant de publier

### Automatique, sur la machine de test Windows

| # | Vérification |
|---|---|
| 1 | La version candidate (service + application) se compile sous Windows |
| 2 | La dernière version publiée démarre (version portable, données isolées) |
| 3 | **Mise à jour** : la candidate remplace la précédente sur les mêmes données (réglages et jeton gardés, nouveau numéro) |
| 4 | **Scan d'un partage** : analyse d'un dossier et création d'un .torrent |
| 5 | **Torznab** (Prowlarr, Radarr) : capacités, recherche, clé fausse refusée |
| 6 | **Maillage** : des relais du maillage sont joints, des pairs sont vus |

Ces vérifications ne publient rien sur le maillage. Script :
[`outils/circuit/verifier-avant-publication.ps1`](../outils/circuit/verifier-avant-publication.ps1).

### À la main, avant d'accepter une version

- [ ] **Installation** avec l'installateur Windows, puis **désinstallation**
      propre.
- [ ] **Mise à jour automatique** réelle depuis la version précédente.
- [ ] La **fenêtre** en clair et en sombre, sans défaut d'affichage.
- [ ] **Prowlarr / Radarr** : test de l'indexeur et une vraie recherche.
- [ ] **Maillage réel** : un partage, un téléchargement et un message privé
      entre deux PC.

## Les outils

| Fichier | Rôle |
|---|---|
| [`.forgejo/workflows/tests.yml`](../.forgejo/workflows/tests.yml) | Tests Linux et Windows à chaque push (sur Forgejo ; GitHub ignore ce dossier) |
| [`.forgejo/workflows/verification.yml`](../.forgejo/workflows/verification.yml) | Vérifications avant publication |
| [`outils/circuit/publier-dev.sh`](../outils/circuit/publier-dev.sh) | Contrôle que tout est vert, puis ouvre la PR de la semaine |
| [`outils/circuit/synchro-main.sh`](../outils/circuit/synchro-main.sh) | Après la fusion : `main` revient sur Forgejo, `dev` repart de là |
| [`CHANGELOG.md`](../CHANGELOG.md) | Journal des modifications, bilingue |
| [`CLAUDE.md`](../CLAUDE.md) | Les mêmes règles, pour les assistants de code |

## Contribuer de l'extérieur

Les PR de contributeurs restent les bienvenues sur GitHub : elles sont
reprises dans `dev`, testées sur nos machines avec le reste du lot, puis
publiées avec la PR de la semaine (votre nom reste sur vos commits).

<div align="center">
<br>
<a href="ORGANISATION.md"><img src="images/vitrine/langue-fr-actif.svg" alt="Français" height="48"></a>&nbsp;&nbsp;<a href="ORGANISATION.en.md"><img src="images/vitrine/langue-en.svg" alt="English" height="48"></a>
</div>
