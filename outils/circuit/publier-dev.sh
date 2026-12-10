#!/usr/bin/env bash
# Publishes the work Forgejo's dev branch to GitHub as ONE single PR, only
# when everything is green on Forgejo (Linux + Windows tests, the checks and
# the visual test on the Windows test machine) for dev's latest commit.
#
#   outils/circuit/publier-dev.sh            # check, then push and open the PR
#   outils/circuit/publier-dev.sh --controle # check only
#
# Publishes NO release: damien merges the PR, and a release (v* tag) is only
# made with his approval. See docs/HOW-WE-WORK.md.
#
# Settings (~/.config/veldra-circuit/env file, or environment variables):
#   FORGEJO_URL        work Forgejo URL
#   FORGEJO_DEPOT      owner/repository on that Forgejo
#   FORGEJO_JETON      Forgejo API token (repository read), or
#   FORGEJO_JETON_FICHIER + FORGEJO_JETON_CLE: "key: value" file holding it
#   GITHUB_DEPOT       default Veldra-opensource/veldra-mesh
#   GITHUB_FOURCHE     default Univers4craft (branch pushed to that fork)
#   REMOTE_FORGEJO     default forgejo; REMOTE_GITHUB default origin; REMOTE_FOURCHE default fourche
set -euo pipefail

[ -f "$HOME/.config/veldra-circuit/env" ] && . "$HOME/.config/veldra-circuit/env"
: "${FORGEJO_URL:?FORGEJO_URL manquant (voir en tête du script)}"
: "${FORGEJO_DEPOT:?FORGEJO_DEPOT manquant}"
: "${GITHUB_DEPOT:=Veldra-opensource/veldra-mesh}"
: "${GITHUB_FOURCHE:=Univers4craft}"
: "${REMOTE_FORGEJO:=forgejo}"
: "${REMOTE_GITHUB:=origin}"
: "${REMOTE_FOURCHE:=fourche}"
if [ -z "${FORGEJO_JETON:-}" ] && [ -n "${FORGEJO_JETON_FICHIER:-}" ]; then
  FORGEJO_JETON=$(grep -i "^${FORGEJO_JETON_CLE:-jeton}[[:space:]]*[:=]" "$FORGEJO_JETON_FICHIER" | head -1 | sed 's/^[^:=]*[:=][[:space:]]*//')
fi
: "${FORGEJO_JETON:?jeton Forgejo introuvable}"

CONTROLE_SEUL=0; [ "${1:-}" = "--controle" ] && CONTROLE_SEUL=1

api() { curl -fsS -H "Authorization: token $FORGEJO_JETON" "$FORGEJO_URL/api/v1/repos/$FORGEJO_DEPOT/$1"; }

git fetch -q "$REMOTE_FORGEJO" dev
git fetch -q "$REMOTE_GITHUB" main
SHA=$(git rev-parse "$REMOTE_FORGEJO/dev")
COURT=${SHA:0:9}
echo "dev sur Forgejo : $COURT — $(git log -1 --format=%s "$SHA")"

# 1. dev contains all of GitHub's main (otherwise: outils/circuit/synchro-main.sh).
if ! git merge-base --is-ancestor "$REMOTE_GITHUB/main" "$SHA"; then
  echo "ÉCHEC : dev ne contient pas le dernier main de GitHub. Lancer d'abord outils/circuit/synchro-main.sh." >&2
  exit 1
fi
NB=$(git rev-list --count "$REMOTE_GITHUB/main..$SHA")
[ "$NB" -gt 0 ] || { echo "Rien à publier : dev = main de GitHub."; exit 0; }

# 2. Everything is green on Forgejo for this commit: tests (commit statuses)
# and the check (run on demand, it sets no status: we read its runs).
# Still running = not publishable yet, without restarting it.
{ api "commits/$SHA/status"; echo; api "actions/runs?limit=50"; } | SHA="$SHA" python3 -c '
import json, os, sys
statut, runs = [json.loads(l) for l in sys.stdin.read().split("\n") if l.strip()][:2]
sha = os.environ["SHA"]
etats = {}
# Forgejo context: "<workflow> / <job> (<event>)", the latest per context.
for s in statut.get("statuses") or []:
    etats.setdefault(s["context"].rsplit(" (", 1)[0], s["status"])
def run_state(workflow):
    found = [r["status"] for r in runs.get("workflow_runs") or []
             if r.get("workflow_id") == workflow and r.get("commit_sha") == sha]
    return ("success" if "success" in found else
            "running" if any(v in ("running", "waiting", "blocked") for v in found) else
            found[0] if found else "absent")
etats["Vérification"] = run_state("verification.yml")
# Visual test of the interface: required before the PR (docs/HOW-WE-WORK.md).
etats["Test visuel"] = run_state("visual.yml")
ok = True
for cle, nom in [("Tests / linux", "tests Linux"), ("Tests / windows", "tests Windows"),
                 ("Vérification", "vérification Windows"), ("Test visuel", "test visuel")]:
    etat = etats.get(cle, "absent")
    print(f"  {nom:32} {etat}")
    ok = ok and etat == "success"
