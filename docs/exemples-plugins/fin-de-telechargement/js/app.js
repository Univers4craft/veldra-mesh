// Fin de téléchargement : un exemple complet de plugin d'intégration.
// - « downloads » : reçoit l'événement download.finished ;
// - « notify » : affiche un message en bas de l'écran ;
// - « storage » : garde la liste des derniers terminés sur ce PC ;
// - « shares » : lit l'état de vos partages (jamais leurs chemins).

var KEY = 'termines';
var MAX = 20;
var doneList = document.getElementById('done');
var empty = document.getElementById('empty');

async function render() {
  var items = (await Veldra.call('storage.get', { key: KEY })) || [];
  doneList.textContent = '';
  items.forEach(function (d) {
    var li = document.createElement('li');
    li.textContent = d.name;
    var at = document.createElement('time');
    at.textContent = new Date(d.at).toLocaleString();
    li.append(at);
    doneList.append(li);
  });
  empty.hidden = items.length > 0;
}

// Veldra Mesh envoie cet événement aux plugins qui ont « downloads »,
// une fois par téléchargement terminé, tant que le plugin est affiché.
Veldra.on('download.finished', async function (d) {
  Veldra.call('toast', { text: 'Terminé : ' + d.name });
  var items = (await Veldra.call('storage.get', { key: KEY })) || [];
  items.unshift({ name: d.name, at: Date.now() });
  await Veldra.call('storage.set', { key: KEY, value: items.slice(0, MAX) });
  render();
});

async function shares() {
  var list = await Veldra.call('shares.list');
  var on = list.filter(function (s) { return s.status === 'partage'; }).length;
  var prep = list.filter(function (s) { return s.status === 'preparation'; }).length;
  document.getElementById('shares').textContent = list.length
    ? on + ' en partage' + (prep ? ', ' + prep + ' en préparation' : '')
    : 'Aucun partage.';
}

document.getElementById('clear').addEventListener('click', async function () {
  await Veldra.call('storage.remove', { key: KEY });
  render();
});

Veldra.call('info').then(function (info) {
  document.body.classList.toggle('light', info.theme === 'light');
});
Veldra.on('theme', function (d) { document.body.classList.toggle('light', d.theme === 'light'); });

render();
shares();
setInterval(shares, 10000);
