/**
 * Faux service de l'aperçu pour les fichiers des téléchargements : listes de
 * fichiers, santé détaillée, et fichiers fabriqués à la volée (vidéo
 * dessinée, PDF et texte) pour essayer la visionneuse close.
 */
const MB = 1024 * 1024;

const FILES = {
    dd8255ecdc7ca55fb0bbf81323d87062db1f6d1c: [
        { path: 'Big Buck Bunny/Big Buck Bunny.mp4', size: 263 * MB, kind: 'video' },
        { path: 'Big Buck Bunny/Big Buck Bunny.fr.srt', size: 42 * 1024, kind: 'texte' },
        { path: 'Big Buck Bunny/poster.jpg', size: 310 * 1024, kind: 'image' },
        { path: 'Big Buck Bunny/installer.exe', size: 12 * MB, kind: 'autre' },
    ],
    '08ada5a7a6183aae1e09d831df6748d566095a10': [
        { path: 'Sintel/Sintel.mkv', size: 1.1 * 1024 * MB, kind: 'video' },
        { path: 'Sintel/Sintel - dossier de presse.pdf', size: 2 * MB, kind: 'pdf' },
        { path: 'Sintel/LISEZMOI.nfo', size: 3 * 1024, kind: 'texte' },
    ],
};

/** Fichier principal (le plus gros) et liste, pour chaque téléchargement. */

/** Trackers ajoutés à la main dans l'aperçu, par torrent. */
const personalTrackers = new Map();
const BASE_TRACKERS = ['udp://tracker.opentrackr.org:1337/announce', 'udp://open.demonii.com:1337/announce'];
function trackersOf(id) {
    const mine = [...(personalTrackers.get(id) ?? [])].sort();
    return [...BASE_TRACKERS.map((url) => ({ url, personal: false })), ...mine.map((url) => ({ url, personal: true }))];
}

export function decorate(torrents) {
    for (const t of torrents) {
        const files = FILES[t.id];
        if (!files) { t.main_file = null; continue; }
        let main = 0;
        files.forEach((f, i) => { if (f.size > files[main].size) main = i; });
        t.main_file = { index: main, kind: files[main].kind, ready: t.progress >= 1, others: files.length > 1 };
    }
}

function filesOf(t) {
    return (FILES[t.id] ?? []).map((f, index) => ({
        index, path: f.path, size: Math.round(f.size), kind: f.kind,
        have: Math.round(f.size * (index === t.main_file?.index ? t.progress : Math.min(1, t.progress * 2))),
    }));
}

export function mediaCommands(torrents) {
    const find = (id) => {
        const t = torrents.find((x) => x.id === id);
        if (!t) throw 'Téléchargement introuvable.';
        return t;
    };
    const tvs = [
        { id: 'uuid:salon', name: '[TV] Salon', model: 'Samsung UE55', ip: '192.168.1.30', online: true, mac: 'aa:bb:cc:dd:ee:01' },
        { id: 'uuid:chambre', name: 'LG OLED Chambre', model: 'OLED48C1', ip: '192.168.1.31', online: false, mac: 'aa:bb:cc:dd:ee:02' },
    ];
    // FFmpeg absent au départ, puis installation et conversion simulées.
    const ff = { found: false, started: 0 };
    const jobs = {};
    return {
        ffmpeg_status: ({ install }) => {
            if (install && !ff.started) ff.started = Date.now();
            const received = ff.started ? Math.min(98 * MB, ((Date.now() - ff.started) / 3000) * 98 * MB) : 0;
            if (received >= 98 * MB) ff.found = true;
            return { found: ff.found, install: { running: Boolean(ff.started) && !ff.found, received, total: 98 * MB, error: null } };
        },
        compat_status: ({ id, index, start }) => {
            const file = filesOf(find(id))[index];
            if (file.have < file.size) return { state: 'pas_fini' };
            if (file.path.endsWith('.mp4')) return { state: 'direct', plan: 'direct' };
            if (!ff.found) return { state: 'sans_ffmpeg', plan: null, progress: 0 };
            const key = `${id}/${index}`;
            if (start && !jobs[key]) jobs[key] = Date.now();
            if (!jobs[key]) return { state: 'a_faire', plan: 'audio', progress: 0 };
            const progress = Math.min(1, (Date.now() - jobs[key]) / 4000);
            return { state: progress >= 1 ? 'pret' : 'en_cours', plan: 'audio', progress };
        },
        tv_list: () => ({ tvs }),
        tv_search: async () => { await new Promise((r) => setTimeout(r, 1200)); return { tvs }; },
        tv_send: async ({ tv }) => {
            const found = tvs.find((x) => x.id === tv);
            await new Promise((r) => setTimeout(r, found.online ? 600 : 2500));
            found.online = true;
            return { tv: found.name };
        },
        tv_control: () => ({}),
        torrent_files: ({ id }) => filesOf(find(id)),
        torrent_trackers: ({ id }) => trackersOf(id),
        torrent_trackers_add: ({ id, urls }) => {
            const list = urls.split(/[\s,]+/).filter(Boolean);
            const bad = list.find((u) => !/^(https?:\/\/[^/]+|udp:\/\/[^/]+:\d+)/.test(u));
            if (bad) throw `Un tracker commence par http://, https:// ou udp:// (avec un port) : ${bad}`;
            const mine = personalTrackers.get(id) ?? new Set();
            list.forEach((u) => mine.add(u));
            personalTrackers.set(id, mine);
            return trackersOf(id);
        },
        torrent_trackers_remove: ({ id, url }) => {
            personalTrackers.get(id)?.delete(url);
            return trackersOf(id);
        },
        torrent_trackers_check: async ({ id }) => {
            await new Promise((r) => setTimeout(r, 700));
            return trackersOf(id).map((tr, i) => (i === 1
                ? { ...tr, error: 'Pas de réponse du tracker.', checked_at: Date.now() / 1000 }
                : { ...tr, seeders: 12 + i * 5, leechers: 3 + i, checked_at: Date.now() / 1000 }));
        },
        torrent_detail: ({ id }) => {
            const t = find(id);
            const total = 1100;
            const map = Array.from({ length: 120 }, (_, i) => {
                const edge = i < 3 || i > 116; // début et fin d'abord, comme le moteur
                return t.progress >= 1 || edge || i / 120 < t.progress ? 100 : (i % 7 === 0 ? 40 : 0);
            });
            const live = t.state === 'actif';
            return {
                pieces_total: total, pieces_have: Math.round(total * t.progress), piece_bytes: 256 * 1024, map,
                peers: {
                    seen: t.peers_seen, queued: live ? 2 : 0, connecting: live ? 1 : 0, live: live ? t.peers : 0,
                    seeders: live ? t.seeders : 0, dead: Math.max(0, t.peers_seen - t.peers - 3), not_needed: 0, tcp: t.peers, utp: 0,
                },
                avg_piece_ms: live ? 820 : null, fetched_bytes: t.downloaded_bytes,
                files: filesOf(t),
                verdict: t.progress >= 1 ? 'complet' : !live ? 'arrete' : t.seeders > 0 ? 'bon' : t.peers > 0 ? 'moyen' : t.peers_seen > 0 ? 'faible' : 'aucun',
            };
        },
    };
}

