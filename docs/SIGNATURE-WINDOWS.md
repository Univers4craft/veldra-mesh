# Signature des exécutables Windows (Authenticode)

Issue [#19](https://github.com/veldra-opensource/veldra-mesh/issues/19).

## En bref

- **État** : tout est prêt dans le workflow « Paquets », mais **inactif** tant
  que le certificat n'existe pas. Sans réglage, les `.exe` sont publiés
  comme avant, sans signature, et le workflow l'indique (« Signature Windows
  sautée »).
- **Choix** : [SignPath Foundation](https://signpath.org), **gratuit** pour
  les projets open source. La clé privée reste dans le HSM de SignPath ;
  GitHub n'a qu'un jeton qui permet de *demander* une signature, que le
  créateur valide à la main sur SignPath.
- **Seconde voie, déjà branchée** : Azure Artifact Signing (ex-Trusted
  Signing), environ 9,99 $ par mois, mais réservé aux particuliers des
  États-Unis et du Canada (les organisations de l'UE y ont droit).
- **Ce que la signature change** : Windows affiche un éditeur vérifié au lieu
  de « Éditeur inconnu ». L'avertissement SmartScreen (« Windows a protégé
  votre ordinateur ») **ne disparaît pas le premier jour** : il s'efface quand
  le certificat a acquis assez de réputation (téléchargements sans
  incident). Aucun certificat, même EV, ne l'efface d'office.

## Ce qui est signé

Pour chaque version Windows (x64, 32 bits, ARM64) :

| Fichier | Où il va |
| --- | --- |
| `veldra.exe`, `veldrad.exe` | dans l'installateur, la version portable et les mises à jour (`maj-windows-…-veldra.exe`, `…-veldrad.exe`) |
| `Veldra-Mesh-…-installateur.exe` | la Release |

Le désinstallateur créé par l'installateur (`uninstall.exe`) n'est pas
signé : il n'est jamais téléchargé, SmartScreen ne le contrôle pas.

## Options étudiées (décembre 2026)

| Option | Coût | Accessible à un particulier en France ? | Dans la CI GitHub | Éditeur affiché |
| --- | --- | --- | --- | --- |
| **SignPath Foundation** | gratuit | oui (c'est le projet qui est examiné, pas une identité) | oui, action officielle, clé dans le HSM de SignPath | « SignPath Foundation » |
| **Azure Artifact Signing** (ex-Trusted Signing) | ≈ 9,99 $/mois (Basic, 5 000 signatures) ; 99,99 $/mois (Premium) ; abonnement Azure payant obligatoire | **non** : particuliers aux États-Unis et au Canada seulement ; organisations dans l'UE, au Royaume-Uni et quelques autres pays | oui, clé dans le HSM de Microsoft, certificats renouvelés tout seuls | nom vérifié de la personne ou de l'organisation |
| **Certum Open Source Code Signing** (cloud SimplySign) | 49 € | oui | difficile : chaque session demande un code de l'application mobile SimplySign | « Open Source Developer, » suivi du **nom réel** de la personne |
| **Certificat OV classique** sur HSM cloud (ex. SSL.com eSigner, DigiCert KeyLocker) | 150 à 300 $/an pour le certificat, plus le service cloud (eSigner : 20 $/mois pour 20 signatures) | oui | oui (outils en ligne de commande avec code TOTP) | nom vérifié |
| **Certificat EV** | 400 $/an et plus | rarement (société) | oui, sur HSM cloud | nom de la société |

Depuis juin 2023, la clé privée d'un certificat de signature de code doit
être dans un HSM : plus de fichier `.pfx` à mettre dans un secret GitHub.
Toutes les options ci-dessus gardent la clé dans un HSM ; la CI n'obtient
qu'un droit de signer.

### Effet réel sur SmartScreen

D'après la documentation de Microsoft (page « SmartScreen reputation ») :

- un fichier non signé repart de zéro à chaque version ;
- un fichier signé profite de la réputation du **certificat** : une fois
  celle-ci acquise, les versions suivantes signées de la même façon passent
  sans avertissement ;
- il faut « plusieurs semaines et des centaines d'installations », sans seuil
  publié, et aucune démarche ne permet de l'accélérer pour le grand public ;
- les certificats EV n'ont plus d'avantage sur SmartScreen depuis 2024.

Avec SignPath Foundation, l'éditeur est la fondation, qui signe déjà
d'autres projets connus : sa réputation peut aider, mais Microsoft ne
promet rien et chaque nouveau fichier garde aussi sa propre réputation. En
contrepartie, l'éditeur affiché est « SignPath Foundation » et non Veldra
Mesh.

### Pourquoi SignPath Foundation

1. Gratuit, et accessible sans société ni identité publiée : aucun nom de
   personne dans le certificat.
2. La clé ne quitte jamais le HSM, et chaque signature attend la validation
   manuelle du créateur sur SignPath : le même principe que la fiche
   `maj-signee.json` (environnement protégé `CLE_SIGNATURE_MAJ`).
3. SignPath vérifie que les fichiers viennent de ce dépôt, compilés par
   GitHub (runners hébergés) : cela rejoint la compilation reproductible.

Inconvénients : la candidature peut être refusée (sans recours), les
conditions imposent quelques pages et réglages (ci-dessous), et chaque
publication demande **6 validations** sur SignPath (3 versions Windows ×
exécutables puis installateur).

## Ce que fait le workflow « Paquets »

Pour les jobs Windows, quand `SIGNATURE_WINDOWS` vaut `signpath` ou `azure` :

1. `veldrad.exe` puis `veldra.exe` sont compilés (`tauri build --no-bundle`) ;
2. les deux exe sont signés (SignPath ou Azure) ;
3. l'installateur NSIS est fabriqué avec ces exe signés
   (`tauri bundle --no-binary-patching`, pour que Tauri ne réécrive pas
   `veldra.exe` après signature) ;
4. l'installateur est signé ;
5. « Rassembler » copie les fichiers signés : installateur, zip portable,
   binaires de mise à jour, et calcule leurs empreintes SHA-256 dans
   `maj-<plateforme>.json`. La fiche `maj-signee.json`, signée plus tard
   dans le job `publication`, porte donc sur les fichiers **signés** ;
6. « Vérifier les signatures Windows » contrôle chaque `.exe` publié, y
   compris ceux du zip portable : signature valide, **horodatée**, et
   éditeur attendu si `SIGNATURE_WINDOWS_EDITEUR` est réglé.

Règles :

- variable `SIGNATURE_WINDOWS` vide : étapes sautées, avec un avis dans le
  résumé du workflow ; la publication continue sans signature ;
- proposition de modification (PR) : jamais de signature ;
- `SIGNATURE_WINDOWS` réglée mais secret ou variable manquant : **erreur**,
  pour ne pas publier sans signature par surprise ;
- les brouillons d'essai (lancement à la main sans numéro) sont signés aussi :
  c'est la façon de tout tester avant une vraie version.

Le job `reproductible` compare le service **Linux** : la signature Windows
ne le touche pas. Un exe Windows signé n'a plus les mêmes octets qu'un exe
recompilé : pour le comparer, il faut comparer l'empreinte Authenticode, qui
exclut la signature et la somme de contrôle de l'en-tête PE (par exemple avec
la bibliothèque Python `signify`), ou retirer la signature
(`osslsigncode remove-signature`) en tenant compte de la somme de contrôle
recalculée.

## Mise en place : SignPath Foundation (pas à pas)

### 1. Préparer le dépôt (conditions de la fondation)

Conditions principales ([signpath.org/terms](https://signpath.org/terms)) :
licence OSI sans double licence commerciale, aucun composant propriétaire,
projet maintenu et déjà publié, fonctions décrites sur la page de
téléchargement, désinstallation possible, double authentification (MFA)
pour toute l'équipe sur GitHub et SignPath, chaque version validée à la main.

Ajouter au README (et à la page de téléchargement du site) une section
« Politique de signature du code », par exemple :

> **Politique de signature du code.** Les exécutables Windows sont signés
> gratuitement grâce à [SignPath.io](https://about.signpath.io), avec un
> certificat de la [SignPath Foundation](https://signpath.org).
> Rôles : auteurs et relecteurs : les mainteneurs du dépôt
> ([liste](https://github.com/veldra-opensource/veldra-mesh/graphs/contributors)) ;
> approbateur des signatures : le créateur du projet.
> Vie privée : Veldra Mesh ne transmet rien à un autre système en dehors
> de ce que vous lui demandez (partage pair à pair, mises à jour depuis
> GitHub) ; voir la section « Sécurité et vie privée ».

(La fondation demande les rôles et leurs membres : mettre les comptes
GitHub concernés au moment de la candidature.)

À vérifier avec SignPath : la fondation demande que le nom de produit et la
version inscrits dans les exécutables soient ceux du projet. `veldra.exe`
les porte (Tauri). `veldrad.exe` n'a pas encore de ressource de version : si
SignPath l'exige, il faudra lui en ajouter une (petit `build.rs` Windows).

### 2. Candidater

1. Formulaire : [signpath.org/apply](https://signpath.org/apply) (dépôt,
   licence, description, page de téléchargement, système de build
   « GitHub Actions »).
2. Attendre l'acceptation : SignPath crée l'organisation et le projet, et
   donne l'**ID d'organisation**.

### 3. Régler SignPath

Dans l'interface SignPath (app.signpath.io) :

1. **Trusted Build Systems** : ajouter « GitHub.com » et le lier au projet ;
   installer l'application GitHub de SignPath sur le dépôt.
2. **Projet** : noter son *slug* (ex. `veldra-mesh`).
3. **Artifact configurations** : en créer deux, avec exactement ces slugs.

   `executables` :

   ```xml
   <?xml version="1.0" encoding="utf-8"?>
   <artifact-configuration xmlns="http://signpath.io/artifact-configuration/v1">
     <zip-file>
       <pe-file path="veldra.exe"><authenticode-sign/></pe-file>
       <pe-file path="veldrad.exe"><authenticode-sign/></pe-file>
     </zip-file>
   </artifact-configuration>
   ```

   `installateur` :

   ```xml
   <?xml version="1.0" encoding="utf-8"?>
   <artifact-configuration xmlns="http://signpath.io/artifact-configuration/v1">
     <zip-file>
       <pe-file path="installateur.exe"><authenticode-sign/></pe-file>
     </zip-file>
   </artifact-configuration>
   ```

4. **Signing policy** `release-signing` (nom par défaut) : s'y mettre comme
   *Approver*, et exiger des runners hébergés par GitHub.
5. **Utilisateur CI** (rôle *Submitter* sur le projet) : créer son **jeton
   d'API**. Ce jeton permet seulement de soumettre une demande ; rien n'est
   signé sans validation.

### 4. Régler GitHub

Settings › Secrets and variables › Actions :

| Type | Nom | Valeur |
| --- | --- | --- |
| Secret | `SIGNPATH_API_TOKEN` | jeton d'API de l'utilisateur CI |
| Variable | `SIGNPATH_ORGANISATION` | ID d'organisation SignPath |
| Variable | `SIGNPATH_PROJET` | slug du projet SignPath |
| Variable (facultative) | `SIGNPATH_POLITIQUE` | slug de la politique, si autre que `release-signing` |
| Variable (facultative) | `SIGNATURE_WINDOWS_EDITEUR` | `SignPath Foundation` (refuse tout autre éditeur) |
| Variable, **en dernier** | `SIGNATURE_WINDOWS` | `signpath` |

Ce sont des secrets et variables **du dépôt** (pas d'un environnement) : les
jobs Windows les lisent pendant la compilation. Les PR venant de forks n'y
ont pas accès, et le workflow ne signe jamais une PR.

### 5. Essayer

1. Actions › Paquets › Run workflow, **sans** numéro de version
   (brouillon).
2. Sur SignPath, approuver les demandes (2 par version Windows : 6 en tout).
   Chaque job attend jusqu'à 2 heures.
3. Dans le workflow, l'étape « Vérifier les signatures Windows » doit
   afficher pour chaque exe « signé par … SignPath Foundation …, horodaté ».
4. Sur un PC Windows : télécharger l'installateur du brouillon, clic droit ›
   Propriétés › Signatures numériques. L'invite UAC doit afficher
   « Éditeur vérifié : SignPath Foundation ».

Ensuite, chaque version (étiquette `vX.Y.Z`) demande ces 6 validations, en
plus de celle de l'environnement `CLE_SIGNATURE_MAJ`.

## Seconde voie : Azure Artifact Signing

Possible si le projet est porté par une organisation éligible (une
association de l'UE, par exemple) ou si Microsoft ouvre le service aux
particuliers d'autres pays.

1. Abonnement Azure payant ; créer un compte Artifact Signing (Basic) dans
   une région proche (ex. West Europe) et noter son **point de
   terminaison** (ex. `https://weu.codesigning.azure.net`) et son **nom**.
2. Faire valider l'identité (organisation ou particulier) dans le portail,
   puis créer un **profil de certificat** « Public Trust ».
3. Créer une inscription d'application (Entra ID) avec un secret client, et
   lui donner le rôle « Artifact Signing Certificate Profile Signer » sur le
   profil seulement.
4. GitHub, Settings › Secrets and variables › Actions :

   | Type | Nom | Valeur |
   | --- | --- | --- |
   | Secret | `AZURE_CLIENT_SECRET` | secret de l'application |
   | Variable | `AZURE_TENANT_ID` | ID du locataire |
   | Variable | `AZURE_CLIENT_ID` | ID de l'application |
   | Variable | `AZURE_SIGNATURE_URL` | point de terminaison du compte |
   | Variable | `AZURE_SIGNATURE_COMPTE` | nom du compte |
   | Variable | `AZURE_SIGNATURE_PROFIL` | nom du profil de certificat |
   | Variable (facultative) | `SIGNATURE_WINDOWS_EDITEUR` | nom attendu dans le certificat |
   | Variable, **en dernier** | `SIGNATURE_WINDOWS` | `azure` |

La signature passe par `outils/github/signer-windows.ps1` (module
PowerShell officiel `ArtifactSigning`, version fixée). Pas de validation
manuelle côté Azure : le secret client donne le droit de signer, à révoquer
au moindre doute. Microsoft indique que son action ne gère pas les runners
Windows ARM : la signature de la version ARM64 (job sur `windows-11-arm`)
n'a pas pu être testée.

## Vérifier un exe soi-même

- Windows : clic droit › Propriétés › onglet **Signatures numériques**.
- PowerShell : `Get-AuthenticodeSignature .\Veldra-Mesh-…-installateur.exe`
  (Status `Valid`).
- SDK Windows : `signtool verify /pa /v fichier.exe`.

La signature Authenticode dit qui a publié le fichier pour Windows ; les
mises à jour de Veldra Mesh, elles, restent vérifiées par la fiche
`maj-signee.json` (voir [MISES-A-JOUR.md](MISES-A-JOUR.md)), signature
Windows ou pas.
