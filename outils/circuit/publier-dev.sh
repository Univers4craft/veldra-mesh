#!/usr/bin/env bash
# Publie la branche dev du Forgejo de travail sur GitHub, en UNE seule PR,
# seulement si tout est vert sur Forgejo (tests Linux + Windows et
# vérification sur la machine de test Windows) pour le dernier commit de dev.
#
#   outils/circuit/publier-dev.sh            # contrôle, puis pousse et ouvre la PR
#   outils/circuit/publier-dev.sh --controle # contrôle seulement
#
# Ne publie AUCUNE version : la PR est fusionnée par damien, et une version
# (tag v*) n'est faite qu'avec son accord. Voir docs/ORGANISATION.md.
#
# Réglages (fichier ~/.config/veldra-circuit/env, ou variables d'environnement) :
#   FORGEJO_URL        adresse du Forgejo de travail
#   FORGEJO_DEPOT      propriétaire/dépôt sur ce Forgejo
#   FORGEJO_JETON      jeton d'API Forgejo (lecture du dépôt), ou
#   FORGEJO_JETON_FICHIER + FORGEJO_JETON_CLE : fichier « cle: valeur » qui le contient
#   GITHUB_DEPOT       défaut Veldra-opensource/veldra-mesh
#   GITHUB_FOURCHE     défaut Univers4craft (branche poussée sur cette fourche)
#   REMOTE_FORGEJO     défaut forgejo ; REMOTE_GITHUB défaut origin ; REMOTE_FOURCHE défaut fourche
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

# 1. dev contient tout main de GitHub (sinon : outils/circuit/synchro-main.sh).
if ! git merge-base --is-ancestor "$REMOTE_GITHUB/main" "$SHA"; then
  echo "ÉCHEC : dev ne contient pas le dernier main de GitHub. Lancer d'abord outils/circuit/synchro-main.sh." >&2
  exit 1
fi
NB=$(git rev-list --count "$REMOTE_GITHUB/main..$SHA")
[ "$NB" -gt 0 ] || { echo "Rien à publier : dev = main de GitHub."; exit 0; }

# 2. Tout est vert sur Forgejo pour ce commit : tests (statuts du commit) et
# vérification (lancée à la demande, elle ne pose pas de statut : on lit ses
# exécutions). En cours = pas encore publiable, sans relancer.
{ api "commits/$SHA/status"; echo; api "actions/runs?limit=50"; } | SHA="$SHA" python3 -c '
import json, os, sys
statut, runs = [json.loads(l) for l in sys.stdin.read().split("\n") if l.strip()][:2]
sha = os.environ["SHA"]
etats = {}
# Contexte Forgejo : « <workflow> / <job> (<événement>) », le plus récent par contexte.
for s in statut.get("statuses") or []:
    etats.setdefault(s["context"].rsplit(" (", 1)[0], s["status"])
verif = [r["status"] for r in runs.get("workflow_runs") or []
         if r.get("workflow_id") == "verification.yml" and r.get("commit_sha") == sha]
etats["Vérification"] = ("success" if "success" in verif else
                         "running" if any(v in ("running", "waiting", "blocked") for v in verif) else
                         verif[0] if verif else "absent")
ok = True
for cle, nom in [("Tests / linux", "tests Linux"), ("Tests / windows", "tests Windows"),
                 ("Vérification", "vérification Windows")]:
    etat = etats.get(cle, "absent")
    print(f"  {nom:32} {etat}")
    ok = ok and etat == "success"
sys.exit(0 if ok else 1)
' > /tmp/veldra-circuit-etat.$$ || {
  cat /tmp/veldra-circuit-etat.$$
  if grep -qE "vérification Windows +(absent|failure|cancelled)" /tmp/veldra-circuit-etat.$$; then
    # La vérification ne se lance pas seule (elle arrête quelques minutes le
    # Veldra Mesh permanent de la machine de test Windows) : on la lance ici.
    curl -fsS -X POST -H "Authorization: token $FORGEJO_JETON" -H 'Content-Type: application/json' \
      -d '{"ref":"dev"}' "$FORGEJO_URL/api/v1/repos/$FORGEJO_DEPOT/actions/workflows/verification.yml/dispatches" >/dev/null \
      && echo "Vérification lancée pour $COURT : relancer ce script quand elle est finie (~20 min)."
  fi
  rm -f /tmp/veldra-circuit-etat.$$
  echo "Pas encore publiable : tout n'est pas vert sur Forgejo pour $COURT ($FORGEJO_URL/$FORGEJO_DEPOT/actions)." >&2
  exit 1
}
cat /tmp/veldra-circuit-etat.$$; rm -f /tmp/veldra-circuit-etat.$$

echo "Tout est vert. $NB commit(s) à publier :"
git log --format='  - %s' "$REMOTE_GITHUB/main..$SHA"
[ "$CONTROLE_SEUL" = 1 ] && exit 0

# 3. Une branche datée sur la fourche, une PR sur GitHub, un tag sur Forgejo.
JOUR=$(date +%Y-%m-%d)
BRANCHE="semaine/$JOUR"
git push -q "$REMOTE_FOURCHE" "$SHA:refs/heads/$BRANCHE" --force-with-lease="$BRANCHE"
git tag -f "publie/$JOUR" "$SHA" >/dev/null
git push -q -f "$REMOTE_FORGEJO" "refs/tags/publie/$JOUR"

CORPS=$(mktemp)
{
  echo "Lot de la semaine, testé sur le Forgejo de travail avant GitHub (docs/ORGANISATION.md) :"
  echo "tests Linux et Windows verts, vérifications sur la machine de test Windows vertes pour \`$COURT\`."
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
  echo "Partie manuelle de la liste « à vérifier avant de publier » (docs/ORGANISATION.md) faite sur la machine de test Windows."
  echo "Aucune version n'est publiée sans l'accord de damien."
} > "$CORPS"

if gh pr view "$GITHUB_FOURCHE:$BRANCHE" --repo "$GITHUB_DEPOT" >/dev/null 2>&1; then
  echo "PR déjà ouverte pour $BRANCHE : mise à jour poussée."
  gh pr edit "$GITHUB_FOURCHE:$BRANCHE" --repo "$GITHUB_DEPOT" --body-file "$CORPS" >/dev/null
  gh pr view "$GITHUB_FOURCHE:$BRANCHE" --repo "$GITHUB_DEPOT" --json url -q .url
else
  gh pr create --repo "$GITHUB_DEPOT" --base main --head "$GITHUB_FOURCHE:$BRANCHE" \
    --title "Semaine du $JOUR" --body-file "$CORPS"
fi
rm -f "$CORPS"
echo "Après la fusion sur GitHub : outils/circuit/synchro-main.sh"
