# Veldra Mesh relay (Settings › Server)

A relay is the `veldrad` service, run without a window on a Debian/Ubuntu
server (systemd required). It keeps the network's listings and serves them again
(listing server, DHT, rendezvous) when users' PCs are off. It receives the
network's signed updates like any other Veldra (only `veldrad` is installed).

For a NAS (Synology, QNAP...) or a machine with Docker, without SSH or
systemd, see the Docker image instead: [DOCKER.md](DOCKER.md). It runs
the same relay and the application connects to it directly, on the local
network, with the container's token (`service/src/direct/`).

The relay has **no web interface**. The application connects to it over SSH
(`service/src/serveur/`, russh library) and drives it by itself:

| Action | On the server |
| --- | --- |
| Install / update | sends `veldrad` and the `veldra-relais` script, then `veldra-relais installer` |
| State | `veldra-relais etat` → `veldrad relais-etat` (JSON) |
| Settings | `veldra-relais config` (JSON on input) → `veldrad relais-config`, then restart |
| Log | `veldra-relais journal` |
| Start, stop, restart | `veldra-relais demarrer|arreter|redemarrer` |
| Uninstall | `veldra-relais desinstaller [--donnees]` |

- Normal account: everything stays in the account (`~/.local/share/veldra-relais`,
  user systemd service). `loginctl enable-linger` keeps it running
  after logout. If the account has `sudo`, the SSH password is used to
  enable it (passed on standard input, never as an argument).
- root: `veldra-relais` system account, system service, ports opened in
  ufw if it is active. Log in `/var/log/veldra-relais/` (a root-owned folder:
  the relay's account cannot place a symbolic link there that root would follow).
- The service sent is the PC's own if it runs on the same system, otherwise
  that of the latest published version, requested from the other Veldras (hash
  verified).
- SSH secrets: system keychain (`serveur:password`, `serveur:key`,
  `serveur:passphrase`). The server's key is remembered on first
  connection. If it changes, the application refuses until it has been
  accepted.
- On the relay (`VELDRA_RELAIS=1`), the keychain is never used.

Real test (container with systemd and sshd):

```
VELDRA_TEST_SSH=host:port:user VELDRA_TEST_SSH_PASSWORD=… \
VELDRA_TEST_BINAIRE=target/release/veldrad \
cargo test -p veldrad -- --ignored vrai_serveur --nocapture
```

## Mesh and network

A relay identifies itself with the `X-Veldra-Relais` header (an anonymous id derived
from its node key, no address or pseudo), both on the listing pages
it serves and on the requests it makes to other Veldras. Each Veldra
remembers the relays seen less than 30 minutes ago (`GET /v1/maillage/relais`)
and the Mesh draws them as green diamonds. On a machine that
has a public address itself (VPS), UPnP is not tried: state "direct".
