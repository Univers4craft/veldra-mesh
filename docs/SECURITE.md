<div align="center">

<a href="SECURITE.md"><img src="images/vitrine/langue-fr-actif.svg" alt="Français (page actuelle)" height="64"></a>&nbsp;&nbsp;&nbsp;<a href="SECURITE.en.md"><img src="images/vitrine/langue-en.svg" alt="Read this page in English" height="64"></a>

### 🇬🇧 English speaker? **[This page is in English here → SECURITE.en.md](SECURITE.en.md)**

# Contrôles de sécurité automatiques

</div>

Chaque push est contrôlé automatiquement, pour l'application, le service
`veldrad` et l'image Docker du serveur (NAS). Un contrôle rouge bloque le lot
de la semaine comme un test rouge ([circuit](ORGANISATION.md)).

## Ce qui est contrôlé

| Contrôle | Outil | Où | Quand |
|---|---|---|---|
| Failles connues des dépendances (base RustSec) | `cargo audit`, `cargo deny` | machine de test Windows + GitHub | chaque push, chaque PR, chaque lundi |
| Licences compatibles GPL-3.0, dépendances seulement depuis crates.io, pas de version retirée | `cargo deny` | machine de test Windows + GitHub | chaque push, chaque PR |
| Code Rust (lints stricts, avertissements = erreurs) | `clippy` | machine de test Windows | chaque push |
| Analyse statique (injections, chemins, crypto, secrets…) du Rust et du JavaScript de l'interface | CodeQL | machine de test chaque nuit (JavaScript, puis Rust seul sur la machine) ; GitHub à chaque PR (onglet Security) | nuit ; chaque PR |
| Image Docker : Dockerfile, configuration, failles, secrets dans le dépôt | `hadolint`, `trivy` | machine de test Windows | chaque push ; image Debian de base la nuit |
| Fuzzing des entrées réseau | `cargo-fuzz` (libFuzzer) | Linux | chaque nuit, 20 min par cible |

## Fuzzing

Le fuzzing envoie des millions d'entrées fabriquées aux fonctions qui lisent
ce qui arrive du réseau, pour trouver un plantage avant un attaquant. Cibles
(`fuzz/fuzz_targets/`) :

| Cible | Ce qui est lu |
|---|---|
| `fiche` | fiches du catalogue signées reçues des pairs |
| `signes` | avis, souhaits, propositions, compléments, pseudos, révocations de la boutique, manifeste de mise à jour |
| `messages` | présence et messages de salon, messages privés scellés |
| `courrier` | lettres aux créateurs (preuve de travail, ouverture) |
| `relais` | clés et contenus reçus par la connexion directe du serveur |
| `boutique_zip` | archives .zip des modules de la boutique |
| `bencode` | fichiers .torrent reçus |

Pour lancer une cible à la main (Linux, chaîne nightly) :

```sh
cargo install cargo-fuzz
cd fuzz && cargo +nightly fuzz run fiche -- -max_total_time=60
```

Les graines du corpus (`fuzz/corpus/*/graine-*`) sont refaites par
`cargo run --example graines` dans `fuzz/`.

## Lancer les contrôles à la main

Sur la machine de test Windows, depuis le dépôt :

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File outils\securite\controles.ps1 -Controle tout
```

Fichiers : [`controles.ps1`](../outils/securite/controles.ps1),
[`fuzzing.sh`](../outils/securite/fuzzing.sh),
[`.forgejo/workflows/securite.yml`](../.forgejo/workflows/securite.yml) (chaque push),
[`securite-nuit.yml`](../.forgejo/workflows/securite-nuit.yml) et [`fuzzing.yml`](../.forgejo/workflows/fuzzing.yml) (la nuit),
[`.github/workflows/securite.yml`](../.github/workflows/securite.yml).

## Exceptions

Toute exception est écrite avec sa raison dans
[`deny.toml`](../deny.toml) et [`.cargo/audit.toml`](../.cargo/audit.toml)
(dépendances), [`.hadolint.yaml`](../.hadolint.yaml) et
[`.trivyignore`](../.trivyignore) (Docker), et suivie par une issue quand une
correction est prévue.

## Signaler une faille

Une faille de sécurité ne se signale pas dans une issue publique : utilisez
[« Report a vulnerability »](https://github.com/Veldra-opensource/veldra-mesh/security/advisories/new)
(signalement privé sur GitHub).

<div align="center">
<br>
<a href="SECURITE.md"><img src="images/vitrine/langue-fr-actif.svg" alt="Français" height="48"></a>&nbsp;&nbsp;<a href="SECURITE.en.md"><img src="images/vitrine/langue-en.svg" alt="English" height="48"></a>
</div>
