// Téléchargement terminé : l'événement « downloads.finished » arrive tant
// que l'appli est sur l'Accueil. On affiche un message et on garde les
// 20 derniers dans « storage ».
// Permissions : home, downloads, notify, storage.

const list = document.getElementById('list');
const MAX = 20;

async function load() {
  return (await Veldra.call('storage.get', { key: 'done' })) ?? [];
}

function draw(done) {
  list.replaceChildren();
  if (!done.length) {
    const li = document.createElement('li');
    li.className = 'muted';
    li.textContent = 'Aucun pour le moment.';
    list.append(li);
    return;
  }
  for (const d of done) {
    const li = document.createElement('li');
    const name = document.createElement('span');
    name.textContent = d.name;
    const when = document.createElement('span');
    when.className = 'muted';
    when.textContent = new Date(d.at).toLocaleString();
    li.append(name, when);
    list.append(li);
  }
}

Veldra.on('downloads.finished', async (d) => {
  Veldra.call('toast', { text: `${d.name} est terminé.` });
  const done = [{ name: d.name, at: Date.now() }, ...(await load())].slice(0, MAX);
  await Veldra.call('storage.set', { key: 'done', value: done });
  draw(done);
});

document.getElementById('clear').addEventListener('click', async () => {
  await Veldra.call('storage.remove', { key: 'done' });
  draw([]);
});

Veldra.call('info').then(async (info) => {
  document.body.classList.toggle('light', info.theme === 'light');
  draw(await load());
});
Veldra.on('theme', (d) => document.body.classList.toggle('light', d.theme === 'light'));
