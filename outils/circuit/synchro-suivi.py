#!/usr/bin/env python3
"""Mirrors GitHub tracking into the work Forgejo.

What is copied: labels, milestones, issues (open and closed, with their state
and labels), and a "Feuille de route" wiki page in four columns (Idées /
Prévu / En cours / Fait, i.e. Ideas / Planned / In progress / Done) with the
merged PR history. GitHub stays the reference: this script only copies.

An issue's status comes from its GitHub labels (idée, prévu, en cours, fait).
A closed issue is "Fait". An open issue without a status is "Prévu".
SUIVI_EN_COURS ("186 188") or an optional ~/.config/veldra-circuit/suivi.json
({"en_cours": [186, 188]}) forces "En cours" for work whose label could not
be set on GitHub.

Run every 30 minutes by .forgejo/workflows/suivi.yml (variables FORGEJO_URL,
FORGEJO_DEPOT, FORGEJO_JETON). By hand, it reads ~/.config/veldra-circuit/env
(FORGEJO_JETON_FICHIER + FORGEJO_JETON_CLE). GitHub (public repository,
GITHUB_DEPOT, default Veldra-opensource/veldra-mesh) is read anonymously;
SUIVI_GITHUB_JETON is optional (not GITHUB_TOKEN: under Forgejo Actions that
is the Forgejo token).

Usage: synchro-suivi.py [--essai]   (--essai = dry run)
"""
import base64
import json
import os
import re
import sys
import urllib.error
import urllib.parse
import urllib.request

CONF = os.path.expanduser("~/.config/veldra-circuit")
MARQUE = "<!-- github:{} -->"
STATUTS = [("idée", "Idées"), ("prévu", "Prévu"), ("en cours", "En cours"), ("fait", "Fait")]
ESSAI = "--essai" in sys.argv


def lire_env():
    env = {k: v for k, v in os.environ.items() if k.startswith("FORGEJO_")}
    if "FORGEJO_JETON" in env:
        return env
    with open(os.path.join(CONF, "env"), encoding="utf-8") as f:
        for ligne in f:
            ligne = ligne.strip()
            if ligne and not ligne.startswith("#") and "=" in ligne:
                k, v = ligne.split("=", 1)
                env[k.strip()] = v.strip().strip('"')
    return env


ENV = lire_env()
BASE = ENV["FORGEJO_URL"].rstrip("/")
DEPOT = ENV["FORGEJO_DEPOT"]
GITHUB = os.environ.get("GITHUB_DEPOT", "Veldra-opensource/veldra-mesh")


def lire_jeton():
    if ENV.get("FORGEJO_JETON"):
        return ENV["FORGEJO_JETON"]
    chemin = os.path.expanduser(ENV["FORGEJO_JETON_FICHIER"])
    if not os.path.isabs(chemin):
        chemin = os.path.join(os.path.dirname(os.path.realpath(__file__)), "..", "..", "..", "..", chemin)
    with open(chemin, encoding="utf-8") as f:
        for ligne in f:
            if ENV["FORGEJO_JETON_CLE"].lower() in ligne.lower():
                return re.sub(r".*[:=] *", "", ligne.strip())
    raise SystemExit("jeton Forgejo introuvable")


JETON = lire_jeton()


def fj(methode, chemin, donnees=None):
    url = f"{BASE}/api/v1{chemin}"
    if ESSAI and methode != "GET":
        print(f"[essai] {methode} {chemin}")
        return {}
    corps = json.dumps(donnees).encode() if donnees is not None else None
    req = urllib.request.Request(url, data=corps, method=methode, headers={
        "Authorization": f"token {JETON}", "Content-Type": "application/json"})
    try:
        with urllib.request.urlopen(req, timeout=30) as r:
            texte = r.read()
            return json.loads(texte) if texte else {}
    except urllib.error.HTTPError as e:
        if e.code == 404 and methode == "GET":
            return None
        raise SystemExit(f"Forgejo {methode} {chemin} : {e.code} {e.read()[:300]!r}")


def fj_tout(chemin):
    page, tout = 1, []
    sep = "&" if "?" in chemin else "?"
    while True:
        lot = fj("GET", f"{chemin}{sep}limit=50&page={page}") or []
        tout += lot
        if len(lot) < 50:
            return tout
        page += 1


