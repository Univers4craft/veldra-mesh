# Veldra Mesh updates

## In short

- Each version is **built on GitHub**, never on a PC, in a reproducible
  way: anyone can rebuild it and get the same bytes.
- Its **release manifest** (`maj-signee.json`: number, commit, release notes, and
  for each system the SHA-256 hash and size of each binary) is
  **signed on GitHub**, with an Ed25519 key that only exists in a GitHub
  secret, and **only after the creator's manual approval**.
- The allowed public keys are written in the code:
  `crates/veldra-core/signature-maj.pub`.
- On the user's side, the default source is **GitHub**, checked **every
  10 minutes** (a single request to the API). If it does not answer twice
  in a row, it is **no longer checked for 24 h** (pause kept in
  `maj/github-pause`, lifted as soon as it answers again or when GitHub is
  chosen again; the "Check for updates" button tries it anyway).
  Meanwhile, the **other Veldras** act as a fallback (at most every
  30 minutes): the manifest and the files are verified there in exactly the
  same way. If the repository has disappeared, the source switches to peer to peer.
- A new version is downloaded and verified, then **waits for the
  user to click "Install"** (Settings › Updates). Automatic installation can be
  chosen. A relay with no window installs by itself.
- No PC publishes a version, not even the creator's.

## Checks on the user's side

A version is only installed if:

1. the manifest carries the signature of a key in `signature-maj.pub`;
2. its number is newer than the installed version (no rollback
   possible);
3. each downloaded file has exactly the size and SHA-256 hash
   written in the manifest;
4. it only replaces `veldra`/`veldrad` (`.exe` on Windows).

HTTPS and the GitHub account are not enough: a Release without a valid
signature is ignored.

## Publishing a version (creator)

1. Push to `main`, then create the `vX.Y.Z` tag (or run
   "Paquets" by hand with a number).
2. The workflow builds everything, then the `reproductible` job rebuilds the Linux
   service on another machine and requires the same bytes.
3. The `publication` job waits: GitHub sends an approval request.
   Check the commit, then **Approve and deploy**. Nothing is signed before.
4. The manifest is signed, the Release is published, and the Veldras offer it to their
   users within half an hour.

Run by hand **without** a number, the workflow makes a draft test Release,
unsigned and with no approval.

## Server-only versions

The server (Docker relay, NAS or Linux) has its own versions, so it can
be improved without releasing a new app version:

1. Create the `serveur-vX.Y.Z` tag (or run "Serveur" by hand with
   a number and a line of release notes).
2. The workflow builds `veldrad` for Linux x86_64 and 64-bit ARM, rebuilds
   the x86_64 one elsewhere (same bytes required), then waits for approval
   in the `CLE_SIGNATURE_MAJ` environment, as for the application.
3. The `maj-serveur-signee.json` manifest (same format, same key) is signed and
   the Release published **without** being marked "latest": the application
   does not see it. The "Docker" workflow also publishes the
   `serveur-X.Y.Z` image (and `latest`).
4. Servers look at the latest application version **and** the latest
   server version, and take the most recent one (build number). Same checks as
   above. By default, a server installs at night, between 3 am and 5 am. It keeps the previous version
   (`veldrad.precedent`) for a rollback, and a rejected version (rollback
   requested, or a container that no longer started) is never
   reinstalled.

A PC with a window refuses a package that does not contain the window: a
server-only version cannot leave the service and the window mismatched.

## Setup (once)

1. **Protected environment**: Settings › Environments › New environment
   `CLE_SIGNATURE_MAJ` › tick *Required reviewers* and add yourself. The job refuses to
   sign if this protection is missing.
2. **Publishing key**, on a trusted PC:

       node outils/github/nouvelle-cle-maj.mjs --gh veldra-opensource/veldra-mesh

   (without `--gh`, the private key is shown once: paste it into
   Settings › Environments › CLE_SIGNATURE_MAJ › Add secret, name
   `CLE_SIGNATURE_MAJ`, then close the terminal). The private key is never
   written to disk.
3. Add the displayed public key to `crates/veldra-core/signature-maj.pub`
   and push. As long as this file is empty, updates are off.

## Transition from earlier versions (≤ 0.2.x)

Earlier versions only know the creator's old key
(`createur.pub`, which stays on their PC for the "A word to the
creator" letters).

- In GitHub mode, they still read the old
  `maj-<platform>.json` manifests (kept in the Releases) and move by themselves to the
  new version.
- In peer-to-peer mode, the old key's signature is needed: on the
  creator's PC, Settings › Updates › **Countersign for old
  versions**. This button can only sign the latest manifest already signed by
  GitHub, nothing else. The countersigned manifest is then passed from Veldra
  to Veldra.

Once the old versions have moved on, this button and the `signature` field
can be removed.

## Changing the publishing key

1. Create the new key (above) and add its line to
   `signature-maj.pub`, keeping the old one.
2. Publish a version, signed by the old key (secret not yet changed).
3. Replace the secret with the new key, remove the old line, publish.

`CLE_SIGNATURE_MAJ` can hold several keys separated by a space:
the manifest then carries one signature per key.

## Verifying a binary yourself

    git clone https://github.com/veldra-opensource/veldra-mesh && cd veldra-mesh
    git checkout <commit of the manifest>
    rustup toolchain install 1.97.0   # RUST_VERSION of the workflow
    VELDRA_VERSION=<version, e.g. 0.3.3> \
    RUSTFLAGS="--remap-path-prefix=$PWD=/veldra --remap-path-prefix=$HOME/.cargo=/cargo" \
      cargo +1.97.0 build --release --locked -p veldrad
    sha256sum target/release/veldrad   # = hash of linux-x86_64/veldrad in maj-signee.json

`VELDRA_VERSION` is the version shown in "About": it goes into
the binary, so you must give the one of the Release being verified.

The Linux service is checked at each publication by the
`reproductible` job. The other binaries (Tauri window, Windows) are built
with the same settings (`/Brepro` on Windows) but are not yet
compared again automatically. When Authenticode signing is active
([WINDOWS-SIGNING.md](WINDOWS-SIGNING.md)), the published Windows exes and
their hashes in the manifest are the **signed** ones. To compare them with a
rebuild, compare the Authenticode hash, which ignores the signature.
