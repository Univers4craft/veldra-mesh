#!/bin/sh
# Dit s'il faut lancer les tests Rust pour ce push : écrit « oui » ou « non ».
# Appelé par les workflows Forgejo, dans le dossier du code récupéré.
#
# « non » dans deux cas :
#   1. ce commit a déjà un statut vert pour le même job (le même commit
#      passe d'une branche de chantier à dev : inutile de le retester) ;
#   2. aucun fichier qui compte pour les tests n'a changé depuis le push
#      précédent (interface, documentation, images…).
# Dans le doute (avant inconnu, API muette…), « oui ».
#
# Variables : DEPOT_URL (adresse du dépôt Forgejo), JETON, AVANT (commit
# d'avant le push, peut être vide ou 000…), CONTEXTE (ex. « Tests / linux »),
# CHEMINS (motifs grep -E des fichiers qui comptent, facultatif).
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
  # Nouvelle branche : on compare à dev (au pire, on teste un peu trop).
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
