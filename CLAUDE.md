# Veldra Mesh : règles pour Claude (et tout contributeur)

À lire avant tout travail sur ce dépôt. L'organisation complète est décrite dans
[docs/ORGANISATION.md](docs/ORGANISATION.md) (en anglais :
[docs/ORGANISATION.en.md](docs/ORGANISATION.en.md)).

## Langue

- On écrit en **français** : messages à damien, commits, PR, issues, code,
  commentaires et documentation.
- Documentation publique : le français d'abord, avec sa version anglaise à
  côté (`README.md` / `README.en.md`), à tenir à jour ensemble.

## Circuit : Forgejo et la machine de test avant GitHub

1. Tout se teste d'abord sur le **Forgejo de travail** (remote git `forgejo`)
   et sur la **machine de test Windows** (runner Forgejo `windows`). Leurs
   adresses ne sont pas dans ce dépôt public : voir la mémoire du projet et
   `~/.config/veldra-circuit/env` sur le PC du mainteneur.
2. Un chantier = **une issue GitHub** + **une branche sur Forgejo** partie de
   `dev` (`claude/<sujet>`). Chaque push lance les tests Linux et Windows
   (`.forgejo/workflows/tests.yml`).
3. Chantier vert : il rejoint **`dev`**. Avant publication, les vérifications
   sur la machine de test (`.forgejo/workflows/verification.yml`) doivent être vertes
   (`publier-dev.sh` les lance si elles manquent).
4. **Aucune branche d'essai sur GitHub.** Rien n'y part sans être vert sur
   Forgejo. Le seul passage vers GitHub est `outils/circuit/publier-dev.sh` :
   une seule PR « Semaine du … » qui regroupe le lot de `dev`.
5. Après la fusion sur GitHub : `outils/circuit/synchro-main.sh`.
6. **Une version par semaine, le samedi**. **Jamais de version publiée (tag
   `v*`, release, serveur) sans l'accord écrit de damien**, et seulement
   après la partie manuelle de « À vérifier avant de publier »
   (docs/ORGANISATION.md).

## Issues, étiquettes et journal des modifications

- **Une issue par chantier**, même petit, pour que la feuille de route reste à
  jour : le commit ou la PR la ferme (`Closes #123`).
- **Priorité** de chaque issue par une étiquette : `urgent` (tout de suite),
  `important` (prochaine version), `plus tard`.
- Les retours des utilisateurs arrivent par le modèle d'issue « Retour
  utilisateur » (version, système, `journal-veldra.txt` et `shares.json`),
  étiquette `retour utilisateur`.
- **Chaque PR ajoute sa ligne dans `CHANGELOG.md`**, sous « Non publié », en
  français puis en anglais. À la sortie d'une version, ce bloc prend le numéro
  de la version.
- **Calendrier des versions** (docs/ORGANISATION.md et .en.md) : à chaque
  version, la déplacer dans « Dernières sorties » et annoncer la suivante
  (date du samedi, contenu prévu).

## Avant de commencer un chantier

- `git fetch forgejo origin` : un autre fil travaille peut-être déjà dessus.
- Partir de `forgejo/dev`, pas de `origin/main`.
- Les tests locaux : `cargo test -p veldra-core -p veldrad`.

## Machine de test : deux travaux lourds au plus

La machine de test Windows a 8 Go de mémoire. **Jamais plus de deux travaux
lourds en même temps** (compilation, tests, clippy, CodeQL, fuzzing, WSL),
runners compris : runner Windows et runners WSL à un job chacun, WSL limité à
2,5 Go. Avant de lancer un travail lourd à la main, regarder ce qui tourne déjà
(Forgejo › Actions et les processus `cargo`, `codeql`, `vmmemWSL`) et attendre
si deux travaux sont en cours.

## Ce qu'on ne fait pas

- Pousser une branche d'essai, ou ouvrir une PR de chantier, sur GitHub.
- Publier une version, signer une mise à jour ou toucher au relais sans
  l'accord de damien.
- Écrire un mot de passe, un jeton, une clé, une adresse IP privée ou le nom
  d'une machine dans le dépôt (il est public) ou dans un message.
