// Nouveautés du catalogue : un exemple complet de plugin d'intégration.
// Permissions : « menu » (la page) et « catalogue » (lire et ouvrir des
// fiches). Pas d'« internet » : ce plugin ne peut rien envoyer ailleurs.

var list = document.getElementById('list');
var status = document.getElementById('status');
var category = document.getElementById('category');

var NAMES = { film: 'Film', serie: 'Série', musique: 'Musique', livre: 'Livre',
  document: 'Document', logiciel: 'Logiciel', jeu: 'Jeu', image: 'Image', autre: 'Autre' };

function size(bytes) {
  if (!bytes) return '';
  var units = ['o', 'Ko', 'Mo', 'Go', 'To'];
  var i = Math.min(units.length - 1, Math.floor(Math.log(bytes) / Math.log(1024)));
  return (bytes / Math.pow(1024, i)).toFixed(i > 1 ? 1 : 0) + ' ' + units[i];
}

async function show() {
  try {
    // Les 30 fiches arrivées le plus récemment sur ce PC.
    var r = await Veldra.call('catalogue.search', {
      query: '', category: category.value, sort: 'recent', limit: 30,
    });
    list.textContent = '';
    r.items.forEach(function (f) {
      var li = document.createElement('li');
      var b = document.createElement('button');
      var title = document.createElement('span');
      // Toujours textContent : le texte vient du réseau.
      title.textContent = f.title + (f.year ? ' (' + f.year + ')' : '');
      var meta = document.createElement('span');
      meta.className = 'meta';
      var stars = f.rating ? ' · ★ ' + f.rating.average.toFixed(1) : '';
      meta.textContent = (NAMES[f.category] || f.category) + ' · ' + size(f.size_bytes) + stars;
      b.append(title, meta);
      // Ouvre la fiche dans Veldra Mesh.
      b.addEventListener('click', function () { Veldra.call('catalogue.open', { id: f.id }); });
      li.append(b);
      list.append(li);
    });
    status.textContent = r.total + ' fiche(s) au catalogue';
  } catch (err) {
    status.textContent = 'Erreur : ' + err.message;
  }
}

// Thème clair ou sombre de l'utilisateur, au démarrage et quand il change.
Veldra.call('info').then(function (info) {
  document.body.classList.toggle('light', info.theme === 'light');
});
Veldra.on('theme', function (d) { document.body.classList.toggle('light', d.theme === 'light'); });

// De nouvelles fiches sont arrivées (relevé des pairs, import…).
Veldra.on('catalogue.changed', show);
category.addEventListener('change', show);
show();
