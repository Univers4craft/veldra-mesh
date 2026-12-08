# Mises à jour de Veldra Mesh

## En bref

- Chaque version est **compilée sur GitHub**, jamais sur un PC, de façon
  reproductible : n'importe qui peut la recompiler et obtenir les mêmes octets.
- Sa **fiche de version** (`maj-signee.json` : numéro, commit, nouveautés, et
  pour chaque système l'empreinte SHA-256 et la taille de chaque binaire) est
  **signée sur GitHub**, avec une clé Ed25519 qui n'existe que dans un secret
  GitHub, et **seulement après la validation manuelle du créateur**.
- Les clés publiques autorisées sont écrites dans le code :
  `crates/veldra-core/signature-maj.pub`.
- Chez l'utilisateur, la source par défaut est **GitHub**, consulté **toutes
  les 10 minutes** (une seule requête à l'API). S'il ne répond pas deux fois
  de suite, il n'est **plus consulté pendant 24 h** (pause gardée dans
  `maj/github-pause`, levée dès qu'il répond de nouveau ou qu'on rechoisit
  GitHub ; le bouton « Rechercher une mise à jour » l'essaie quand même).
  Pendant ce temps, les **autres Veldra** servent de secours (au plus toutes
  les 30 minutes) : la fiche et les fichiers y sont vérifiés exactement de la
  même façon. Si le dépôt a disparu, la source passe au pair à pair.
- Une nouvelle version est téléchargée et vérifiée, puis **attend que
  l'utilisateur clique sur « Installer »** (Réglages › Mises à jour). On peut
  choisir l'installation automatique. Un relais sans fenêtre s'installe seul.
- Aucun PC ne publie de version, pas même celui du créateur.

## Vérifications chez l'utilisateur

Une version n'est installée que si :

1. la fiche porte la signature d'une clé de `signature-maj.pub` ;
2. son numéro est plus récent que la version installée (pas de retour en
   arrière possible) ;
3. chaque fichier téléchargé a exactement la taille et l'empreinte SHA-256
   inscrites dans la fiche ;
4. elle ne remplace que `veldra`/`veldrad` (`.exe` sous Windows).

HTTPS et le compte GitHub ne suffisent pas : une Release sans signature
valide est ignorée.

## Publier une version (créateur)

1. Pousser sur `main`, puis créer l'étiquette `vX.Y.Z` (ou lancer
   « Paquets » à la main avec un numéro).
2. Le workflow compile tout, puis le job `reproductible` recompile le service
   Linux sur une autre machine et exige les mêmes octets.
3. Le job `publication` attend : GitHub envoie une demande de validation.
   Vérifier le commit, puis **Approve and deploy**. Rien n'est signé avant.
4. La fiche est signée, la Release publiée ; les Veldra la proposent à leurs
   utilisateurs dans la demi-heure.

Lancé à la main **sans** numéro, le workflow fait une Release brouillon
d'essai, non signée et sans validation.

## Versions du serveur seul

Le serveur (relais Docker, NAS ou Linux) a ses propres versions, pour
l'améliorer sans sortir de version de l'application :

1. Créer l'étiquette `serveur-vX.Y.Z` (ou lancer « Serveur » à la main avec
   un numéro et une ligne de nouveautés).
2. Le workflow compile `veldrad` pour Linux x86_64 et ARM 64 bits, recompile
   celui de x86_64 ailleurs (mêmes octets exigés), puis attend la validation
   dans l'environnement `CLE_SIGNATURE_MAJ`, comme pour l'application.
3. La fiche `maj-serveur-signee.json` (même format, même clé) est signée et
   la Release publiée **sans** être marquée « la dernière » : l'application
   ne la voit pas. Le workflow « Docker » publie aussi l'image
   `serveur-X.Y.Z` (et `latest`).
