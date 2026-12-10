# Signing Windows executables (Authenticode)

Issue [#19](https://github.com/veldra-opensource/veldra-mesh/issues/19).

## In short

- **State**: everything is ready in the "Paquets" workflow, but **inactive** until
  the certificate exists. With no settings, the `.exe` files are published
  as before, unsigned, and the workflow says so ("Windows signing
  skipped").
- **Choice**: [SignPath Foundation](https://signpath.org), **free** for
  open source projects. The private key stays in SignPath's HSM.
  GitHub only holds a token that allows *requesting* a signature, which the
  creator approves by hand on SignPath.
- **Second route, already wired**: Azure Artifact Signing (formerly Trusted
  Signing), about $9.99 per month, but reserved for individuals in the
  United States and Canada (EU organizations are eligible).
- **What signing changes**: Windows shows a verified publisher instead of
  "Unknown publisher". The SmartScreen warning ("Windows protected
  your PC") **does not go away on day one**: it fades once
  the certificate has gained enough reputation (downloads without
  incident). No certificate, not even EV, removes it outright.

## What is signed

For each Windows version (x64, 32-bit, ARM64):

| File | Where it goes |
| --- | --- |
| `veldra.exe`, `veldrad.exe` | in the installer, the portable version and the updates (`maj-windows-…-veldra.exe`, `…-veldrad.exe`) |
| `Veldra-Mesh-…-installateur.exe` | the Release |

The uninstaller created by the installer (`uninstall.exe`) is not
signed: it is never downloaded, so SmartScreen does not check it.

## Options studied (December 2026)

| Option | Cost | Available to an individual in France? | In GitHub CI | Publisher shown |
| --- | --- | --- | --- | --- |
| **SignPath Foundation** | free | yes (the project is reviewed, not an identity) | yes, official action, key in SignPath's HSM | "SignPath Foundation" |
| **Azure Artifact Signing** (formerly Trusted Signing) | ≈ $9.99/month (Basic, 5,000 signatures); $99.99/month (Premium); paid Azure subscription required | **no**: individuals in the United States and Canada only; organizations in the EU, the United Kingdom and a few other countries | yes, key in Microsoft's HSM, certificates renewed automatically | verified name of the person or organization |
| **Certum Open Source Code Signing** (SimplySign cloud) | €49 | yes | hard: each session needs a code from the SimplySign mobile app | "Open Source Developer," followed by the person's **real name** |
| **Standard OV certificate** on a cloud HSM (e.g. SSL.com eSigner, DigiCert KeyLocker) | $150 to $300/year for the certificate, plus the cloud service (eSigner: $20/month for 20 signatures) | yes | yes (command-line tools with a TOTP code) | verified name |
| **EV certificate** | $400/year and more | rarely (company) | yes, on a cloud HSM | company name |

Since June 2023, the private key of a code signing certificate must be
in an HSM: no more `.pfx` file to put in a GitHub secret.
All the options above keep the key in an HSM. CI only gets
the right to sign.

### Real effect on SmartScreen

According to Microsoft's documentation ("SmartScreen reputation" page):

- an unsigned file starts from zero with each version;
- a signed file benefits from the **certificate's** reputation: once
  it is earned, later versions signed the same way pass
  without a warning;
- it takes "several weeks and hundreds of installs", with no published
  threshold, and nothing speeds it up for the general public;
- EV certificates have had no SmartScreen advantage since 2024.

With SignPath Foundation, the publisher is the foundation, which already signs
other well-known projects: its reputation may help, but Microsoft promises
nothing and each new file also keeps its own reputation. In
return, the publisher shown is "SignPath Foundation" and not Veldra
Mesh.

### Why SignPath Foundation

1. Free, and available without a company or a published identity: no person's
   name in the certificate.
2. The key never leaves the HSM, and each signature waits for the creator's
   manual approval on SignPath: the same principle as the
   `maj-signee.json` manifest (protected environment `CLE_SIGNATURE_MAJ`).
3. SignPath checks that the files come from this repository, built by
   GitHub (hosted runners): this fits with the reproducible build.

Drawbacks: the application may be refused (with no appeal), the
terms require a few pages and settings (below), and each
publication needs **6 approvals** on SignPath (3 Windows versions ×
executables then installer).

## What the "Paquets" workflow does

For the Windows jobs, when `SIGNATURE_WINDOWS` is `signpath` or `azure`:

1. `veldrad.exe` then `veldra.exe` are built (`tauri build --no-bundle`);
2. both exes are signed (SignPath or Azure);
3. the NSIS installer is built with these signed exes
   (`tauri bundle --no-binary-patching`, so that Tauri does not rewrite
   `veldra.exe` after signing);
4. the installer is signed;
5. "Gather" copies the signed files: installer, portable zip,
   update binaries, and computes their SHA-256 hashes in
   `maj-<platform>.json`. The `maj-signee.json` manifest, signed later
   in the `publication` job, therefore covers the **signed** files;
6. "Check Windows signatures" checks each published `.exe`, including
   those in the portable zip: valid, **timestamped** signature, and expected
   publisher if `SIGNATURE_WINDOWS_EDITEUR` is set.

Rules:

- `SIGNATURE_WINDOWS` variable empty: steps skipped, with a notice in the
  workflow summary. Publication continues without signing;
- pull request (PR): never signed;
- `SIGNATURE_WINDOWS` set but a secret or variable missing: **error**,
  so as not to publish without a signature by surprise;
- test drafts (run by hand without a number) are signed too:
  this is the way to test everything before a real version.

The `reproductible` job compares the **Linux** service: Windows signing
does not touch it. A signed Windows exe no longer has the same bytes as a rebuilt
exe. To compare it, compare the Authenticode hash, which
excludes the signature and the PE header checksum (for example with
the Python library `signify`), or remove the signature
(`osslsigncode remove-signature`) while allowing for the recomputed
checksum.

## Setup: SignPath Foundation (step by step)

### 1. Prepare the repository (foundation requirements)

Main requirements ([signpath.org/terms](https://signpath.org/terms)):
OSI license without a commercial dual license, no proprietary component,
maintained and already published project, features described on the
download page, uninstall possible, multi-factor authentication (MFA)
for the whole team on GitHub and SignPath, each version approved by hand.

Add to the README (and to the website's download page) a section
"Code signing policy", for example:

> **Code signing policy.** Windows executables are signed
> for free thanks to [SignPath.io](https://about.signpath.io), with a
> certificate from the [SignPath Foundation](https://signpath.org).
> Roles: authors and reviewers: the repository maintainers
> ([list](https://github.com/veldra-opensource/veldra-mesh/graphs/contributors));
> signature approver: the project creator.
> Privacy: Veldra Mesh does not send anything to another system beyond
> what you ask of it (peer-to-peer sharing, updates from
> GitHub); see the "Security and privacy" section.

(The foundation asks for the roles and their members: put the GitHub
accounts concerned at the time of the application.)

To check with SignPath: the foundation asks that the product name and
version written in the executables be those of the project. `veldra.exe`
carries them (Tauri). `veldrad.exe` has no version resource yet: if
SignPath requires it, one will have to be added (a small Windows `build.rs`).

### 2. Apply

1. Form: [signpath.org/apply](https://signpath.org/apply) (repository,
   license, description, download page, build system
   "GitHub Actions").
2. Wait for acceptance: SignPath creates the organization and the project, and
   gives the **organization ID**.

### 3. Set up SignPath

In the SignPath interface (app.signpath.io):

1. **Trusted Build Systems**: add "GitHub.com" and link it to the project;
   install the SignPath GitHub app on the repository.
2. **Project**: note its *slug* (e.g. `veldra-mesh`).
3. **Artifact configurations**: create two, with exactly these slugs.

   `executables`:

   ```xml
   <?xml version="1.0" encoding="utf-8"?>
   <artifact-configuration xmlns="http://signpath.io/artifact-configuration/v1">
     <zip-file>
       <pe-file path="veldra.exe"><authenticode-sign/></pe-file>
       <pe-file path="veldrad.exe"><authenticode-sign/></pe-file>
     </zip-file>
   </artifact-configuration>
   ```

   `installateur`:

   ```xml
   <?xml version="1.0" encoding="utf-8"?>
   <artifact-configuration xmlns="http://signpath.io/artifact-configuration/v1">
     <zip-file>
       <pe-file path="installateur.exe"><authenticode-sign/></pe-file>
     </zip-file>
   </artifact-configuration>
   ```

4. **Signing policy** `release-signing` (default name): add yourself as
   *Approver*, and require GitHub-hosted runners.
5. **CI user** (*Submitter* role on the project): create its **API
   token**. This token can only submit a request. Nothing is
   signed without approval.

### 4. Set up GitHub

Settings › Secrets and variables › Actions:

| Type | Name | Value |
| --- | --- | --- |
| Secret | `SIGNPATH_API_TOKEN` | API token of the CI user |
| Variable | `SIGNPATH_ORGANISATION` | SignPath organization ID |
| Variable | `SIGNPATH_PROJET` | slug of the SignPath project |
| Variable (optional) | `SIGNPATH_POLITIQUE` | slug of the policy, if other than `release-signing` |
| Variable (optional) | `SIGNATURE_WINDOWS_EDITEUR` | `SignPath Foundation` (refuses any other publisher) |
| Variable, **last** | `SIGNATURE_WINDOWS` | `signpath` |

These are **repository** secrets and variables (not an environment's): the
Windows jobs read them during the build. PRs from forks do not have
access to them, and the workflow never signs a PR.

### 5. Try it

1. Actions › Paquets › Run workflow, **without** a version number
   (draft).
2. On SignPath, approve the requests (2 per Windows version: 6 in total).
   Each job waits up to 2 hours.
3. In the workflow, the "Check Windows signatures" step must
   show for each exe "signed by … SignPath Foundation …, timestamped".
4. On a Windows PC: download the draft's installer, right-click ›
   Properties › Digital Signatures. The UAC prompt must show
   "Verified publisher: SignPath Foundation".

After that, each version (`vX.Y.Z` tag) needs these 6 approvals, in
addition to the one for the `CLE_SIGNATURE_MAJ` environment.

## Second route: Azure Artifact Signing

Possible if the project is carried by an eligible organization (an
EU non-profit, for example) or if Microsoft opens the service to
individuals in other countries.

1. Paid Azure subscription. Create an Artifact Signing account (Basic) in
   a nearby region (e.g. West Europe) and note its **endpoint**
   (e.g. `https://weu.codesigning.azure.net`) and its **name**.
2. Have the identity validated (organization or individual) in the portal,
   then create a "Public Trust" **certificate profile**.
3. Create an app registration (Entra ID) with a client secret, and
   give it the "Artifact Signing Certificate Profile Signer" role on the
   profile only.
4. GitHub, Settings › Secrets and variables › Actions:

   | Type | Name | Value |
   | --- | --- | --- |
   | Secret | `AZURE_CLIENT_SECRET` | secret of the application |
   | Variable | `AZURE_TENANT_ID` | tenant ID |
   | Variable | `AZURE_CLIENT_ID` | application ID |
   | Variable | `AZURE_SIGNATURE_URL` | account endpoint |
   | Variable | `AZURE_SIGNATURE_COMPTE` | account name |
   | Variable | `AZURE_SIGNATURE_PROFIL` | certificate profile name |
   | Variable (optional) | `SIGNATURE_WINDOWS_EDITEUR` | name expected in the certificate |
   | Variable, **last** | `SIGNATURE_WINDOWS` | `azure` |

Signing goes through `outils/github/signer-windows.ps1` (official
PowerShell module `ArtifactSigning`, pinned version). No manual
approval on the Azure side: the client secret gives the right to sign, to be revoked
at the slightest doubt. Microsoft states that its action does not support Windows ARM
runners: signing the ARM64 version (job on `windows-11-arm`)
could not be tested.

## Verifying an exe yourself

- Windows: right-click › Properties › **Digital Signatures** tab.
- PowerShell: `Get-AuthenticodeSignature .\Veldra-Mesh-…-installateur.exe`
  (Status `Valid`).
- Windows SDK: `signtool verify /pa /v file.exe`.

The Authenticode signature says who published the file for Windows. Veldra Mesh
updates, for their part, stay verified by the `maj-signee.json`
manifest (see [UPDATES.md](UPDATES.md)), signed on Windows
or not.
