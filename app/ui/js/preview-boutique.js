/**
 * Faux service de la Boutique pour l'aperçu dans un navigateur : quelques
 * fonds et logiciels inventés, vignettes dessinées à la volée.
 */
const MB = 1024 * 1024;
const now = Math.floor(Date.now() / 1000);
const ME = { publisher: 'a'.repeat(64), publisher_name: 'Moi' };

function item(n, form, name, who, extra = {}) {
    return {
        id: String(n).padStart(32, '0'), form, name, description: extra.description ?? '', tags: extra.tags ?? [],
        version: 1, package_sha256: 'f'.repeat(64), package_size: extra.size ?? 3 * MB, mime: extra.mime ?? 'image/jpeg',
        publisher: who.publisher ?? String(n).repeat(64).slice(0, 64), publisher_name: who.publisher_name ?? who,
        published_at: now - n * 7200, etat: extra.etat ?? 'absent', installed_version: null, auto: true,
        mine: who === ME, hidden: false, colors: extra.colors, ...extra.soft,
    };
}

const items = [
    item(1, 'image', 'Brume sur le lac', 'Margaux', { tags: ['nature', 'calme'], description: 'Photo prise au lever du jour, en 4K.', colors: ['#7aa2c8', '#1d3557'] }),
    item(2, 'scene', 'Essaim néon', 'Tom_42', { mime: 'application/json', size: 120, etat: 'installe', colors: ['#ff2fb3', '#120428'] }),
    item(3, 'video', 'Pluie sur la vitre', 'Nadia', { mime: 'video/webm', size: 18 * MB, description: 'Boucle de 12 secondes, sans son.', colors: ['#4b5d67', '#11181c'] }),
    item(4, 'gif', 'Pixel city', 'Léo', { mime: 'image/gif', size: 6 * MB, colors: ['#f4a259', '#2b2d42'] }),
    item(5, 'image', 'Montagnes', ME, { tags: ['montagne'], colors: ['#c9ada7', '#22223b'] }),
    item(6, 'logiciel', 'Renommeur de fichiers', 'Tom_42', {
        size: 0, colors: ['#3a86ff', '#023e8a'],
        description: 'Renomme vos séries en lot : « Serie.S01E02.mkv » devient « Série - 1x02.mkv ».\nAucune installation nécessaire.',
        soft: { platforms: ['windows', 'linux'], software_version: '2.1.0', content_sha256: 'c0ffee'.repeat(10) + 'beef', screenshots: [], magnet: 'magnet:?xt=urn:btih:' + '1'.repeat(40) },
    }),
    item(7, 'plugin', 'Compteur de partages', 'Nadia', {
        size: 40 * 1024, mime: 'application/zip', colors: ['#00d2b8', '#0e1117'],
        description: 'Une page « Compteur » sous Mes partages et une appli sur l\'Accueil.',
        soft: { software_version: '1.2.0', permissions: ['menu', 'home', 'downloads', 'storage'] },
    }),
    item(8, 'plugin', 'Thème rose', 'Léo', {
        size: 2 * 1024, mime: 'application/zip', colors: ['#e5488f', '#22223b'],
        soft: { software_version: '1.0', permissions: ['theme'] },
    }),
];

function hexPreview(colors = ['#5a67d8', '#1a202c']) {
    const canvas = document.createElement('canvas');
    canvas.width = 480;
    canvas.height = 270;
    const g = canvas.getContext('2d');
    const grad = g.createLinearGradient(0, 0, 480, 270);
    grad.addColorStop(0, colors[0]);
    grad.addColorStop(1, colors[1]);
    g.fillStyle = grad;
    g.fillRect(0, 0, 480, 270);
    const bin = atob(canvas.toDataURL('image/jpeg', 0.8).split(',')[1]);
    return [...bin].map((c) => c.charCodeAt(0).toString(16).padStart(2, '0')).join('');
}

const find = (id) => items.find((i) => i.id === id);

export const boutiqueCommands = {
    shop_list: ({ form, q }) => items
        .filter((i) => (form ? i.form === form : !['logiciel', 'plugin'].includes(i.form)))
        .filter((i) => !q || i.name.toLowerCase().includes(q.toLowerCase()))
        .map(({ colors, ...rest }) => rest),
    shop_preview: ({ id }) => ({ preview_hex: hexPreview(find(id)?.colors) }),
    shop_install: ({ id }) => {
        const it = find(id);
        it.etat = 'telechargement';
        setTimeout(() => { it.etat = 'installe'; it.installed_version = it.version; }, 2500);
        return { ok: true };
    },
    shop_auto: ({ id, auto }) => { find(id).auto = auto; return { ok: true }; },
    shop_uninstall: ({ id }) => { find(id).etat = 'absent'; return { ok: true }; },
    shop_hide: ({ id, hidden }) => { find(id).hidden = hidden; return { ok: true }; },
    shop_hide_author: ({ key, hidden }) => { items.filter((i) => i.publisher === key).forEach((i) => { i.hidden = hidden; }); return { ok: true }; },
    shop_screenshots: () => ({ ok: true }),
    plugins_list: () => [],
    plugin_test_load: () => ({ id: '0'.repeat(32), name: 'Essai', version: '0.1.0', permissions: [], test: true }),
    plugin_test_remove: () => ({}),
    save_text_file: () => true,
    shop_installed: () => items.filter((i) => i.etat === 'installe' && !['logiciel', 'plugin'].includes(i.form)).map((i) => ({
        id: i.id, form: i.form, name: i.name, mime: i.mime, version: i.version, auto: i.auto, publisher_name: i.publisher_name,
        scene_json: i.form === 'scene' ? JSON.stringify({ scene: 'essaim', colors: ['#120428', '#2a0845', '#ff2fb3', '#00e5ff', '#ffe600'], speed: 1.4 }) : undefined,
    })),
    shop_publish: ({ payload }) => {
        const n = items.length + 10;
        const created = item(n, payload.form, payload.name, ME, { description: payload.description, tags: payload.tags, etat: 'installe' });
        items.unshift(created);
        return created;
    },
};