const cache = new Map();

/** Adresse d'un faux fichier, fabriqué la première fois. */
export async function mediaUrl(torrents, id, index) {
    const key = `${id}/${index}`; // la copie lisible de l'aperçu est la même vidéo
    if (!cache.has(key)) {
        const file = filesOf(torrents.find((t) => t.id === id))[index];
        cache.set(key, URL.createObjectURL(await make(file)));
    }
    return cache.get(key);
}

async function make(file) {
    if (file.kind === 'video') return video();
    if (file.kind === 'image') return new Promise((resolve) => draw(640, 360, 0).toBlob(resolve, 'image/png'));
    if (file.kind === 'pdf') return new Blob([pdf()], { type: 'application/pdf' });
    return new Blob(['1\n00:00:01,000 --> 00:00:04,000\nUn lapin se réveille dans la forêt.\n\n',
        '<script>alert("jamais exécuté")</script>\n'], { type: 'text/plain' });
}

function draw(w, h, frame, canvas = document.createElement('canvas')) {
    canvas.width = w;
    canvas.height = h;
    const ctx = canvas.getContext('2d');
    const g = ctx.createLinearGradient(0, 0, w, h);
    g.addColorStop(0, '#1d3557');
    g.addColorStop(1, '#2a9d8f');
    ctx.fillStyle = g;
    ctx.fillRect(0, 0, w, h);
    ctx.fillStyle = '#f1faee';
    ctx.beginPath();
    ctx.arc(80 + (frame * 9) % (w - 160), h / 2, 46, 0, Math.PI * 2);
    ctx.fill();
    ctx.font = '600 28px sans-serif';
    ctx.fillText('Aperçu Veldra Mesh', 24, 48);
    return canvas;
}

/** Courte vidéo WebM dessinée et enregistrée dans le navigateur. */
async function video() {
    const canvas = draw(640, 360, 0);
    const rec = new MediaRecorder(canvas.captureStream(25), { mimeType: 'video/webm' });
    const parts = [];
    rec.ondataavailable = (e) => parts.push(e.data);
    const done = new Promise((resolve) => { rec.onstop = resolve; });
    rec.start();
    for (let f = 0; f < 50; f += 1) {
        draw(640, 360, f, canvas);
        await new Promise((r) => setTimeout(r, 40));
    }
    rec.stop();
    await done;
    return new Blob(parts, { type: 'video/webm' });
}

/** PDF d'une page, écrit à la main (avec sa table des positions). */
function pdf() {
    const text = 'BT /F1 22 Tf 60 760 Td (Sintel - dossier de presse) Tj 0 -40 Td /F1 13 Tf (Ouvert dans la visionneuse close de Veldra Mesh.) Tj ET';
    const objects = [
        '<< /Type /Catalog /Pages 2 0 R >>',
        '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
        '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>',
        `<< /Length ${text.length} >>\nstream\n${text}\nendstream`,
        '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>',
    ];
    let out = '%PDF-1.4\n';
    const offsets = objects.map((body, i) => {
        const at = out.length;
        out += `${i + 1} 0 obj\n${body}\nendobj\n`;
        return at;
    });
    const xref = out.length;
    out += `xref\n0 ${objects.length + 1}\n0000000000 65535 f \n${offsets.map((o) => `${String(o).padStart(10, '0')} 00000 n \n`).join('')}`;
    out += `trailer\n<< /Size ${objects.length + 1} /Root 1 0 R >>\nstartxref\n${xref}\n%%EOF`;
    return out;
}