sys.exit(0 if ok else 1)
' > /tmp/veldra-circuit-etat.$$ || {
  cat /tmp/veldra-circuit-etat.$$
  # Neither check starts on its own for dev (the verification stops the test
  # machine's permanent Veldra Mesh for a few minutes; the visual test only
  # runs on its own when the interface changes): start the missing one here.
  # One at a time: the test machine runs one heavy job at once.
  lancer() {
    curl -fsS -X POST -H "Authorization: token $FORGEJO_JETON" -H 'Content-Type: application/json' \
      -d '{"ref":"dev"}' "$FORGEJO_URL/api/v1/repos/$FORGEJO_DEPOT/actions/workflows/$1/dispatches" >/dev/null
  }
  if grep -qE "vérification Windows +(absent|failure|cancelled)" /tmp/veldra-circuit-etat.$$; then
    lancer verification.yml && echo "Vérification lancée pour $COURT : relancer ce script quand elle est finie (~20 min)."
  elif grep -qE "test visuel +(absent|cancelled)" /tmp/veldra-circuit-etat.$$; then
    lancer visual.yml && echo "Test visuel lancé pour $COURT : relancer ce script quand il est fini (~30 min)."
  fi
  rm -f /tmp/veldra-circuit-etat.$$
  echo "Pas encore publiable : tout n'est pas vert sur Forgejo pour $COURT ($FORGEJO_URL/$FORGEJO_DEPOT/actions)." >&2
  exit 1
}
cat /tmp/veldra-circuit-etat.$$; rm -f /tmp/veldra-circuit-etat.$$

echo "Tout est vert. $NB commit(s) à publier :"
git log --format='  - %s' "$REMOTE_GITHUB/main..$SHA"
[ "$CONTROLE_SEUL" = 1 ] && exit 0

# 3. A dated branch on the fork, a PR on GitHub, a tag on Forgejo.
JOUR=$(date +%Y-%m-%d)
# One branch per PR: if today's branch already had a PR that is no longer
# open (merged or closed), take the next suffix (semaine/YYYY-MM-DD-2, -3…)
# instead of editing that old PR.
LOT=$JOUR
n=1
while :; do
  ETAT=$(gh pr view "$GITHUB_FOURCHE:semaine/$LOT" --repo "$GITHUB_DEPOT" --json state -q .state 2>/dev/null || true)
  [ -z "$ETAT" ] || [ "$ETAT" = "OPEN" ] && break
  n=$((n + 1)); LOT="$JOUR-$n"
done
BRANCHE="semaine/$LOT"
git push -q "$REMOTE_FOURCHE" "$SHA:refs/heads/$BRANCHE" --force-with-lease="$BRANCHE"
git tag -f "publie/$LOT" "$SHA" >/dev/null
git push -q -f "$REMOTE_FORGEJO" "refs/tags/publie/$LOT"

CORPS=$(mktemp)
{
  echo "Lot de la semaine, testé sur le Forgejo de travail avant GitHub (docs/HOW-WE-WORK.md) :"
  echo "tests Linux et Windows verts, vérifications et test visuel sur la machine de test Windows verts pour \`$COURT\`."
  echo
  echo "## Contenu"
  git log --reverse --format='- %s' "$REMOTE_GITHUB/main..$SHA"
  ISSUES=$(git log --format=%B "$REMOTE_GITHUB/main..$SHA" | grep -oiE '(closes|fixes|ferme|corrige) #[0-9]+' | grep -oE '#[0-9]+' | sort -u || true)
  if [ -n "$ISSUES" ]; then
    echo
    echo "## Issues"
    for i in $ISSUES; do echo "Closes $i"; done
  fi
  echo
  echo "## Avant de publier une version"
  echo "Partie manuelle de la liste « à vérifier avant de publier » (docs/HOW-WE-WORK.md) faite sur la machine de test Windows."
  echo "Aucune version n'est publiée sans l'accord de damien."
} > "$CORPS"

if [ "$(gh pr view "$GITHUB_FOURCHE:$BRANCHE" --repo "$GITHUB_DEPOT" --json state -q .state 2>/dev/null)" = "OPEN" ]; then
  echo "PR déjà ouverte pour $BRANCHE : mise à jour poussée."
  gh pr edit "$GITHUB_FOURCHE:$BRANCHE" --repo "$GITHUB_DEPOT" --body-file "$CORPS" >/dev/null
  gh pr view "$GITHUB_FOURCHE:$BRANCHE" --repo "$GITHUB_DEPOT" --json url -q .url
else
  gh pr create --repo "$GITHUB_DEPOT" --base main --head "$GITHUB_FOURCHE:$BRANCHE" \
    --title "Semaine du $JOUR" --body-file "$CORPS"
fi
rm -f "$CORPS"
echo "Après la fusion sur GitHub : outils/circuit/synchro-main.sh"
