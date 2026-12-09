# Contributing to Veldra Mesh

Thanks for your interest. This page is the short version of the rules; the
design is explained in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) and the
release process in [docs/HOW-WE-WORK.md](docs/HOW-WE-WORK.md).

## Language

- **Code is in English**: names of functions, types, variables, modules and
  files, CSS classes and ids, translation keys, comments, internal log
  messages, tests, commit messages and technical docs.
- **The interface is translated**: every text the user sees goes through the
  i18n files in `app/ui/js/locales` (`en.js` is the reference; `fr.js`,
  `de.js`, `es.js`… follow the same keys). Never write a user-facing sentence
  straight into the HTML or the JS.
- Issues and discussions are welcome in English or French.

The code was written in French at first. Names that are stored on disk or sent
over the network kept their French spelling (see below); the
[glossary](docs/ARCHITECTURE.md#glossary-french--english) maps them to the
English names used in the code.

## Never break installed versions

Veldra Mesh is peer to peer: a new version must keep talking to older ones and
keep reading the data they left on disk. Anything that leaves the process keeps
its exact name and shape:

- signed listings, JSON fields, DHT keys (`veldra:demande:v1`…), `/v1/…`
  routes, mail, the Iroh protocol, the Torznab API, CLI subcommands;
- SQLite tables and columns (change them only with a migration);
- data files (`settings.json`, `shares.json`, keychain entries…) and
  `localStorage` keys.

When you rename a Rust field or enum variant that is serialized, keep the wire
name with `#[serde(rename = "old_name")]` (add `alias` if you introduce a new
wire name). The tests in `crates/veldra-core/tests` and the round-trip tests
next to each format check this.

## Commits: Conventional Commits

Every commit message follows [Conventional Commits](https://www.conventionalcommits.org/en/v1.0.0/):

```
<type>(<optional scope>): <short summary in English, imperative>

<optional body: why, not how>

Closes #123
```

Types: `feat`, `fix`, `perf`, `refactor`, `test`, `docs`, `build`, `ci`,
`chore`, `style`, `revert`. Add `!` after the type (`feat!:`) or a
`BREAKING CHANGE:` footer for a change that breaks compatibility (which needs
a very good reason, see above).

Examples:

```
fix(shares): stop recreating deleted files on startup
feat(torznab): match Roman and Arabic numerals in titles
refactor(catalogue): rename fiche to listing
```

The CI checks the format of every commit message
(`tools/ci/check-commits.sh`; run it locally before pushing).

## Tests and coverage

```sh
cargo test -p veldra-core -p veldrad            # what the CI runs
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all --check
```

- Every fix comes with a test that fails without it.
- Unit tests live next to the code (`#[cfg(test)] mod tests`); tests that use
  several modules or real files go in the crate's `tests/` folder.
- Coverage is measured with [`cargo llvm-cov`](https://github.com/taiki-e/cargo-llvm-cov):

  ```sh
  cargo install cargo-llvm-cov && rustup component add llvm-tools-preview
  cargo llvm-cov -p veldra-core -p veldrad --summary-only
  ```

  The CI fails below the line coverage threshold set in
  `.forgejo/workflows/tests.yml` (`COVERAGE_MIN`). The threshold only goes up.

## Workflow

1. Open (or pick) an issue; one issue per task.
2. Branch from `dev`, keep commits small and focused.
3. Add your line to `CHANGELOG.md` under "Unreleased".
4. Open a pull request against `dev`. Maintainers test it on Linux and on a real
   Windows PC before it joins the weekly release batch
   ([how we work](docs/HOW-WE-WORK.md)).

## Security

Report vulnerabilities privately through
[GitHub security advisories](https://github.com/Veldra-opensource/veldra-mesh/security/advisories/new),
not in a public issue.

## License

By contributing you agree that your work is released under the
[GNU GPL v3](LICENSE).
