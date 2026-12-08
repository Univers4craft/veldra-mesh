// Relier à Jellyfin : un exemple complet d'intégration avec un autre
// logiciel. Permissions :
// - « downloads » pour recevoir download.finished ;
// - « internet » pour parler au serveur Jellyfin (https seulement) ;
// - « storage » pour garder l'adresse et la clé sur ce PC ;
// - « notify » pour dire si la demande a marché.
// Avec « internet » et « downloads », Veldra Mesh n'installe jamais une
// mise à jour de ce plugin sans l'accord de l'utilisateur.

var form = document.getElementById('form');
var url = document.getElementById('url');
var key = document.getElementById('key');
var statusLine = document.getElementById('status');

async function settings() {
  return (await Veldra.call('storage.get', { key: 'jellyfin' })) || null;
}

// Demande à Jellyfin de relire ses médiathèques. On n'envoie que la clé
// d'API, jamais le nom du téléchargement.
async function refresh(reason) {
  var s = await settings();
  if (!s) { statusLine.textContent = 'Indiquez d\'abord l\'adresse et la clé.'; return; }
  try {
    var r = await fetch(s.url.replace(/\/+$/, '') + '/Library/Refresh', {
      method: 'POST',
      headers: { 'X-Emby-Token': s.key },
    });
    if (!r.ok) throw new Error('réponse ' + r.status);
    statusLine.textContent = 'Médiathèque relue (' + reason + ') à ' + new Date().toLocaleTimeString();
    Veldra.call('toast', { text: 'Jellyfin relit sa médiathèque.' });
  } catch (err) {
    statusLine.textContent = 'Jellyfin ne répond pas : ' + err.message;
  }
}

form.addEventListener('submit', async function (e) {
  e.preventDefault(); // pas d'envoi de formulaire dans un plugin
  if (!url.value.startsWith('https://')) { statusLine.textContent = 'L\'adresse doit commencer par https://'; return; }
  await Veldra.call('storage.set', { key: 'jellyfin', value: { url: url.value, key: key.value } });
  statusLine.textContent = 'Enregistré.';
});
document.getElementById('test').addEventListener('click', function () { refresh('à la main'); });

Veldra.on('download.finished', function () { refresh('téléchargement terminé'); });

settings().then(function (s) { if (s) { url.value = s.url; key.value = s.key; } });
Veldra.call('info').then(function (info) {
  document.body.classList.toggle('light', info.theme === 'light');
});
Veldra.on('theme', function (d) { document.body.classList.toggle('light', d.theme === 'light'); });
