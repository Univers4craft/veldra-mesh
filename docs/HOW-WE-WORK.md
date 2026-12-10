<div align="center">

# How we work on Veldra Mesh

**Test first, publish second.** Nothing reaches GitHub before it has been
built and tested on our own test machines, on Windows and on Linux.

</div>

---

## The 3-step workflow

```mermaid
flowchart LR
    A["1 · Task<br/>issue + branch"] --> B["2 · Tests<br/>Linux + Windows"]
    B -->|green| C["dev<br/>week's batch"]
    C --> D["Pre-release<br/>checks"]
    D -->|green| E["3 · One PR<br/>on GitHub"]
    E --> F["Saturday<br/>release"]
```

1. **We code on a branch**, one per task, each linked to an issue.
2. **We test on our machines**: a private [Forgejo](https://forgejo.org)
   server receives every push and runs the build and the tests on Linux and on
   Windows (a real Windows PC, not a CI virtual machine). Green tasks join the
   **`dev`** branch, which gathers the week's work.
3. **One clean PR on GitHub**, only when everything is green. `main` only gets
   what is ready to ship. **No trial branch ever goes to GitHub.**

## Language

Code, comments, commit messages and technical docs are in English. The user
interface is translated. The README exists in English
([README.md](../README.md)) and in French ([README.fr.md](../README.fr.md)).

## One issue per task

Every task, even a small one, has its issue: that is what keeps the
[roadmap](https://github.com/users/Veldra-opensource/projects/1) up to date on
its own. The commit that finishes it closes it (`Closes #123`).

| Label | Meaning |
|---|---|
| 🔴 `urgent` | fix now (crash, data loss, security) |
| 🟡 `important` | for the next release |
| 🔵 `plus tard` (later) | good idea, when there is time |
| 🟢 `retour utilisateur` (user feedback) | reported by a user |

A problem while using Veldra Mesh? The
[**User feedback**](https://github.com/Veldra-opensource/veldra-mesh/issues/new/choose)
template asks for the version, the system and the log (`journal-veldra.txt`),
so it gets fixed faster. Issues in English are very welcome.

## One release a week

Rather than several releases on the same day, **one release a week, on
Saturday** ([calendar](#release-calendar)),
built from the `dev` batch. Every change is written down, in French and in
English, in the [**CHANGELOG**](../CHANGELOG.md).

A release only ships after the checklist below, and with the maintainer's
approval.

## Release calendar

**A release ships every Saturday**, when something is ready and checked. It
arrives on its own through the app's automatic update.

### Next release: v0.3.16, Saturday 19 December 2026

Content to come from the `dev` batch.

Work in progress: [roadmap](https://github.com/users/Veldra-opensource/projects/1)
and [`important` issues](https://github.com/Veldra-opensource/veldra-mesh/issues?q=is%3Aopen+label%3Aimportant).

### Latest releases

| Version | Date | Summary |
|---|---|---|
| [v0.3.15](https://github.com/Veldra-opensource/veldra-mesh/releases/tag/v0.3.15) | 10 December 2026 | Urgent fix: the right panel (network, online contacts) is back; shares, security updates |
| [v0.3.14](https://github.com/Veldra-opensource/veldra-mesh/releases/tag/v0.3.14) | 9 December 2026 | Torznab: a film is found whatever its title |
| [v0.3.13](https://github.com/Veldra-opensource/veldra-mesh/releases/tag/v0.3.13) | 9 December 2026 | Settings › Server as tabs, firewall |
| [v0.3.12](https://github.com/Veldra-opensource/veldra-mesh/releases/tag/v0.3.12) | 9 December 2026 | Server web page switched on from the app; Torznab reachable from Docker or a NAS |

Details of every release: [CHANGELOG](../CHANGELOG.md).

## Pre-release checklist

### Automatic, on the Windows test machine

| # | Check |
|---|---|
| 1 | The candidate (service + app) builds on Windows |
| 2 | The latest published release starts (portable build, isolated data) |
| 3 | **Update**: the candidate replaces the previous release on the same data (settings and token kept, new build number) |
| 4 | **Share scan**: a folder is analysed and a .torrent is created |
| 5 | **Torznab** (Prowlarr, Radarr): capabilities, search, wrong key refused |
| 6 | **Mesh**: mesh relays are reached, peers are seen |
| 7 | **Visual test**: every main page and settings section, dark and light, wide and narrow, compared with the reviewed reference screenshots; right panel shown, no stylesheet block lost |

These checks publish nothing on the mesh. Scripts:
[`outils/circuit/verifier-avant-publication.ps1`](../outils/circuit/verifier-avant-publication.ps1)
(1 to 6) and [`.forgejo/workflows/visual.yml`](../.forgejo/workflows/visual.yml) (7).
The visual test is also required before any merge that touches the
interface, and before the week's PR.

### By hand, before accepting a release

- [ ] **Install** with the Windows installer, then a clean **uninstall**.
- [ ] Real **automatic update** from the previous release.
- [ ] The **window** in light and dark mode, with no display glitch: open
      the visual test's screenshots of the candidate and look at each page.
- [ ] **Prowlarr / Radarr**: indexer test and a real search.
- [ ] **Real mesh**: a share, a download and a private message between two
      PCs.

## The tools

| File | Role |
|---|---|
| [`.forgejo/workflows/tests.yml`](../.forgejo/workflows/tests.yml) | Linux and Windows tests on every push (on Forgejo; GitHub ignores this folder) |
| [`.forgejo/workflows/verification.yml`](../.forgejo/workflows/verification.yml) | Pre-release checks |
| [`.forgejo/workflows/visual.yml`](../.forgejo/workflows/visual.yml) | Visual test of the interface, required before merging and publishing |
| [`.forgejo/workflows/chain.yml`](../.forgejo/workflows/chain.yml) | Test chain, one stage at a time: code and security, install, mesh, interface, load, Prowlarr, real Linux ([tools/chain](../tools/chain/README.md)) |
| [`outils/circuit/machine-lock.ps1`](../outils/circuit/machine-lock.ps1) | One heavy job at a time on the Windows test machine (lock taken by every job, WSL included) |
| [`outils/circuit/publier-dev.sh`](../outils/circuit/publier-dev.sh) | Checks that everything is green, then opens the week's PR |
| [`outils/circuit/synchro-main.sh`](../outils/circuit/synchro-main.sh) | After the merge: `main` goes back to Forgejo, `dev` restarts from it |
| [`CHANGELOG.md`](../CHANGELOG.md) | Bilingual changelog |
| [`CLAUDE.md`](../CLAUDE.md) | The same rules, for coding assistants |

## Contributing from outside

Pull requests from contributors are still welcome on GitHub: they are taken
into `dev`, tested on our machines with the rest of the batch, then published
with the week's PR (your name stays on your commits).