4. Les serveurs regardent la dernière version de l'application **et** la
   dernière version du serveur, et prennent la plus récente (numéro de
   compilation). Mêmes vérifications que plus haut. Par défaut, un serveur
   installe la nuit, entre 3 h et 5 h ; il garde la version précédente
   (`veldrad.precedent`) pour un retour en arrière, et une version écartée
   (retour demandé, ou conteneur qui ne démarrait plus) n'est jamais
   réinstallée.

Un PC avec fenêtre refuse un paquet qui ne contient pas la fenêtre : une
version du serveur seul ne peut pas désassortir service et fenêtre.

## Mise en place (une seule fois)

1. **Environnement protégé** : Settings › Environments › New environment
   `CLE_SIGNATURE_MAJ` › cocher *Required reviewers* et s'ajouter. Le job refuse de
   signer si cette protection manque.
2. **Clé de publication**, sur un PC de confiance :

       node outils/github/nouvelle-cle-maj.mjs --gh veldra-opensource/veldra-mesh

   (sans `--gh`, la clé privée s'affiche une fois : la coller dans
   Settings › Environments › CLE_SIGNATURE_MAJ › Add secret, nom
   `CLE_SIGNATURE_MAJ`, puis fermer le terminal). La clé privée n'est jamais
   écrite sur le disque.
3. Ajouter la clé publique affichée dans `crates/veldra-core/signature-maj.pub`
   et pousser. Tant que ce fichier est vide, les mises à jour sont coupées.

## Transition depuis les versions d'avant (≤ 0.2.x)

Les versions d'avant ne connaissent que l'ancienne clé du créateur
(`createur.pub`, qui reste sur son PC pour les lettres « Un mot au
créateur »).

- En mode GitHub, elles lisent encore les anciens manifestes
  `maj-<plateforme>.json` (gardés dans les Releases) et passent seules à la
  nouvelle version.
- En mode pair à pair, il faut la signature de l'ancienne clé : sur le PC du
  créateur, Réglages › Mises à jour › **Contre-signer pour les anciennes
  versions**. Ce bouton ne peut signer que la dernière fiche déjà signée par
  GitHub, rien d'autre. La fiche contre-signée se transmet ensuite de Veldra
  en Veldra.

Une fois les anciennes versions passées, ce bouton et le champ `signature`
pourront être retirés.

## Changer de clé de publication

1. Créer la nouvelle clé (ci-dessus) et ajouter sa ligne dans
   `signature-maj.pub`, en gardant l'ancienne.
2. Publier une version, signée par l'ancienne clé (secret pas encore changé).
3. Remplacer le secret par la nouvelle clé, retirer l'ancienne ligne, publier.

`CLE_SIGNATURE_MAJ` peut contenir plusieurs clés séparées par une espace :
la fiche porte alors une signature par clé.

## Vérifier un binaire soi-même

    git clone https://github.com/veldra-opensource/veldra-mesh && cd veldra-mesh
    git checkout <commit de la fiche>
    rustup toolchain install 1.97.0   # RUST_VERSION du workflow
    VELDRA_VERSION=<version, ex. 0.3.3> \
    RUSTFLAGS="--remap-path-prefix=$PWD=/veldra --remap-path-prefix=$HOME/.cargo=/cargo" \
      cargo +1.97.0 build --release --locked -p veldrad
    sha256sum target/release/veldrad   # = empreinte de linux-x86_64/veldrad dans maj-signee.json

`VELDRA_VERSION` est la version affichée dans « À propos » : elle entre dans
le binaire, il faut donc donner celle de la Release vérifiée.

Le service Linux est contrôlé à chaque publication par le job
`reproductible`. Les autres binaires (fenêtre Tauri, Windows) sont compilés
avec les mêmes réglages (`/Brepro` sous Windows) mais ne sont pas encore
recomparés automatiquement. Quand la signature Authenticode est active
([SIGNATURE-WINDOWS.md](SIGNATURE-WINDOWS.md)), les exe Windows publiés et
leurs empreintes dans la fiche sont ceux **signés** : pour les comparer à une
recompilation, comparer l'empreinte Authenticode, qui ignore la signature.
