// Nouveautés du catalogue : les 30 fiches les plus récentes, avec un
// bouton pour ouvrir chacune dans Veldra Mesh. La catégorie choisie est
// gardée avec la permission « storage ».
// Permissions : menu, home, catalogue, storage.

const list = document.getElementById('list');
const category = document.getElementById('category');

async function show() {
  const found = await Veldra.call('catalogue.search', {
    query: '',
    category: category.value || null,
    sort: 'recent',
    limit: 30,
  });
  list.replaceChildren();
  if (!found.items.length) {
    const li = document.createElement('li');
    li.className = 'muted';
    li.textContent = 'Rien pour le moment.';
    list.append(li);
    return;
  }
  for (const item of found.items) {
    const li = document.createElement('li');
    const title = document.createElement('span');
    // Toujours textContent : un titre vient d'un autre utilisateur.
    title.textContent = item.year ? `${item.title} (${item.year})` : item.title;
    const open = document.createElement('button');
    open.type = 'button';
    open.textContent = 'Ouvrir';
    open.addEventListener('click', () => Veldra.call('catalogue.open', { id: item.id }));
    li.append(title, open);
    list.append(li);
  }
}

category.addEventListener('change', async () => {
  await Veldra.call('storage.set', { key: 'category', value: category.value });
  show();
});
document.getElementById('refresh').addEventListener('click', show);

Veldra.call('info').then(async (info) => {
  document.body.classList.toggle('light', info.theme === 'light');
  category.value = (await Veldra.call('storage.get', { key: 'category' })) ?? '';
  show();
});
Veldra.on('theme', (d) => document.body.classList.toggle('light', d.theme === 'light'));