def gh(chemin):
    """Reads every page of a GitHub API list."""
    tout, url = [], f"https://api.github.com/{chemin}"
    entetes = {"Accept": "application/vnd.github+json", "User-Agent": "veldra-synchro-suivi"}
    if os.environ.get("SUIVI_GITHUB_JETON"):
        entetes["Authorization"] = f"Bearer {os.environ["SUIVI_GITHUB_JETON"]}"
    while url:
        with urllib.request.urlopen(urllib.request.Request(url, headers=entetes), timeout=30) as r:
            tout += json.loads(r.read())
            suivant = re.search(r'<([^>]+)>; rel="next"', r.headers.get("Link") or "")
            url = suivant.group(1) if suivant else None
    return tout


def synchro_etiquettes():
    locales = {e["name"]: e for e in fj_tout(f"/repos/{DEPOT}/labels")}
    for e in gh(f"repos/{GITHUB}/labels?per_page=100"):
        voulu = {"name": e["name"], "color": "#" + e["color"], "description": e.get("description") or ""}
        loc = locales.get(e["name"])
        if not loc:
            locales[e["name"]] = fj("POST", f"/repos/{DEPOT}/labels", voulu) or {"id": None, **voulu}
            print(f"étiquette créée : {e['name']}")
        elif loc["color"].lstrip("#").lower() != e["color"].lower() or (loc.get("description") or "") != voulu["description"]:
            fj("PATCH", f"/repos/{DEPOT}/labels/{loc['id']}", voulu)
    return {n: e.get("id") for n, e in locales.items()}


def synchro_jalons():
    locaux = {m["title"]: m for m in fj_tout(f"/repos/{DEPOT}/milestones?state=all")}
    for m in gh(f"repos/{GITHUB}/milestones?state=all&per_page=100"):
        voulu = {"title": m["title"], "description": m.get("description") or "", "state": m["state"],
                 "due_on": m.get("due_on")}
        loc = locaux.get(m["title"])
        if not loc:
            locaux[m["title"]] = fj("POST", f"/repos/{DEPOT}/milestones", voulu) or {"id": None}
            print(f"jalon créé : {m['title']}")
        elif loc.get("state") != m["state"] or (loc.get("description") or "") != voulu["description"]:
            fj("PATCH", f"/repos/{DEPOT}/milestones/{loc['id']}", voulu)
    return {t: m.get("id") for t, m in locaux.items()}


def statut(issue, forces):
    if issue["state"] == "closed":
        return "Fait"
    noms = {l["name"] for l in issue["labels"]}
    if issue["number"] in forces:
        return "En cours"
    for etiquette, colonne in reversed(STATUTS):
        if etiquette in noms:
            return colonne
    return "Prévu"


def synchro_issues(etiquettes, jalons, forces):
    locales = {}
    for i in fj_tout(f"/repos/{DEPOT}/issues?state=all&type=issues"):
        # Marker set by this script, alone at the very end of the body.
        m = re.search(r"<!-- github:(\d+) -->\s*$", i.get("body") or "")
        if m:
            locales[int(m.group(1))] = i
    resultat = []
    for i in sorted(gh(f"repos/{GITHUB}/issues?state=all&per_page=100"), key=lambda x: x["number"]):
        if "pull_request" in i:
            continue
        num = i["number"]
        titre = f"[GH#{num}] {i['title']}"
        # The body comes from GitHub (anyone can open an issue): neutralise
        # any fake marker it might contain.
        texte_github = (i.get("body") or "").replace("<!-- github:", "&lt;!-- github:")
        corps = (f"Issue GitHub : {i['html_url']} (recopiée automatiquement, "
                 f"à modifier sur GitHub)\n\n---\n\n{texte_github}\n\n{MARQUE.format(num)}")
        ids = sorted(etiquettes[l["name"]] for l in i["labels"] if etiquettes.get(l["name"]))
        jalon = jalons.get(i["milestone"]["title"]) if i.get("milestone") else None
        loc = locales.get(num)
        if not loc:
            loc = fj("POST", f"/repos/{DEPOT}/issues",
                     {"title": titre, "body": corps, "labels": ids, "milestone": jalon}) or {}
            print(f"issue recopiée : #{num} {i['title']}")
            if loc and i["state"] == "closed":
                fj("PATCH", f"/repos/{DEPOT}/issues/{loc['number']}", {"state": "closed"})
        else:
            maj = {}
            if loc["title"] != titre:
                maj["title"] = titre
            if (loc.get("body") or "") != corps:
                maj["body"] = corps
            if loc["state"] != i["state"]:
                maj["state"] = i["state"]
            if (loc.get("milestone") or {}).get("id") != jalon:
                maj["milestone"] = jalon or 0
            if maj:
                fj("PATCH", f"/repos/{DEPOT}/issues/{loc['number']}", maj)
                print(f"issue mise à jour : #{num} ({', '.join(maj)})")
            if sorted(l["id"] for l in loc.get("labels") or []) != ids:
                fj("PUT", f"/repos/{DEPOT}/issues/{loc['number']}/labels", {"labels": ids})
        resultat.append((i, loc.get("number"), statut(i, forces)))
    return resultat


