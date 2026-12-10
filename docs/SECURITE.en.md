<div align="center">

<a href="SECURITE.md"><img src="images/vitrine/langue-fr.svg" alt="Lire cette page en français" height="64"></a>&nbsp;&nbsp;&nbsp;<a href="SECURITE.en.md"><img src="images/vitrine/langue-en-actif.svg" alt="English (current page)" height="64"></a>

### 🇫🇷 Vous parlez français ? **[Cette page est en français ici → SECURITE.md](SECURITE.md)**

# Automatic security checks

</div>

Every push is checked automatically, for the desktop app, the `veldrad`
service and the server Docker image (NAS). A red check blocks the weekly
batch just like a red test ([workflow](ORGANISATION.en.md)).

## What is checked

| Check | Tool | Where | When |
|---|---|---|---|
| Known vulnerabilities in dependencies (RustSec database) | `cargo audit`, `cargo deny` | Windows test machine + GitHub | every push, every PR, every Monday |
| GPL-3.0-compatible licences, dependencies only from crates.io, no yanked version | `cargo deny` | Windows test machine + GitHub | every push, every PR |
| Rust code (strict lints, warnings are errors) | `clippy` | Windows test machine | every push |
| Static analysis (injections, paths, crypto, secrets…) of the Rust code and the UI JavaScript | CodeQL | test machine every night (JavaScript, then Rust alone on the machine); GitHub for every PR (Security tab) | nightly; every PR |
| Docker image: Dockerfile, configuration, vulnerabilities, secrets in the repository | `hadolint`, `trivy` | Windows test machine | every push; Debian base image nightly |
| Fuzzing of network inputs | `cargo-fuzz` (libFuzzer) | Linux | nightly, 20 min per target |

## Fuzzing

Fuzzing feeds millions of crafted inputs to the functions that read what
comes from the network, to find a crash before an attacker does. Targets
(`fuzz/fuzz_targets/`):

| Target | What is read |
|---|---|
| `fiche` | signed catalogue entries received from peers |
| `signes` | reviews, wishes, proposals, complements, nicknames, store revocations, update manifest |
| `messages` | presence and room messages, sealed private messages |
| `courrier` | letters to creators (proof of work, opening) |
| `relais` | keys and data received over the server's direct connection |
| `boutique_zip` | store module .zip archives |
| `bencode` | received .torrent files |

To run a target by hand (Linux, nightly toolchain):

```sh
cargo install cargo-fuzz
cd fuzz && cargo +nightly fuzz run fiche -- -max_total_time=60
```

Corpus seeds (`fuzz/corpus/*/graine-*`) are regenerated with
`cargo run --example graines` in `fuzz/`.

## Running the checks by hand

On the Windows test machine, from the repository:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File outils\securite\controles.ps1 -Controle tout
```

Files: [`controles.ps1`](../outils/securite/controles.ps1),
[`fuzzing.sh`](../outils/securite/fuzzing.sh),
[`.forgejo/workflows/securite.yml`](../.forgejo/workflows/securite.yml) (every push),
[`securite-nuit.yml`](../.forgejo/workflows/securite-nuit.yml) and [`fuzzing.yml`](../.forgejo/workflows/fuzzing.yml) (nightly),
[`.github/workflows/securite.yml`](../.github/workflows/securite.yml).

## Exceptions

Every exception is written down with its reason in
[`deny.toml`](../deny.toml) and [`.cargo/audit.toml`](../.cargo/audit.toml)
(dependencies), [`.hadolint.yaml`](../.hadolint.yaml) and
[`.trivyignore`](../.trivyignore) (Docker), and tracked by an issue when a
fix is planned.

## Reporting a vulnerability

Please do not report a security vulnerability in a public issue: use
["Report a vulnerability"](https://github.com/Veldra-opensource/veldra-mesh/security/advisories/new)
(private report on GitHub).

<div align="center">
<br>
<a href="SECURITE.md"><img src="images/vitrine/langue-fr.svg" alt="Français" height="48"></a>&nbsp;&nbsp;<a href="SECURITE.en.md"><img src="images/vitrine/langue-en-actif.svg" alt="English" height="48"></a>
</div>
