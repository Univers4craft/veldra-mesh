// État de mes partages : « shares.list » donne le nom, la catégorie, la
// taille et l'état de chaque partage (jamais son dossier sur le PC).
// Permissions : menu, shares, notify.

const list = document.getElementById('list');
const summary = document.getElementById('summary');
const STATUS = { partage: 'partagé', preparation: 'en préparation', erreur: 'erreur' };

function size(bytes) {
  const units = ['o', 'Ko', 'Mo', 'Go', 'To'];
  let n = bytes;
  let i = 0;
  while (n >= 1024 && i < units.length - 1) { n /= 1024; i += 1; }
  return `${n.toFixed(i ? 1 : 0)} ${units[i]}`;
}

async function show() {
  const shares = await Veldra.call('shares.list');
  const ready = shares.filter((s) => s.status === 'partage').length;
  const wanted = shares.filter((s) => s.wanted).length;
  summary.textContent = `${shares.length} partage(s), ${ready} prêt(s), ${wanted} demandé(s) par d'autres.`;
  list.replaceChildren();
  for (const s of shares) {
    const li = document.createElement('li');
    const name = document.createElement('span');
    name.textContent = s.title;
    const meta = document.createElement('span');
    meta.className = 'muted';
    meta.textContent = `${STATUS[s.status] ?? s.status} · ${size(s.total_bytes)}${s.wanted ? ' · demandé' : ''}`;
    li.append(name, meta);
    if (s.magnet) {
      // Le presse-papiers n'est pas accessible à une page isolée : on
      // sélectionne le lien pour que l'utilisateur le copie (Ctrl+C).
      const copy = document.createElement('button');
      copy.type = 'button';
      copy.textContent = 'Lien magnet';
      copy.addEventListener('click', () => {
        const field = document.createElement('input');
        field.value = s.magnet;
        field.readOnly = true;
        li.append(field);
        field.select();
        Veldra.call('toast', { text: 'Lien sélectionné : Ctrl+C pour le copier.' });
      });
      li.append(copy);
    }
    list.append(li);
  }
}

Veldra.call('info').then((info) => {
  document.body.classList.toggle('light', info.theme === 'light');
  show();
  setInterval(show, 30000);
});
Veldra.on('theme', (d) => document.body.classList.toggle('light', d.theme === 'light'));
