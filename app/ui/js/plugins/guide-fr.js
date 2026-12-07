/**
 * Guide « Comment créer mon plugin » (français), affiché dans la Boutique
 * et téléchargeable en .txt. Il fait foi pour les créateurs de plugins ;
 * le contrat technique est dans docs/PLUGINS.md.
 */
export const GUIDE_FR = String.raw`COMMENT CRÉER MON PLUGIN POUR VELDRA MESH
Format de plugin : version 1

Ce guide contient tout ce qu'il faut savoir pour créer, essayer et publier
un plugin. Vous pouvez le lire hors du logiciel : rien d'autre n'est
nécessaire qu'un éditeur de texte et un outil pour faire une archive .zip.


=====================================================================
1. UN PLUGIN, C'EST QUOI ?
=====================================================================

Un plugin est une petite page web (HTML, CSS, JavaScript) rangée dans une
archive .zip avec un fichier « manifest.json » qui la décrit. Veldra Mesh
l'affiche dans une zone isolée et lui donne accès à quelques fonctions,
selon les permissions que vous demandez et que l'utilisateur accepte.

Un plugin peut :
  - ajouter une page dans le menu de gauche (par exemple sous
    « Mes partages » et « Téléchargements ») ;
  - ajouter une appli (fenêtre) sur l'Accueil, avec son icône ;
  - changer l'apparence du logiciel (couleurs, arrondis, taille du texte) ;
  - lire le catalogue, ouvrir une fiche ;
  - voir les téléchargements et en proposer un (l'utilisateur confirme
    chaque fois), être prévenu quand un téléchargement se termine ;
  - voir l'état des partages (jamais leur emplacement sur le PC) ;
  - afficher de petits messages ;
  - garder ses propres réglages sur le PC de l'utilisateur ;
  - parler à des sites internet en https (s'il le demande).

Un plugin ne peut JAMAIS :
  - lire ou changer les clés (de partage, de messagerie, de créateur),
    les mots de passe, le trousseau, les clés d'API ;
  - lire, écrire ou lancer des fichiers du PC ;
  - appeler les commandes internes du logiciel ;
  - lire la page de Veldra Mesh, ses préférences ou un autre plugin ;
  - ouvrir des fenêtres, des pop-ups ou changer de page dans le logiciel
    autrement que par « navigate » (voir plus bas).

Avant l'installation, Veldra Mesh montre toujours à l'utilisateur un
avertissement et la liste des permissions demandées. L'utilisateur doit
cocher qu'il a compris avant d'installer.


=====================================================================
2. L'ARCHIVE .ZIP
=====================================================================

Contenu minimal :

  mon-plugin.zip
    manifest.json      (obligatoire, à la racine)
    index.html         (la page, ou celle indiquée par « entry »)

Vous pouvez ajouter d'autres fichiers et des sous-dossiers :

  mon-plugin.zip
    manifest.json
    index.html
    js/app.js
    css/style.css
    img/logo.png

Si vous compressez un dossier entier (clic droit > Compresser), l'archive
contient ce dossier : c'est accepté tant qu'il n'y a qu'UN dossier au
premier niveau et que manifest.json est dedans.

Limites :
  - archive : 8 Mo au plus ;
  - 300 fichiers au plus ;
  - un fichier : 10 Mo au plus une fois décompressé ; tous ensemble 24 Mo ;
  - compression : « stockée » ou « deflate » (celle de tous les outils
    courants). Pas de zip chiffré, pas de zip64 ;
  - noms de fichiers et de dossiers : lettres sans accents, chiffres,
    point, tiret, tiret bas (a-z A-Z 0-9 . _ -) et « / » entre les
    dossiers. Pas d'espace, pas d'accent, pas de « .. ». Les majuscules
    comptent : « App.js » et « app.js » sont deux fichiers différents ;
  - types de fichiers acceptés (d'après l'extension) :
      html htm js mjs css json txt md
      png jpg jpeg webp gif svg
      woff woff2 ttf
      mp3 ogg webm mp4
    Tout autre fichier (exe, sh, dll, wasm, zip…) fait refuser l'archive.


=====================================================================
3. LE FICHIER manifest.json
=====================================================================

Le manifeste est un JSON strict (pas de commentaire, pas de virgule en
trop). Un champ inconnu fait refuser l'archive. 16 Ko au plus.

Exemple complet :

{
  "format": 1,
  "name": "Compteur de partages",
  "version": "1.0.0",
  "description": "Affiche mes téléchargements en cours.",
  "entry": "index.html",
  "permissions": ["menu", "home", "theme", "notify", "storage", "catalogue", "downloads"],
  "menu": { "title": "Compteur", "section": "files", "page": "index.html" },
  "home": { "title": "Compteur", "width": 420, "height": 320, "page": "widget.html" },
  "theme": { "--color-primary": "#e5488f" }
}

Champs :

  format       (obligatoire) toujours 1.
  name         (obligatoire) nom du plugin, 1 à 60 caractères, sans
               espace au début ni à la fin.
  version      (obligatoire) votre numéro de version, 1 à 32 caractères,
               sans espace (ex. 1.0.0). Il doit changer à chaque
               nouvelle publication.
  description  (facultatif) 500 octets au plus.
  entry        (facultatif) page principale, « index.html » par défaut.
               Doit être un fichier .html ou .htm de l'archive.
  permissions  (facultatif) liste des permissions (chapitre 4), sans
               doublon. Liste vide : le plugin ne peut presque rien faire.
  menu         (avec la permission « menu », et seulement avec elle)
      title    nom dans le menu, 1 à 30 caractères ;
      section  rubrique du menu :
                 "discover"  sous Découvrir (après Chaînes suivies),
                 "files"     sous Mes fichiers (après Mes partages et
                             Téléchargements) — par défaut,
                 "community" sous Communauté (après Messages) ;
      page     (facultatif) page affichée, sinon « entry ».
  home         (avec la permission « home », et seulement avec elle)
      title    nom de l'appli sur l'Accueil, 1 à 30 caractères ;
      width    largeur de la fenêtre au départ, 200 à 1200 (défaut 420) ;
      height   hauteur au départ, 120 à 900 (défaut 320) ;
      page     (facultatif) page affichée, sinon « entry ».
  theme        (avec la permission « theme ») couleurs appliquées dès le
               démarrage, voir chapitre 7.

Un plugin sans « menu » ni « home » ne s'affiche nulle part : il peut
seulement changer l'apparence (theme).


=====================================================================
4. LES PERMISSIONS
=====================================================================

  menu       Ajoute une page dans le menu de gauche.
  home       Ajoute une appli sur l'Accueil.
  theme      Change les couleurs, les arrondis et la taille du texte.
  notify     Affiche de petits messages en bas de l'écran.
  storage    Garde ses propres réglages sur ce PC (1 Mo au plus).
  catalogue  Cherche dans le catalogue, lit une fiche, ouvre une fiche.
  downloads  Voit les téléchargements et en propose un nouveau
             (l'utilisateur confirme à chaque fois).
  internet   Peut parler à des sites en https (fetch, images, polices,
             vidéos). Sans elle, aucune connexion n'est possible.
  shares     Voit l'état des partages : nom, état, taille, avancement.
             Jamais leur chemin sur le PC. (Nouvelle : refusée par les
             Veldra Mesh plus anciennes.)

Ne demandez que ce dont vous avez besoin : l'utilisateur voit la liste
avant d'installer. Par défaut, chaque nouvelle version attend l'accord
de l'utilisateur, qui voit ce qui change (version, taille, permissions).
S'il choisit les mises à jour automatiques, seule une version avec les
mêmes permissions (ou moins) s'installe toute seule. Un plugin qui a
« internet » avec « catalogue », « downloads » ou « shares » ne se met JAMAIS à jour
tout seul. Un plugin malveillant peut être retiré de toutes les Veldra.


=====================================================================
5. COMMENT LE PLUGIN EST ISOLÉ (À LIRE AVANT DE CODER)
=====================================================================

Votre page est ouverte dans une iframe avec sandbox="allow-scripts" et
une politique de sécurité (CSP) stricte. Conséquences :

  - Les scripts doivent être dans des fichiers de l'archive :
        <script src="js/app.js"></script>         OK
        <script type="module" src="app.js">       OK
        <script> ... </script> dans la page       BLOQUÉ
        onclick="..." dans le HTML                BLOQUÉ
        eval(), new Function()                    BLOQUÉ
    Utilisez addEventListener dans vos fichiers .js.
  - Les styles en ligne sont permis (<style>, style="...") ainsi que
    les fichiers .css de l'archive.
  - Images, sons, vidéos, polices : depuis l'archive, ou en data: et
    blob:. Depuis internet seulement avec la permission « internet ».
  - Aucune connexion réseau (fetch, XMLHttpRequest, WebSocket) sans la
    permission « internet » ; avec elle, seulement en https.
  - Pas de localStorage, sessionStorage, IndexedDB ni cookies (la page n'a
    pas d'origine). Utilisez « storage » (chapitre 6).
  - Pas d'alert(), confirm(), prompt(), pas de pop-up, pas de
    window.open, pas de formulaire envoyé (submit) : gérez vos boutons en
    JavaScript (event.preventDefault()).
  - Pas d'iframe dans le plugin, pas de Web Worker.
  - Chemins relatifs uniquement : « img/logo.png », pas « /img/logo.png ».
  - Votre page n'hérite pas du style de Veldra Mesh : donnez-lui un fond
    et des couleurs. Le thème clair ou sombre de l'utilisateur est donné
    par « info » et par l'événement « theme ».
  - La page tient toute la place qu'on lui donne (page du menu ou fenêtre
    de l'Accueil) : prévoyez une mise en page souple.
  - 40 appels à Veldra par seconde au plus ; au-delà, l'appel échoue avec
    l'erreur « too_many_calls ».


=====================================================================
6. PARLER À VELDRA MESH
=====================================================================

Le plugin envoie des messages à la page parente et reçoit les réponses.
Copiez ce fichier tel quel dans votre archive (js/veldra.js) et chargez-
le AVANT votre propre script :

----- début de js/veldra.js -----
var Veldra = (function () {
  var next = 1;
  var waiting = {};
  var listeners = {};
  window.addEventListener('message', function (e) {
    if (e.source !== window.parent) return;
    var m = e.data;
    if (!m || m.veldra !== 1) return;
    if (m.event) {
      (listeners[m.event] || []).forEach(function (f) { f(m.data); });
      return;
    }
    var w = waiting[m.id];
    if (!w) return;
    delete waiting[m.id];
    if (m.error) w.reject(new Error(m.error)); else w.resolve(m.result);
  });
  function call(method, params) {
    return new Promise(function (resolve, reject) {
      var id = next++;
      waiting[id] = { resolve: resolve, reject: reject };
      window.parent.postMessage({ veldra: 1, id: id, method: method, params: params || {} }, '*');
    });
  }
  function on(event, fn) {
    (listeners[event] = listeners[event] || []).push(fn);
  }
  return { call: call, on: on };
})();
----- fin de js/veldra.js -----

Chaque appel renvoie une promesse :

    Veldra.call('info').then(function (info) { ... });
    // ou, dans une fonction async :
    const info = await Veldra.call('info');

En cas de refus, la promesse échoue avec une erreur dont le message est :
    permission_missing:<permission>  permission non demandée
    unknown_method                   méthode inconnue
    unknown_view                     page inconnue pour navigate
    storage_full                     plus de 1 Mo de réglages
    bad_magnet                       lien magnet invalide
    refused_by_user                  l'utilisateur a dit non
    too_many_calls                   plus de 40 appels par seconde
    (ou un message d'erreur du logiciel)

MÉTHODES (nom, paramètres, réponse, permission)

  info                       — aucune permission
      Paramètres : aucun.
      Réponse : { id, name, version, place, permissions, locale, theme }
        place  "menu" (page du menu) ou "home" (fenêtre de l'Accueil)
        locale langue de l'utilisateur, ex. "fr-FR"
        theme  "dark" ou "light"

  navigate                   — aucune permission
      Paramètres : { view }   une de : "accueil", "catalogue",
                   "partages", "telechargements", "chat", "messages",
                   "reglages".
      Réponse : null. Ouvre cette page du logiciel.

  toast                      — permission notify
      Paramètres : { text }   200 caractères au plus.
      Affiche « Nom du plugin : texte » en bas de l'écran.

  storage.get                — permission storage
      Paramètres : { key }    Réponse : la valeur, ou null.
  storage.set                — permission storage
      Paramètres : { key, value }  value : tout ce qui se met en JSON
      (texte, nombre, liste, objet). 1 Mo au plus pour tout le plugin.
  storage.remove             — permission storage
      Paramètres : { key }
  storage.keys               — permission storage
      Réponse : la liste des clés.
      (Clés de 100 caractères au plus. Les données restent sur ce PC, ne
      sont envoyées à personne et restent si le plugin est réinstallé.)

  catalogue.search           — permission catalogue
      Paramètres : { query, category, sort, limit, offset }
        query     texte cherché (200 caractères au plus), "" pour tout ;
        category  facultatif : "film", "serie", "musique", "livre",
                  "document", "logiciel", "jeu", "image", "autre" ;
        sort      "recent" (défaut) ou "title" ;
        limit     1 à 50 (défaut 20) ; offset : à partir de quel résultat.
      Réponse : { total, items: [ { id, title, year, category,
                  size_bytes, publisher_name, variant, rating } ] }
        variant  « 1080p · MULTI » ou null ; rating { average, count }
                 (notes de 1 à 5) ou null.
  catalogue.fiche            — permission catalogue
      Paramètres : { id }     Réponse : la fiche complète (titre,
      description, catégorie, taille, lien magnet, informations…).
  catalogue.open             — permission catalogue
      Paramètres : { id }     Ouvre la fiche dans Veldra Mesh.

  downloads.list             — permission downloads
      Réponse : [ { name, state, progress, download_bps, upload_bps,
                    eta_secs } ]
        progress de 0 à 1 ; *_bps en octets par seconde ; eta_secs en
        secondes ou null.
  downloads.add              — permission downloads
      Paramètres : { magnet }  un lien « magnet:?… ».
      Veldra Mesh demande à l'utilisateur s'il veut ce téléchargement.
      Erreur « refused_by_user » s'il refuse.

  shares.list                — permission shares
      Réponse : [ { name, status, total_bytes, progress } ]
        name    nom du dossier ou du fichier partagé (jamais le chemin) ;
        status  "partage", "preparation" ou "erreur" ;
        progress de 0 à 1 (préparation du torrent).

  theme.set                  — permission theme
      Paramètres : { vars }    ex. { "--color-primary": "#22a861" }
      Change l'apparence du logiciel ; gardé pour les prochains
      lancements. Variables et valeurs : chapitre 7. Une valeur refusée
      est ignorée sans erreur.
  theme.reset                — permission theme
      Remet l'apparence d'origine (pour ce que votre plugin a changé).

ÉVÉNEMENTS (reçus avec Veldra.on)

  theme    { theme: "dark" | "light" } quand l'utilisateur change de
           thème :
               Veldra.on('theme', function (d) { ... });
  catalogue.changed   {}   — plugins avec « catalogue »
           De nouvelles fiches sont arrivées (relevé des autres Veldra,
           import d'une source…). Relisez catalogue.search.
  download.finished   { name, size_bytes }   — plugins avec « downloads »
           Un téléchargement vient de se terminer.
  Les événements n'arrivent qu'aux plugins affichés : page du menu
  ouverte au moins une fois, ou appli de l'Accueil ouverte.

INTÉGRATIONS AVEC D'AUTRES LOGICIELS

  Les intégrations (lecteur multimédia, serveur de médias, domotique…)
  se font en plugins, pas dans le code de Veldra Mesh. Trois exemples
  complets et commentés sont dans le dépôt du projet, dossier
  docs/exemples-plugins : nouveautés du catalogue, prévenir à la fin
  d'un téléchargement, relier Veldra Mesh à un serveur Jellyfin.
  Une question, un besoin que l'API ne couvre pas : ouvrez une issue
  avec le modèle « Plugins » (étiquette « plugins ») sur le dépôt.


=====================================================================
7. CHANGER L'APPARENCE (permission theme)
=====================================================================

Variables permises :
  --color-primary         couleur principale (boutons, liens)
  --color-accent          couleur secondaire
  --color-background      fond du logiciel
  --color-surface         fond des cartes et panneaux
  --color-surface-raised  fond des fenêtres et menus
  --color-border          bordures
  --color-text            texte
  --color-text-muted      texte discret
  --radius-sm --radius-md --radius-lg   arrondis
  --font-size-base        taille du texte

Valeurs permises :
  couleurs   #rgb, #rrggbb ou #rrggbbaa (ex. #e5488f, #0e1117cc) ;
  arrondis   0 à 24 px, écrit en px ou rem (ex. 8px, 0.5rem) ;
  texte      12 à 20 px (ex. 16px, 1rem).
Toute autre valeur (nom de couleur, url(), calc()…) est refusée.

Dans le manifeste (« theme ») les couleurs sont posées au démarrage ;
avec theme.set, votre plugin les change à tout moment. Si le plugin
est désinstallé, tout revient comme avant.


=====================================================================
8. EXEMPLE COMPLET
=====================================================================

manifest.json :

{
  "format": 1,
  "name": "Mes téléchargements en grand",
  "version": "1.0.0",
  "description": "Une page qui montre les téléchargements en cours.",
  "permissions": ["menu", "downloads", "notify"],
  "menu": { "title": "En grand", "section": "files" }
}

index.html :

<!doctype html>
<html lang="fr">
<head>
  <meta charset="utf-8">
  <style>
    body { margin: 0; padding: 16px; font-family: system-ui, sans-serif;
           background: #0e1117; color: #eef3f9; }
    body.light { background: #ffffff; color: #111111; }
    li { margin: 6px 0; }
    button { padding: 6px 12px; }
  </style>
</head>
<body>
  <h1>Téléchargements</h1>
  <button id="refresh">Actualiser</button>
  <ul id="list"></ul>
  <script src="js/veldra.js"></script>
  <script src="js/app.js"></script>
</body>
</html>

js/veldra.js : le fichier du chapitre 6, copié tel quel.

js/app.js :

async function show() {
  const list = await Veldra.call('downloads.list');
  const ul = document.getElementById('list');
  ul.textContent = '';
  list.forEach(function (d) {
    const li = document.createElement('li');
    li.textContent = d.name + ' : ' + Math.round(d.progress * 100) + ' %';
    ul.append(li);
  });
  if (!list.length) Veldra.call('toast', { text: 'Rien en cours.' });
}

Veldra.call('info').then(function (info) {
  document.body.classList.toggle('light', info.theme === 'light');
});
Veldra.on('theme', function (d) {
  document.body.classList.toggle('light', d.theme === 'light');
});
document.getElementById('refresh').addEventListener('click', show);
show();
setInterval(show, 3000);

Conseil : affichez toujours du texte avec textContent (jamais innerHTML)
quand il vient du catalogue ou du réseau.


=====================================================================
9. ESSAYER SANS PUBLIER
=====================================================================

  1. Faites votre archive .zip.
  2. Accueil > Boutique > Publier > Plugin > « Choisir l'archive .zip ».
  3. Cliquez « Essayer sans publier ». Le plugin s'installe sur VOTRE PC
     seulement (rien n'est envoyé) : sa page apparaît dans le menu, son
     appli sur l'Accueil.
  4. Après une modification, refaites l'archive et cliquez de nouveau
     « Essayer sans publier » : l'essai précédent est remplacé.
  5. Pour l'enlever : Boutique > onglet Plugins > « Retirer l'essai ».

Si l'archive est refusée, le message dit pourquoi (chapitre 11).


=====================================================================
10. PUBLIER ET METTRE À JOUR
=====================================================================

  1. Boutique > Publier > Plugin.
  2. Choisissez l'archive .zip, une vignette si vous voulez (image PNG,
     JPEG ou WebP de 2 Mo au plus ; sinon une vignette est dessinée avec
     le nom), le nom, la description (texte simple) et jusqu'à 5
     mots-clés séparés par des virgules.
  3. « Publier ». Votre publication est signée avec votre clé : personne
     d'autre ne peut la modifier ni publier sous son nom. Elle passe de
     Veldra en Veldra, sans serveur, tant que des Veldra l'ont.
  4. Nouvelle version : changez « version » dans manifest.json, refaites
     l'archive, puis Publier > Plugin et choisissez « Nouvelle version de
     … » dans la liste « Remplacer ». Les utilisateurs la reçoivent
     toute seule si les permissions n'augmentent pas ; sinon ils voient
     « Mise à jour » et doivent l'accepter.

Limites : 30 publications par auteur dans la Boutique.


=====================================================================
11. MESSAGES D'ERREUR FRÉQUENTS
=====================================================================

  « manifest.json absent de la racine de l'archive »
      Le manifeste n'est pas au premier niveau (ou il y a plusieurs
      dossiers au premier niveau).
  « manifest.json illisible (JSON strict, champs connus seulement) »
      Virgule en trop, commentaire, guillemets simples, ou un champ
      qui n'existe pas (attention aux fautes de frappe).
  « type de fichier refusé dans l'archive »
      Un fichier a une extension non listée au chapitre 2 (souvent
      .map, .exe, .psd…). Retirez-le. (Les fichiers .DS_Store, Thumbs.db,
      desktop.ini et le dossier __MACOSX sont ignorés tout seuls.)
  « nom de fichier refusé »
      Espace, accent ou caractère spécial dans un nom de fichier.
  « manifeste : « menu » et la permission « menu » vont ensemble »
      Même règle pour « home ». Ajoutez les deux, ou retirez les deux.
  « manifeste : « entry » doit être une page .html de l'archive »
      Le fichier indiqué n'existe pas (vérifiez majuscules et dossier).
  « archive trop lourde une fois décompressée » / « trop de fichiers »
      Voir les limites du chapitre 2.
  Page blanche dans Veldra Mesh
      Script en ligne ou onclick bloqué (chapitre 5), chemin commençant
      par « / », ou erreur JavaScript.


=====================================================================
12. RESPONSABILITÉ ET BONNES PRATIQUES
=====================================================================

  - Vous êtes responsable de ce que vous publiez. Les utilisateurs sont
    responsables de ce qu'ils installent ; ils peuvent masquer un
    plugin ou tous les articles d'un auteur.
  - Ne collectez pas de données sur les utilisateurs et ne les envoyez
    nulle part sans le dire clairement dans la description.
  - Expliquez dans la description pourquoi chaque permission est
    demandée.
  - Gardez le plugin léger : il tourne en même temps que le reste.
`;
