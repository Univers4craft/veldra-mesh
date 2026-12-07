/**
 * "How to make my plugin" guide (English), shown in the Boutique and
 * downloadable as .txt. Same content as guide-fr.js.
 */
export const GUIDE_EN = String.raw`HOW TO MAKE A PLUGIN FOR VELDRA MESH
Plugin format: version 1

This guide holds everything you need to make, try and publish a plugin.
You can read it outside the app: all you need is a text editor and a
tool that makes .zip archives.


=====================================================================
1. WHAT IS A PLUGIN?
=====================================================================

A plugin is a small web page (HTML, CSS, JavaScript) packed in a .zip
archive with a "manifest.json" file that describes it. Veldra Mesh shows
it in an isolated area and gives it a few functions, according to the
permissions you ask for and the user accepts.

A plugin can:
  - add a page to the left menu (for example under "My shares" and
    "Downloads");
  - add an app (window) to the Home desktop, with its icon;
  - change the look of the app (colours, corner radius, text size);
  - read the catalogue and open a listing;
  - see downloads and suggest a new one (the user confirms each time);
  - show small notices;
  - keep its own settings on the user's PC;
  - talk to https websites (if it asks for it).

A plugin can NEVER:
  - read or change keys (sharing, messaging, creator key), passwords,
    the system keyring or API keys;
  - read, write or launch files on the PC;
  - call the app's internal commands;
  - read the Veldra Mesh page, its preferences, or another plugin;
  - open windows or pop-ups, or change page in the app other than with
    "navigate" (see below).

Before installing, Veldra Mesh always shows the user a warning and the
list of requested permissions. The user must tick that they understand.


=====================================================================
2. THE .ZIP ARCHIVE
=====================================================================

Minimal content:

  my-plugin.zip
    manifest.json      (required, at the root)
    index.html         (the page, or the one named by "entry")

You can add other files and sub-folders (js/app.js, css/style.css,
img/logo.png...).

If you compress a whole folder, the archive contains that folder: this is
accepted as long as there is ONE folder at the top level and
manifest.json is inside it.

Limits:
  - archive: 8 MB at most;
  - 300 files at most;
  - one file: 10 MB at most once uncompressed; all together 24 MB;
  - compression: "stored" or "deflate" (what every common tool uses).
    No encrypted zip, no zip64;
  - file and folder names: plain letters, digits, dot, dash, underscore
    (a-z A-Z 0-9 . _ -) and "/" between folders. No spaces, no accents,
    no "..". Case matters: "App.js" and "app.js" are different files;
  - accepted file types (by extension):
      html htm js mjs css json txt md
      png jpg jpeg webp gif svg
      woff woff2 ttf
      mp3 ogg webm mp4
    Any other file (exe, sh, dll, wasm, zip...) gets the archive refused.
    .DS_Store, Thumbs.db, desktop.ini and the __MACOSX folder are ignored.


=====================================================================
3. THE manifest.json FILE
=====================================================================

Strict JSON (no comments, no trailing commas). An unknown field gets the
archive refused. 16 KB at most.

Full example:

{
  "format": 1,
  "name": "Share counter",
  "version": "1.0.0",
  "description": "Shows my running downloads.",
  "entry": "index.html",
  "permissions": ["menu", "home", "theme", "notify", "storage", "catalogue", "downloads"],
  "menu": { "title": "Counter", "section": "files", "page": "index.html" },
  "home": { "title": "Counter", "width": 420, "height": 320, "page": "widget.html" },
  "theme": { "--color-primary": "#e5488f" }
}

Fields:

  format       (required) always 1.
  name         (required) 1 to 60 characters, no leading/trailing space.
  version      (required) your version number, 1 to 32 characters, no
               spaces (e.g. 1.0.0). Change it for every new publication.
  description  (optional) 500 bytes at most.
  entry        (optional) main page, "index.html" by default. Must be a
               .html or .htm file of the archive.
  permissions  (optional) list of permissions (chapter 4), no duplicates.
  menu         (with the "menu" permission, and only with it)
      title    name in the menu, 1 to 30 characters;
      section  "discover" (after Followed channels), "files" (after My
               shares and Downloads, default) or "community" (after
               Messages);
      page     (optional) page shown, otherwise "entry".
  home         (with the "home" permission, and only with it)
      title    app name on Home, 1 to 30 characters;
      width    starting window width, 200 to 1200 (default 420);
      height   starting height, 120 to 900 (default 320);
      page     (optional) page shown, otherwise "entry".
  theme        (with the "theme" permission) colours applied at start,
               see chapter 7.

A plugin with neither "menu" nor "home" is shown nowhere: it can only
change the look (theme).


=====================================================================
4. PERMISSIONS
=====================================================================

  menu       Adds a page to the left menu.
  home       Adds an app to Home.
  theme      Changes colours, corner radius and text size.
  notify     Shows small notices at the bottom of the screen.
  storage    Keeps its own settings on this PC (1 MB at most).
  catalogue  Searches the catalogue, reads and opens listings.
  downloads  Sees downloads and suggests a new one (the user confirms
             each time).
  internet   May talk to https websites (fetch, images, fonts, videos).
             Without it, no connection is possible.
  shares     Sees the state of shares: name, status, size, progress.
             Never their path on the PC. (New: older Veldra Mesh
             versions refuse it.)

Ask only for what you need: the user sees the list before installing.
By default, each new version waits for the user's approval, and the user
sees what changes (version, size, permissions). If they choose automatic
updates, only a version with the same permissions (or fewer) installs by
itself. A plugin holding "internet" with "catalogue", "downloads" or "shares" NEVER
updates by itself. A malicious plugin can be pulled from every Veldra.


=====================================================================
5. HOW THE PLUGIN IS ISOLATED (READ BEFORE CODING)
=====================================================================

Your page is opened in an iframe with sandbox="allow-scripts" and a
strict content security policy (CSP). Consequences:

  - Scripts must be files of the archive:
        <script src="js/app.js"></script>         OK
        <script type="module" src="app.js">       OK
        <script> ... </script> in the page        BLOCKED
        onclick="..." in the HTML                 BLOCKED
        eval(), new Function()                    BLOCKED
    Use addEventListener in your .js files.
  - Inline styles are allowed (<style>, style="...") as well as the
    archive's .css files.
  - Images, sounds, videos, fonts: from the archive, or data: and blob:.
    From the internet only with the "internet" permission.
  - No network connection (fetch, XMLHttpRequest, WebSocket) without the
    "internet" permission; with it, https only.
  - No localStorage, sessionStorage, IndexedDB or cookies (the page has
    no origin). Use "storage" (chapter 6).
  - No alert(), confirm(), prompt(), pop-ups, window.open or submitted
    forms: handle your buttons in JavaScript (event.preventDefault()).
  - No iframes inside the plugin, no Web Workers.
  - Relative paths only: "img/logo.png", not "/img/logo.png".
  - Your page does not inherit Veldra Mesh's style: give it a background
    and colours. The user's light or dark theme comes with "info" and the
    "theme" event.
  - The page fills the space it is given (menu page or Home window):
    plan a flexible layout.
  - At most 40 calls to Veldra per second; beyond that the call fails
    with "too_many_calls".


=====================================================================
6. TALKING TO VELDRA MESH
=====================================================================

The plugin sends messages to the parent page and receives answers. Copy
this file as it is into your archive (js/veldra.js) and load it BEFORE
your own script:

----- start of js/veldra.js -----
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
----- end of js/veldra.js -----

Each call returns a promise:

    const info = await Veldra.call('info');

When refused, the promise fails with an error whose message is:
    permission_missing:<permission>, unknown_method, unknown_view,
    storage_full, bad_magnet, refused_by_user, too_many_calls
    (or an error message from the app).

METHODS (name, parameters, answer, permission)

  info                 no permission
      Answer: { id, name, version, place, permissions, locale, theme }
        place "menu" or "home"; locale e.g. "en-GB"; theme "dark"/"light".
  navigate             no permission
      { view }: "accueil" (home), "catalogue", "partages" (shares),
      "telechargements" (downloads), "chat", "messages", "reglages"
      (settings). Opens that page of the app.
  toast                notify
      { text } 200 characters at most. Shows "Plugin name: text".
  storage.get          storage   { key } -> value or null
  storage.set          storage   { key, value } (any JSON value; 1 MB
                                 at most for the whole plugin)
  storage.remove       storage   { key }
  storage.keys         storage   -> list of keys
      (Keys up to 100 characters. Data stays on this PC, is sent to no
      one, and is kept if the plugin is reinstalled.)
  catalogue.search     catalogue
      { query, category, sort, limit, offset }
        query: text (200 characters max), "" for everything;
        category (optional): "film", "serie", "musique", "livre",
          "document", "logiciel", "jeu", "image", "autre";
        sort: "recent" (default) or "title"; limit 1 to 50 (default 20).
      -> { total, items: [ { id, title, year, category, size_bytes,
                             publisher_name, variant, rating } ] }
        variant "1080p · MULTI" or null; rating { average, count } or null.
  catalogue.fiche      catalogue  { id } -> the full listing
  catalogue.open       catalogue  { id } opens the listing in the app
  downloads.list       downloads
      -> [ { name, state, progress, download_bps, upload_bps, eta_secs } ]
        progress 0 to 1; *_bps in bytes per second; eta_secs or null.
  downloads.add        downloads
      { magnet } a "magnet:?..." link. The user is asked first;
      error "refused_by_user" if they say no.
  shares.list          shares
      -> [ { name, status, total_bytes, progress } ]
        name: shared folder or file name (never the path);
        status "partage" (shared), "preparation" or "erreur" (error).
  theme.set            theme
      { vars } e.g. { "--color-primary": "#22a861" }. Kept for the next
      starts. A refused value is ignored without error.
  theme.reset          theme      undoes what your plugin changed.

EVENTS (received with Veldra.on)

  theme   { theme: "dark" | "light" } when the user changes theme.
  catalogue.changed  {}  (plugins with "catalogue")
          New listings arrived: read catalogue.search again.
  download.finished  { name, size_bytes }  (plugins with "downloads")
          A download has just finished.
  Events only reach plugins on screen: a menu page opened at least
  once, or an open Home app.

INTEGRATIONS WITH OTHER SOFTWARE

  Integrations (media player, media server, home automation...) are
  built as plugins, not in Veldra Mesh's code. Three complete,
  commented examples live in the project repository, folder
  docs/exemples-plugins: catalogue news, a notice when a download
  finishes, and Veldra Mesh linked to a Jellyfin server.
  A question, or a need the API does not cover: open an issue with the
  "Plugins" template ("plugins" label) on the repository.


=====================================================================
7. CHANGING THE LOOK (theme permission)
=====================================================================

Allowed variables:
  --color-primary, --color-accent, --color-background, --color-surface,
  --color-surface-raised, --color-border, --color-text,
  --color-text-muted, --radius-sm, --radius-md, --radius-lg,
  --font-size-base

Allowed values:
  colours   #rgb, #rrggbb or #rrggbbaa;
  radius    0 to 24 px, written in px or rem (8px, 0.5rem);
  text      12 to 20 px (16px, 1rem).
Anything else (colour names, url(), calc()...) is refused. When the
plugin is uninstalled, everything goes back as it was.


=====================================================================
8. FULL EXAMPLE
=====================================================================

manifest.json:

{
  "format": 1,
  "name": "Big downloads",
  "version": "1.0.0",
  "permissions": ["menu", "downloads", "notify"],
  "menu": { "title": "Big view", "section": "files" }
}

index.html:

<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <style>
    body { margin: 0; padding: 16px; font-family: system-ui, sans-serif;
           background: #0e1117; color: #eef3f9; }
    body.light { background: #ffffff; color: #111111; }
  </style>
</head>
<body>
  <h1>Downloads</h1>
  <button id="refresh">Refresh</button>
  <ul id="list"></ul>
  <script src="js/veldra.js"></script>
  <script src="js/app.js"></script>
</body>
</html>

js/app.js:

async function show() {
  const list = await Veldra.call('downloads.list');
  const ul = document.getElementById('list');
  ul.textContent = '';
  list.forEach(function (d) {
    const li = document.createElement('li');
    li.textContent = d.name + ': ' + Math.round(d.progress * 100) + ' %';
    ul.append(li);
  });
  if (!list.length) Veldra.call('toast', { text: 'Nothing running.' });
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

Tip: always show text with textContent (never innerHTML) when it comes
from the catalogue or the network.


=====================================================================
9. TRYING WITHOUT PUBLISHING
=====================================================================

  1. Make your .zip archive.
  2. Home > Boutique > Publish > Plugin > "Choose the .zip archive".
  3. Click "Try without publishing". The plugin is installed on YOUR PC
     only (nothing is sent): its page shows in the menu, its app on Home.
  4. After a change, rebuild the archive and click "Try without
     publishing" again: the previous trial is replaced.
  5. To remove it: Boutique > Plugins tab > "Remove the trial".


=====================================================================
10. PUBLISHING AND UPDATING
=====================================================================

  1. Boutique > Publish > Plugin.
  2. Choose the .zip, a thumbnail if you want (PNG, JPEG or WebP, 2 MB
     max; otherwise one is drawn from the name), the name, a plain-text
     description and up to 5 comma-separated tags.
  3. "Publish". It is signed with your key: nobody else can change it or
     publish under its name. It spreads from Veldra to Veldra, without a
     server, as long as some Veldra have it.
  4. New version: change "version" in manifest.json, rebuild the
     archive, then Publish > Plugin and pick "New version of ..." in the
     "Replace" list. Users get it by themselves unless it asks for more
     permissions; then they see "Update" and must accept it.

Limit: 30 publications per author in the Boutique.


=====================================================================
11. COMMON ERROR MESSAGES
=====================================================================

  "manifest.json absent de la racine de l'archive": the manifest is not
      at the top level (or there are several top-level folders).
  "manifest.json illisible": extra comma, comment, single quotes, or an
      unknown field (check spelling).
  "type de fichier refusé dans l'archive": a file has an extension not
      listed in chapter 2 (.map, .exe, .psd...). Remove it.
  "nom de fichier refusé": space, accent or special character in a name.
  "« menu » et la permission « menu » vont ensemble": same for "home".
      Add both, or remove both.
  "« entry » doit être une page .html de l'archive": the file does not
      exist (check case and folder).
  Blank page: inline script or onclick blocked (chapter 5), a path
      starting with "/", or a JavaScript error.


=====================================================================
12. RESPONSIBILITY AND GOOD PRACTICE
=====================================================================

  - You are responsible for what you publish. Users are responsible for
    what they install; they can hide a plugin or all of an author's items.
  - Do not collect data about users or send it anywhere without saying so
    clearly in the description.
  - Explain in the description why each permission is needed.
  - Keep the plugin light: it runs alongside everything else.
`;
