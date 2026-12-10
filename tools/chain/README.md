# Test chain

One chain of checks on the test machine, run **strictly one stage at a
time**: a stage starts only when the previous one is entirely green
([#199](https://github.com/veldra-opensource/veldra-mesh/issues/199)).
Workflow: [`.forgejo/workflows/chain.yml`](../../.forgejo/workflows/chain.yml).

| # | Stage | Where | Script |
|---|---|---|---|
| 1 | **Code**: tests, clippy, coverage, security checks | Windows, WSL | `cargo test`, `cargo clippy`, `cargo llvm-cov`, security checks |
| 2 | **Install and update**: latest release, then the candidate on the same data | Windows | [`outils/circuit/verifier-avant-publication.ps1`](../../outils/circuit/verifier-avant-publication.ps1) |
| 3 | **Mesh end to end**: 3 nodes find each other, exchange a listing, a private message, a room message and a torrent | WSL, Docker | [`mesh.sh`](mesh.sh) |
| 4 | **Interface**: visual test (every main page and settings section, dark and light, wide and narrow, layout checks, screenshots compared), then sign in, search, open a listing, switch to English. Also runs alone as the required visual test ([`visual.yml`](../../.forgejo/workflows/visual.yml)) | WSL, Docker, Playwright | [`ui.sh`](ui.sh), [`ui/ui.spec.cjs`](ui/ui.spec.cjs) |
| 5 | **Load**: 100,000 listings, search times and memory | WSL, Docker | [`load.sh`](load.sh) |
| 6 | **Torznab** against a real Prowlarr | WSL, Docker | [`prowlarr.sh`](prowlarr.sh) |
| 7 | **Real Linux**: the published .deb installed with apt on Debian 13 and Ubuntu 24.04, then updated to the candidate | WSL, Docker | [`linux.sh`](linux.sh) |

## Nothing reaches the real mesh

Stages 3 to 7 run `veldrad` in Docker containers on a private network
([`lib.sh`](lib.sh)): no NAT, and an iptables `DOCKER-USER` rule drops every
packet leaving it (only the local broadcast used to discover other Veldra
instances is let through). Test listings, messages and torrents stay there.
The containers use the real Docker launcher
([`outils/docker/veldra-docker.sh`](../../outils/docker/veldra-docker.sh)) with
binaries built beforehand (build cache of the test machine).

The test client [`tools/e2e`](../e2e/src/main.rs) (`veldra-e2e`) talks to a
node's local API like the app does: same token, same signed presences and
messages, same sealed private messages.

## Running a stage by hand

On Linux with Docker (root, or the docker group and `sudo` for iptables):

```sh
cargo build --release -p veldrad -p veldra-e2e
mkdir -p /tmp/bin && cp target/release/veldrad target/release/veldra-e2e /tmp/bin/
# Catalogues for stages 4 to 6 (3,000 listings) and 5 (100,000).
VELDRA_LOAD_DB=/tmp/ui/catalogue.sqlite3 VELDRA_LOAD_COUNT=3000 \
  cargo test --release -p veldrad fill_catalogue_for_load_check -- --ignored
VELDRA_LOAD_DB=/tmp/load/catalogue.sqlite3 VELDRA_LOAD_COUNT=100000 \
  cargo test --release -p veldrad fill_catalogue_for_load_check -- --ignored

tools/chain/mesh.sh /tmp/bin
tools/chain/ui.sh /tmp/bin /tmp/ui/catalogue.sqlite3
tools/chain/load.sh /tmp/bin /tmp/load/catalogue.sqlite3
tools/chain/prowlarr.sh /tmp/bin /tmp/ui/catalogue.sqlite3
cargo build --release -p veldra && cp target/release/veldra /tmp/bin/
tools/chain/linux.sh /tmp/bin
```

`KEEP=1` leaves the containers running to look inside
(`docker exec -it node1 sh`). The interface's reference screenshots
(`ui/baselines/`) are made on the test machine with `UI_UPDATE=1`, then
looked at page by page before they are committed; a missing reference fails
the run. Remake them only after a wanted change of the interface, in the
same branch as that change.

## Limits

| Stage | Limit | Variable |
|---|---|---|
| Load | search p95 ≤ 2,000 ms | `LOAD_MAX_P95_MS` |
| Load | service memory ≤ 700 MB | `LOAD_MAX_MEM_MB` |
| Load | ready in ≤ 300 s | `LOAD_MAX_START_S` |
| Interface | ≤ 2 % of pixels changed per screenshot | `ui/playwright.config.cjs` |
