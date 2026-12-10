# Veldra Mesh: rules for Claude (and every contributor)

Read before any work on this repository. Contributor rules are in
[CONTRIBUTING.md](CONTRIBUTING.md), the design in
[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) and the release process in
[docs/HOW-WE-WORK.md](docs/HOW-WE-WORK.md).

## Language

- **Everything in the repository is in English**: code (names, comments,
  internal logs, tests), commit messages, PRs, issues opened by Claude and
  technical docs.
- **Messages to damien are in French.**
- The interface is translated through `app/ui/js/locales` (`en.js` is the
  reference). User-facing text never goes straight into code.
- `README.md` (English) and `README.fr.md` (French) are kept in sync. Other docs
  are English only, except the user guide `docs/DOCKER.md` (bilingual).
- French names survive only where they are stored or sent over the network;
  see the glossary in docs/ARCHITECTURE.md.

## Never break installed versions

Wire and storage names never change: signed listings, JSON fields, DHT keys,
`/v1/…` routes, mail, Iroh, Torznab, CLI subcommands, SQLite tables/columns
(only through a migration), data files, keychain entries, `localStorage` keys.
A renamed serialized Rust field keeps its old name with
`#[serde(rename = "…")]`. Before a release, test an upgrade from the previous
version with real data, and check old peers still talk to the new one.

## Commits

[Conventional Commits](https://www.conventionalcommits.org/en/v1.0.0/), in
English: `fix(shares): …`, `feat(torznab): …`, `refactor: …`, `docs: …`,
`ci: …`. Checked by `tools/ci/check-commits.sh` in CI.

## Workflow: work Forgejo and the test machine before GitHub

1. Everything is tested first on the **work Forgejo** (git remote `forgejo`)
   and on the **Windows test machine** (Forgejo runner `windows`). Their
   addresses are not in this public repository: see the project memory and
   `~/.config/veldra-circuit/env` on the maintainer's PC.
2. One task = **one GitHub issue** + **one branch on Forgejo** from `dev`
   (`claude/<topic>`). Every push runs the Linux and Windows tests and the
   coverage check (`.forgejo/workflows/tests.yml`).
3. A green task joins **`dev`** (with a green visual test if it touches the
   interface, see below). Before publishing, the checks and the visual test
   on the test machine (`.forgejo/workflows/verification.yml`, `visual.yml`)
   must be green (`publier-dev.sh` starts them if missing).
4. **No trial branch on GitHub.** Nothing goes there before it is green on
   Forgejo. The only way to GitHub is `outils/circuit/publier-dev.sh`: a
   single "Week of …" PR with the `dev` batch.
5. After the merge on GitHub: `outils/circuit/synchro-main.sh`.
6. **One release a week, on Saturday.** **Never publish a release (tag `v*`,
   GitHub release, server) without damien's written approval**, and only after
   the manual part of the pre-release checklist (docs/HOW-WE-WORK.md).

## Visual test: required before any merge and any release

A screenshot test of the interface (`.forgejo/workflows/visual.yml`, stage 4
of `tools/chain`) must be **green on the test machine**:

- before a branch joins `dev`, when it touches the interface or the CSS
  (it runs on its own on such a push; otherwise start it by hand);
- before the week's PR (`publier-dev.sh` checks it and starts it if missing);
- before any release (pre-release checklist).

It opens every main page and settings section, dark and light, wide and
narrow window, checks the layout (right panel shown on a wide window, no
stylesheet block lost, no page wider than the window) and compares each page
with `tools/chain/ui/baselines/`. Those references are made on the test
machine (`UI_UPDATE=1`) and **looked at, page by page, before they are
committed**: never accept new references just to make the test pass. A
wanted change of the interface updates its references in the same branch.
Why: #191 broke 21 stylesheets and hid the right panel with every other test
green (#203).

## Test machine: one heavy job at a time

The Windows test machine has 8 GB of memory. **One heavy job at a time**,
day and night (build, tests, clippy, CodeQL, fuzzing, WSL). Every Forgejo job
on the machine, Windows runner and WSL runners alike, takes the machine lock
(`outils/circuit/machine-lock.ps1`, `machine-lock.sh` in WSL) and waits while
another job holds it. By hand, take it too before a heavy command:
`outils\circuit\machine-lock.ps1 take -Who "by hand"`, then `give` with the
same name.

## Issues, labels and changelog

- **One issue per task**, even a small one, so the roadmap stays current; the
  commit or PR closes it (`Closes #123`).
- **Priority** label on every issue: `urgent` (now), `important` (next
  release), `plus tard` (later).
- User reports arrive through the "User feedback" issue template (version,
  system, `journal-veldra.txt` and `shares.json`), label `retour utilisateur`.
- **Every PR adds its line to `CHANGELOG.md`** under "Unreleased" (French then
  English, the changelog stays bilingual for users). On release, that block
  takes the version number.
- **Release calendar** (docs/HOW-WE-WORK.md): on each release, move it to
  "Latest releases" and announce the next one (Saturday date, planned content).

## Before starting a task

- `git fetch forgejo origin`: another thread may already be on it.
- Start from `forgejo/dev`, not `origin/main`.
- Local tests: `cargo test -p veldra-core -p veldrad`.

## What we don't do

- Push a trial branch, or open a task PR, on GitHub.
- Publish a release, sign an update or touch the relay without damien's
  approval.
- Write a password, token, key, private IP address or machine name in the
  repository (it is public) or in a message.
