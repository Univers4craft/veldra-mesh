#!/bin/sh
# Tells whether the Rust tests must run for this push: prints "oui" (yes) or
# "non" (no). Called by the Forgejo workflows, in the fetched code directory.
#
# "non" in two cases:
#   1. this commit already has a green status for the same job (the same
#      commit moves from a work branch to dev: no need to test it again);
#   2. no file that matters for the tests changed since the previous push
#      (UI, documentation, images…).
# When in doubt (unknown previous commit, silent API…), "oui".
#
# Variables: DEPOT_URL (Forgejo repository URL), JETON (token), AVANT (commit
# before the push, may be empty or 000…), CONTEXTE (e.g. "Tests / linux"),
# CHEMINS (grep -E patterns of the files that matter, optional).
set -u
CHEMINS=${CHEMINS:-'^(crates/|service/|vendor/|Cargo\.(toml|lock)$|rust-toolchain|\.cargo/|\.forgejo/workflows/tests\.yml$|outils/circuit/a-tester\.sh$)'}
SHA=$(git rev-parse HEAD)
oui() { echo "oui"; echo "Tests lancés : $1" >&2; exit 0; }
non() { echo "non"; echo "Tests sautés : $1" >&2; exit 0; }

API=$(printf %s "$DEPOT_URL" | sed 's#^\(https*://[^/]*\)/\(.*\)$#\1/api/v1/repos/\2#; s#\.git$##')
if [ -n "${CONTEXTE:-}" ]; then
  if curl -sf -H "Authorization: token $JETON" "$API/commits/$SHA/statuses?limit=50" \
    | sed 's/},{/}\n{/g' | grep -F "\"context\":\"$CONTEXTE " | grep -q '"status":"success"'; then
    non "le commit $SHA est déjà vert pour « $CONTEXTE »"
  fi
fi

case "${AVANT:-}" in ""|0000000000000000000000000000000000000000)
  # New branch: compare with dev (at worst, we test a bit too much).
  git -c http.extraHeader="Authorization: token $JETON" fetch -q --depth=1 "$DEPOT_URL" refs/heads/dev 2>/dev/null \
    || oui "pas de point de comparaison"
  AVANT=$(git rev-parse FETCH_HEAD) ;;
*)
  git cat-file -e "$AVANT^{commit}" 2>/dev/null \
    || git -c http.extraHeader="Authorization: token $JETON" fetch -q --depth=1 "$DEPOT_URL" "$AVANT" 2>/dev/null \
    || oui "commit précédent $AVANT introuvable" ;;
esac

CHANGES=$(git diff --name-only "$AVANT" "$SHA") || oui "comparaison impossible"
[ -n "$CHANGES" ] || non "aucun fichier changé"
if printf '%s\n' "$CHANGES" | grep -qE "$CHEMINS"; then
  oui "fichiers changés : $(printf '%s\n' "$CHANGES" | grep -E "$CHEMINS" | head -5 | tr '\n' ' ')"
fi
non "rien qui touche les tests Rust ($(printf '%s\n' "$CHANGES" | wc -l) fichiers : interface, docs…)"
