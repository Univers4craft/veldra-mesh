#!/usr/bin/env bash
# Remet le Forgejo de travail à jour après une fusion sur GitHub :
#   1. main de GitHub -> main du Forgejo ;
#   2. dev est reconstruite sur ce main : les commits déjà publiés (jusqu'au
#      dernier tag publie/AAAA-MM-JJ) sont retirés, les suivants rejoués.
# Sans tag publie/* en attente, dev est simplement rebasée sur main.
# En cas de conflit, rien n'est poussé : le script le dit et s'arrête.
#
#   outils/circuit/synchro-main.sh
#
# Remotes : REMOTE_FORGEJO (défaut forgejo), REMOTE_GITHUB (défaut origin).
set -euo pipefail
[ -f "$HOME/.config/veldra-circuit/env" ] && . "$HOME/.config/veldra-circuit/env"
: "${REMOTE_FORGEJO:=forgejo}"
: "${REMOTE_GITHUB:=origin}"

git fetch -q "$REMOTE_GITHUB" main
git fetch -q --tags --force "$REMOTE_FORGEJO" dev
MAIN=$(git rev-parse "$REMOTE_GITHUB/main")
DEV=$(git rev-parse "$REMOTE_FORGEJO/dev")
git push -q "$REMOTE_FORGEJO" "$MAIN:refs/heads/main"
echo "main du Forgejo = main de GitHub (${MAIN:0:9})"

if git merge-base --is-ancestor "$MAIN" "$DEV"; then
  echo "dev contient déjà main : rien à rejouer."
  exit 0
fi

# Dernier lot publié encore contenu dans dev (tag le plus récent).
BASE=""
for t in $(git tag -l 'publie/*' --sort=-creatordate); do
  if git merge-base --is-ancestor "$t" "$DEV"; then BASE=$t; break; fi
done
# Le lot doit être fusionné sur GitHub (PR de la branche semaine/AAAA-MM-JJ).
if [ -n "$BASE" ] && ! git merge-base --is-ancestor "$BASE" "$MAIN"; then
  ETAT=$(gh pr view "${GITHUB_FOURCHE:-Univers4craft}:semaine/${BASE#publie/}" \
    --repo "${GITHUB_DEPOT:-Veldra-opensource/veldra-mesh}" --json state -q .state 2>/dev/null || echo INCONNU)
  if [ "$ETAT" != "MERGED" ]; then
    echo "Le lot $BASE n'est pas fusionné sur GitHub (PR : $ETAT) : dev est rebasée telle quelle sur main."
    BASE=""
  fi
fi

TMP=$(mktemp -d)
trap 'git worktree remove --force "$TMP" >/dev/null 2>&1 || true; rm -rf "$TMP"' EXIT
git worktree add -q --detach "$TMP" "$DEV"
(
  cd "$TMP"
  if [ -n "$BASE" ]; then
    echo "Rejoue sur main les commits de dev après $BASE : $(git rev-list --count "$BASE..$DEV")"
    git rebase -q --onto "$MAIN" "$BASE"
  else
    echo "Rebase de dev sur main"
    git rebase -q "$MAIN"
  fi
) || {
  (cd "$TMP" && git rebase --abort >/dev/null 2>&1) || true
  echo "CONFLIT : dev n'a pas été modifiée. À résoudre à la main (git rebase sur $REMOTE_GITHUB/main)." >&2
  exit 1
}
NOUVEAU=$(git -C "$TMP" rev-parse HEAD)
git push -q "$REMOTE_FORGEJO" "+$NOUVEAU:refs/heads/dev" --force-with-lease="dev:$DEV"
echo "dev reconstruite sur main : ${NOUVEAU:0:9} (tests et vérification relancés sur Forgejo)"