def page_feuille_de_route(issues, prs):
    lignes = ["# Feuille de route", "",
              "Recopiée automatiquement depuis GitHub (outils/circuit/synchro-suivi.py). "
              "Pour changer quelque chose, modifier l'issue sur GitHub.", ""]
    for _, colonne in STATUTS:
        lot = [x for x in issues if x[2] == colonne]
        if colonne == "Fait":
            lot = sorted(lot, key=lambda x: x[0].get("closed_at") or "", reverse=True)[:40]
        lignes += [f"## {colonne} ({len([x for x in issues if x[2] == colonne])})", ""]
        if not lot:
            lignes += ["_Rien pour l'instant._", ""]
            continue
        for i, local, _ in lot:
            noms = ", ".join(l["name"] for l in i["labels"]
                             if l["name"] not in ("idée", "prévu", "en cours", "fait", "feuille de route"))
            lien_local = f"[#{local}](../issues/{local})" if local else ""
            lignes.append(f"- {lien_local} {i['title']} · [GitHub #{i['number']}]({i['html_url']})"
                          + (f" · _{noms}_" if noms else ""))
        lignes.append("")
    lignes += ["## Dernières PR fusionnées sur GitHub", ""]
    for p in prs[:40]:
        lignes.append(f"- {p['mergedAt'][:10]} · [#{p['number']}]({p['url']}) {p['title']}")
    return "\n".join(lignes) + "\n"


def ecrire_wiki(titre, contenu):
    b64 = base64.b64encode(contenu.encode()).decode()
    nom = urllib.parse.quote(titre.replace(" ", "-"))
    actuelle = fj("GET", f"/repos/{DEPOT}/wiki/page/{nom}")
    if actuelle is None:
        fj("POST", f"/repos/{DEPOT}/wiki/new",
           {"title": titre, "content_base64": b64, "message": "Feuille de route (synchro GitHub)"})
        print(f"page de wiki créée : {titre}")
    elif base64.b64decode(actuelle.get("content_base64") or "").decode() != contenu:
        fj("PATCH", f"/repos/{DEPOT}/wiki/page/{nom}",
           {"title": titre, "content_base64": b64, "message": "Feuille de route (synchro GitHub)"})
        print(f"page de wiki mise à jour : {titre}")


def main():
    forces = {int(n) for n in os.environ.get("SUIVI_EN_COURS", "").split()}
    chemin = os.path.join(CONF, "suivi.json")
    if os.path.exists(chemin):
        with open(chemin, encoding="utf-8") as f:
            forces |= set(json.load(f).get("en_cours", []))
    etiquettes = synchro_etiquettes()
    jalons = synchro_jalons()
    issues = synchro_issues(etiquettes, jalons, forces)
    with urllib.request.urlopen(urllib.request.Request(
            f"https://api.github.com/repos/{GITHUB}/pulls?state=closed&sort=updated&direction=desc&per_page=100",
            headers={"User-Agent": "veldra-synchro-suivi"}), timeout=30) as r:
        prs = [{"number": p["number"], "title": p["title"], "url": p["html_url"], "mergedAt": p["merged_at"]}
               for p in json.loads(r.read()) if p.get("merged_at")]
    prs.sort(key=lambda p: p["mergedAt"], reverse=True)
    contenu = page_feuille_de_route(issues, prs)
    ecrire_wiki("Feuille de route", contenu)
    ecrire_wiki("Home", "# Veldra Mesh : dépôt de travail\n\n"
                "- [Feuille de route](Feuille-de-route) : idées, prévu, en cours, fait (recopiée de GitHub)\n"
                "- Organisation : docs/ORGANISATION.md dans le code\n")
    print(f"Synchro terminée : {len(issues)} issues, {len(prs)} PR fusionnées.")


if __name__ == "__main__":
    main()
