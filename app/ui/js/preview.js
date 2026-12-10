/**
 * Faux service pour prévisualiser l'interface dans un navigateur, sans Rust.
 * Il imite les réponses des commandes ; il ne chiffre rien et ne garde rien.
 * `?langue=en-GB&continent=europe` simule une langue déjà choisie.
 */
import { shopCommands } from './preview-shop.js';
import { seedboxCommands, torznabCommands } from './preview-seedbox.js';
import { serverCommands } from './preview-server.js';
import { decorate, mediaCommands, mediaUrl } from './preview-media.js';
import { homeCommands } from './preview-home.js';

const params = new URLSearchParams(location.search);
const profiles = [];
let session = null;
let calendarEvents = [];
let wgTunnels = [];
let remembered = false;
let interfacePrefs = { continent: params.get('continent'), locale: params.get('langue') };
const keys = {};
const slowSearch = params.get('recherche') === 'lente';
// `?rescan=en-cours` : rescan lancé il y a 37 min, `?rescan=fini` : terminé.
let rescan = params.get('rescan') === 'en-cours'
    ? { started_at: Math.floor(Date.now() / 1000) - 2220, total: 18420, cancelled: false, finished_at: null, rate: 3.1 }
    : params.get('rescan') === 'fini'
        ? { started_at: Math.floor(Date.now() / 1000) - 7000, total: 18420, cancelled: false, finished_at: Math.floor(Date.now() / 1000) - 600, done: 18377 }
        : null;
function rescanState() {
    const now = Math.floor(Date.now() / 1000);
    if (!rescan) return { state: 'idle', now, progress: null };
    const done = rescan.done ?? Math.min(rescan.total, Math.floor((now - rescan.started_at) * (rescan.rate ?? 35)));
    if (!rescan.finished_at && done >= rescan.total) rescan.finished_at = now;
    const state = !rescan.finished_at ? 'running' : rescan.cancelled ? 'cancelled' : 'done';
    return { state, now, progress: { started_at: rescan.started_at, total: rescan.total, done, finished_at: rescan.finished_at, cancelled: rescan.cancelled } };
}

let settings = {
    download_dir: '/home/alice/Téléchargements/Veldra',
    download_limit_kib: 0,
    upload_limit_kib: 0,
    speed_schedule: {
        enabled: false,
        hours: Array.from({ length: 168 }, (_, i) => (i % 24 >= 8 && i % 24 < 23 ? '1' : '0')).join(''),
        download_limit_kib: 1024,
        upload_limit_kib: 256,
    },
    cache_limit_mb: 400,
    max_active_downloads: 4,
    disk_reserve_gb: 2,
    pause_executables: true,
    system_notifications: true,
    start_with_pc: true,
    hide_adult: true,
    hide_publishers: 'pieges',
    sources: { archive_org: true, peers: true, custom: [], refresh: 'semaine' },
    // `?partages=exemple` : trois partages déjà là (le premier en préparation).
    shares: params.get('partages') === 'exemple' ? [
        { path: '/home/alice/Vidéos/Nosferatu (1922)', category: 'film', title: '', description: '', pseudo: 'alice', torrent: null, library: false, tmdb: '' },
        { path: '/home/alice/Vidéos/Nosferatu (1922) Restauré', category: 'film', title: 'Nosferatu', description: '', pseudo: 'alice', torrent: null, library: false, tmdb: '' },
        { path: '/home/alice/Livres/Les Misérables', category: 'livre', title: '', description: '', pseudo: 'alice', torrent: null, library: false, tmdb: '' },
    ] : [],
    network: { upnp: false, torrent_port: 47813, fiche_port: 47812, dht_port: 47814 },
    appearance: { theme: 'sombre', accent: 'bleu', density: 'confortable', text_size: 'normal', animations: true },
};

const fingerprint = () => Math.floor(Math.random() * 0xffff).toString(16).toUpperCase().padStart(4, '0');
const normalize = (p) => p.toLowerCase().normalize('NFKD').replace(/[̀-ͯ_.-]/g, '').replace(/[1i]/g, 'l').replace(/0/g, 'o');
const GB = 1024 ** 3;
const MB = 1024 ** 2;

const fiche = (id, category, title, year, subtitle, size, details, description) => ({
    id: id.padEnd(32, '0'), category, title, year, subtitle, size_bytes: size, origin: 'archive', has_image: false,
    publisher_fingerprint: '5FDA', publisher_name: 'Archive.org', details, description,
    tags: [], licence: 'Domaine public', published_at: 1764720000, magnet: null,
});
const GENRES = { a1: ['horreur', 'muet'], a2: ['science_fiction', 'muet'], a3: ['animation', 'comedie'], a4: ['animation', 'fantastique'], a5: ['science_fiction', 'drame'], a6: ['electronique'], a7: ['classique'], a8: ['roman', 'historique'], a9: ['roman', 'aventure'] };
/** Aperçu de la fiche : santé, version, genres et NFO (comme le service les envoie). */
const NFO_DEMO = String.raw`  ███╗   ██╗ ██████╗ ███████╗███████╗
  ████╗  ██║██╔═══██╗██╔════╝██╔════╝
  ██╔██╗ ██║██║   ██║███████╗█████╗
  ██║╚██╗██║██║   ██║╚════██║██╔══╝
  ██║ ╚████║╚██████╔╝███████║██║
  ╚═╝  ╚═══╝ ╚═════╝ ╚══════╝╚═╝   1922

  Réalisation .. F. W. Murnau
  Source ....... Restauration 35 mm, domaine public
  Vidéo ........ H.264 · 1440x1080 · 18 im/s
  Audio ........ AAC 2.0 · partition de 1922
  Sous-titres .. Intertitres FR, EN (SRT)`;
const SHARE_MEDIA = { resolution: '1080p', codec: 'HEVC 10 bits', audio: 'AAC 2.0', langues: 'Muet', sous_titres: 'FR, EN', 'nfo.1': NFO_DEMO };
function listingExtra(f) {
    const now = Math.floor(Date.now() / 1000);
    const key = f.id.slice(0, 2);
    const ws = '&ws=https%3A%2F%2Farchive.org%2Fdownload%2Fexemple%2F&tr=udp%3A%2F%2Ftracker.opentrackr.org%3A1337%2Fannounce';
    const extra = {
        a1: { variant: '1080p · VOSTFR', genres: GENRES.a1, nfo: NFO_DEMO, health: { peers: 0, checked_at: now - 7200, alive_at: now - 4 * 86400 }, origin: 'pair', publisher_name: 'Lecteur_77', publisher_fingerprint: 'E41B', publisher: 'c'.repeat(64), reputation: { rank: 'fiable', score: 1.12, reviewers: 12 } },
        c1: { origin: 'pair', reputation: { rank: 'douteux', score: -0.62, reviewers: 5 } },
        c2: { origin: 'pair', reputation: { rank: 'pieges', score: -1.4, reviewers: 9 } },
        a5: { variant: '720p · VOSTFR · WEB', genres: GENRES.a5, health: { peers: 37, checked_at: now - 900, alive_at: now - 900 }, magnet: `magnet:?xt=urn:btih:${'a5'.repeat(20)}&dn=Pioneer.One.S01${ws}` },
        b2: { variant: 'x64 · Multi', health: { peers: 6, checked_at: now - 600, alive_at: now - 600 }, magnet: `magnet:?xt=urn:btih:${'b2'.repeat(20)}&dn=Blender${ws}` },
    }[key];
    return extra ?? { genres: GENRES[key] ?? [] };
}
const LISTINGS = [
    fiche('a1', 'film', 'Nosferatu', 1922, 'F. W. Murnau', 1.4 * GB, { realisation: 'F. W. Murnau', duree: '94 min' }, 'Le comte Orlok, vampire des Carpates, quitte son château pour Wisborg.'),
    fiche('a2', 'film', 'Le Voyage dans la Lune', 1902, 'Georges Méliès', 180 * MB, { realisation: 'Georges Méliès', duree: '14 min' }, 'Des savants partent pour la Lune à bord d’un obus.'),
    fiche('a3', 'film', 'Big Buck Bunny', 2008, 'Blender Foundation', 680 * MB, { realisation: 'Sacha Goedegebure' }, 'Un lapin géant face à trois rongeurs farceurs.'),
    fiche('a4', 'film', 'Sintel', 2010, 'Blender Foundation', 1.1 * GB, { realisation: 'Colin Levy' }, 'Une jeune femme part à la recherche de son dragon.'),
    fiche('a5', 'serie', 'Pioneer One', 2010, 'Saison 1', 2.3 * GB, { saison: '1', episodes: '6' }, 'Un vaisseau soviétique s’écrase dans le Montana.'),
    fiche('a6', 'musique', 'Ghosts I–IV', 2008, 'Nine Inch Nails', 1.6 * GB, { artiste: 'Nine Inch Nails', pistes: '36' }, 'Album instrumental en 36 pistes, sous licence Creative Commons.'),
    fiche('a7', 'musique', 'Open Goldberg Variations', 2012, 'Kimiko Ishizaka', 420 * MB, { artiste: 'Kimiko Ishizaka', pistes: '32' }, 'Les Variations Goldberg de Bach, dans le domaine public.'),
    fiche('a8', 'livre', 'Les Misérables', 1862, 'Victor Hugo', 6 * MB, { auteur: 'Victor Hugo', format: 'EPUB' }, 'Jean Valjean, forçat libéré, cherche sa rédemption.'),
    fiche('a9', 'livre', 'Vingt mille lieues sous les mers', 1870, 'Jules Verne', 4 * MB, { auteur: 'Jules Verne', format: 'EPUB' }, 'À bord du Nautilus avec le capitaine Nemo.'),
    fiche('b1', 'document', 'Déclaration des droits de l’homme', 1789, 'Assemblée nationale', 2 * MB, { format: 'PDF' }, 'Texte fondateur de 1789.'),
    fiche('b2', 'logiciel', 'Blender', 2025, 'Version 4.3', 340 * MB, { version: '4.3', systemes: 'Windows, Linux, macOS' }, 'Suite de création 3D libre.'),
    fiche('b3', 'logiciel', 'VLC', 2025, 'Version 3.0', 42 * MB, { version: '3.0', systemes: 'Windows, Linux, macOS' }, 'Lecteur multimédia libre.'),
    fiche('b4', 'jeu', 'SuperTuxKart', 2024, 'Version 1.4', 690 * MB, { studio: 'Communauté STK' }, 'Course de karts libre et déjantée.'),
    fiche('b5', 'jeu', '0 A.D.', 2024, 'Wildfire Games', 2.6 * GB, { studio: 'Wildfire Games' }, 'Stratégie en temps réel historique.'),
    fiche('b6', 'image', 'Photos d’Apollo 11', 1969, 'NASA', 900 * MB, { nombre: '1 400' }, 'Photographies de la mission Apollo 11.'),
];
// Réputation (#29) : deux fiches de partageurs mal notés, rangées en bas.
LISTINGS.push(
    { ...fiche('c1', 'film', 'FILM COMPLET VF 2026', 2026, 'Exclusivité', 1.2 * GB, {}, 'Lien rapide.'), publisher_name: 'Bonplan_2026', publisher_fingerprint: 'B0B0', publisher_rank: 'douteux' },
    // Fiche d'un autre partageur, arrivée par le réseau et pas encore relevée
    // sur le DHT : aucune santé connue (cas du filtre « Celles des autres »).
    { ...fiche('d1', 'film', 'Night of the Living Dead', 1968, 'George A. Romero', 1.9 * GB, { realisation: 'George A. Romero', duree: '96 min' }, 'Des survivants se barricadent dans une ferme.'), origin: 'pair', publisher_name: 'Cinephile_42', publisher_fingerprint: '9A2C', magnet: `magnet:?xt=urn:btih:${'d1'.repeat(20)}&dn=Night.of.the.Living.Dead.1968` },
    // Même cas, mais un autre Veldra a annoncé un nombre de sources.
    { ...fiche('d2', 'film', 'Carnival of Souls', 1962, 'Herk Harvey', 1.1 * GB, { realisation: 'Herk Harvey', duree: '78 min' }, 'Après un accident, une organiste est hantée par une silhouette.'), origin: 'pair', publisher_name: 'Cinephile_42', publisher_fingerprint: '9A2C', magnet: `magnet:?xt=urn:btih:${'d2'.repeat(20)}&dn=Carnival.of.Souls.1962`, health: { peers: 4000, checked_at: Math.floor(Date.now() / 1000) - 300, alive_at: Math.floor(Date.now() / 1000) - 300, by_peer: true } },
    { ...fiche('c2', 'logiciel', 'Suite Pro 2026 activée', 2026, 'Version complète', 3 * GB, {}, 'Lancez setup.exe.'), publisher_name: 'Free_Soft', publisher_fingerprint: 'F7EE', publisher_rank: 'pieges' },
);
// Doublons : la même œuvre en d'autres versions (répartition dans la grille).
LISTINGS.splice(1, 0, { ...LISTINGS[0], id: 'a1b'.padEnd(32, '0') });
LISTINGS.splice(3, 0, { ...LISTINGS[0], id: 'a1c'.padEnd(32, '0') });


/** Aperçu de « Générer un .torrent » : début de la fausse récupération. */
const previewExports = {};
let myReview = null;
function previewReviews() {
    const now = Math.floor(Date.now() / 1000);
    const items = [
        { author: 'c'.repeat(64), author_name: 'Bruno', author_fingerprint: '7D10', rating: 5, text: 'Très belle copie, sous-titres FR propres et bien synchronisés.', written_at: now - 3 * 86400, mine: false },
        { author: 'd'.repeat(64), author_name: 'Chloé', author_fingerprint: 'A3B9', rating: 3, text: 'Image correcte, mais le son est seulement en stéréo.', written_at: now - 9 * 86400, mine: false },
    ];
    const all = myReview ? [myReview, ...items] : items;
    const stars = [0, 0, 0, 0, 0];
    all.forEach((r) => { stars[r.rating - 1] += 1; });
    const average = all.reduce((sum, r) => sum + r.rating, 0) / all.length;
    return { target: 'ab'.repeat(20), can_review: true, rating: { average, count: all.length }, stars, mine: myReview, items };
}
const chNow = () => Math.floor(Date.now() / 1000);
let libraryConfig = { enabled: true, model: 'plex', root: '', templates: {}, server: { enabled: false, kind: 'jellyfin', url: '', token: '' } };
const LIBRARY_DEFAULTS = { films: 'Vidéos/Films/{Titre} ({Année})', series: 'Vidéos/Séries/{Série}/Saison {S}', musique: 'Musique/{Artiste}/{Album} ({Année})', livres: 'Livres/{Auteur}', programmes: 'Programmes/{Titre}' };
function libraryView(draft = libraryConfig) {
    const tpl = (g) => (draft.model === 'perso' && draft.templates[g]) || (draft.model === 'kodi' && g === 'series' ? 'Vidéos/Séries/{Série}/Season {S}' : LIBRARY_DEFAULTS[g]);
    const fill = (s) => s.replace('{Titre}', 'Nosferatu').replace('{Série}', 'Pioneer One').replace('{S}', '1').replace('{Année}', '1922').replace('{Artiste}', 'Nine Inch Nails').replace('{Album}', 'Ghosts I-IV').replace('{Auteur}', 'Victor Hugo');
    const ex = {
        films: ['Nosferatu.1922.1080p.BluRay.x264-GRP.mkv', ['Nosferatu (1922).mkv']],
        series: ['Pioneer.One.S01E03.720p.WEB.x264-GRP.mkv', ['Pioneer One - S01E03.mkv', 'Pioneer One - S01E03.fr.srt']],
        musique: ['Nine Inch Nails - Ghosts I-IV (2008) [FLAC]', ['01 - 1 Ghosts I.flac', 'cover.jpg']],
        livres: ['Victor Hugo - Les Misérables.epub', ['Victor Hugo - Les Misérables.epub']],
        programmes: ['Blender-4.3-linux-x64', ['blender', 'README.txt']],
    };
    return {
        config: draft, has_token: false, root: draft.root || '/home/alice/Téléchargements/Médiathèque',
        examples: Object.keys(ex).map((g) => ({ group: g, template: tpl(g), source: ex[g][0], result: ex[g][1].map((f) => `${fill(tpl(g))}/${f}`) })),
    };
}
const alerts = [
    { id: 1, words: 'dune 4k', category: 'film', quality: '2160p', publishers: 'tous', at: 0, seen_at: 0, notified_at: 0, last_hit: chNow() - 1200, fresh: 2 },
    { id: 2, words: "baldur's gate 3", category: 'jeu', quality: null, publishers: 'sans_douteux', at: 0, seen_at: 0, notified_at: 0, last_hit: null, fresh: 0 },
    { id: 3, words: 'brandon sanderson', category: 'livre', quality: null, publishers: 'tous', at: 0, seen_at: 0, notified_at: 0, last_hit: chNow() - 90000, fresh: 1 },
];
let channels = [
    { publisher: 'c'.repeat(64), name: 'Lecteur_77', fingerprint: 'E41B', at: chNow() - 30 * 86400, notify: true, seen_at: chNow() - 86400, notified_at: chNow() - 7200, fiches: 128, last_added: chNow() - 7200 },
    { publisher: 'd'.repeat(64), name: 'CinéPhil', fingerprint: 'A07C', at: chNow() - 9 * 86400, notify: false, seen_at: chNow(), notified_at: chNow(), fiches: 64, last_added: chNow() - 86400 },
];

const torrents = [
    { id: 'dd8255ecdc7ca55fb0bbf81323d87062db1f6d1c', name: 'Big Buck Bunny', state: 'actif', progress: 0.42, downloaded_bytes: 116 * MB, uploaded_bytes: 54 * MB, total_bytes: 276 * MB, download_bps: 2.4 * MB, upload_bps: 310 * 1024, eta_secs: 0, error: null, folder: settings.download_dir, peers: 4, peers_seen: 11, seeders: 2, availability: 'verifie', problem: null, missing_bytes: null },
    { id: '7d3f5a6e1b4a9f0d2e3b4a5f6e7d8c9b0a998877', name: 'Tears of Steel', state: 'metadonnees', progress: 0, downloaded_bytes: 0, uploaded_bytes: 0, total_bytes: 0, download_bps: 0, upload_bps: 0, eta_secs: null, error: null, folder: '', peers: 0, peers_seen: 0, seeders: 0, availability: 'aucun', problem: null, missing_bytes: null, entraide: { demandes: 12, partageurs: 0, le: 0 } },
    { id: '8e4a6b7f2c5b0a1e3f4c5b6a7f8e9d0c1b009988', name: 'Caminandes', state: 'actif', progress: 0, downloaded_bytes: 0, uploaded_bytes: 0, total_bytes: 240 * MB, download_bps: 0, upload_bps: 0, eta_secs: null, error: null, folder: settings.download_dir, peers: 0, peers_seen: 3, seeders: 0, availability: 'vus', problem: null, missing_bytes: null, entraide: { demandes: 9, partageurs: 1, le: 0 } },
    { id: 'c9e15763f722f23e98a29decdfae341b98d53056', name: 'Cosmos Laundromat', state: 'actif', progress: 0, downloaded_bytes: 0, uploaded_bytes: 0, total_bytes: 900 * MB, download_bps: 0, upload_bps: 0, eta_secs: null, error: null, folder: settings.download_dir, peers: 0, peers_seen: 6, seeders: 0, availability: 'vus', problem: 'pairs_injoignables', missing_bytes: null },
    { id: '4a0c2f3b8e1d6c7a9b0e1f2d3c4b5a6978877665', name: 'Elephants Dream', state: 'disque', progress: 0.1, downloaded_bytes: 70 * MB, uploaded_bytes: 0, total_bytes: 700 * MB, download_bps: 0, upload_bps: 0, eta_secs: null, error: null, folder: settings.download_dir, peers: 0, peers_seen: 0, seeders: 0, availability: 'aucun', problem: 'espace_disque', missing_bytes: 420 * MB },
    { id: '5b1d3e4c9f2e7d8b0c1f2e3d4c5b6a7988776655', name: 'Spring', state: 'file', progress: 0, downloaded_bytes: 0, uploaded_bytes: 0, total_bytes: 450 * MB, download_bps: 0, upload_bps: 0, eta_secs: null, error: null, folder: settings.download_dir, peers: 0, peers_seen: 0, seeders: 0, availability: 'aucun', problem: null, missing_bytes: null },
    { id: '6c2e4f5d0a3f8e9c1d2a3f4e5d6c7b8a99887766', name: 'Film.Exemple.2024.1080p', state: 'pause', progress: 0.01, downloaded_bytes: 9 * MB, uploaded_bytes: 0, total_bytes: 1.4 * GB, download_bps: 0, upload_bps: 0, eta_secs: null, error: null, folder: settings.download_dir, peers: 0, peers_seen: 5, seeders: 0, availability: 'aucun', problem: null, missing_bytes: null, executables: { names: ['Film.Exemple.2024.1080p/Codec-Setup.exe', 'Film.Exemple.2024.1080p/Lire le film.lnk'], total: 2, category: 'film', unexpected: true, auto_paused: true } },
    { id: '08ada5a7a6183aae1e09d831df6748d566095a10', name: 'Sintel', state: 'termine', progress: 1, downloaded_bytes: 1.1 * GB, uploaded_bytes: 1.3 * GB, total_bytes: 1.1 * GB, download_bps: 0, upload_bps: 120 * 1024, eta_secs: null, error: null, folder: settings.download_dir, peers: 1, peers_seen: 3, seeders: 0, availability: 'complet', problem: null, missing_bytes: null, seed: { days: 7, until: null, finished_at: Math.floor(Date.now() / 1000) - 2 * 86400, deadline: Math.floor(Date.now() / 1000) + 5 * 86400, ended: false } },
];

function tick() {
    for (const t of torrents) {
        if (t.state === 'actif' && t.download_bps > 0) {
            t.progress = Math.min(1, t.progress + 0.004);
            if (t.progress >= 1) { t.state = 'termine'; t.download_bps = 0; }
        }
        t.downloaded_bytes = Math.round(t.progress * t.total_bytes);
        t.eta_secs = t.state === 'actif' && t.download_bps > 0 ? Math.round((t.total_bytes - t.downloaded_bytes) / t.download_bps) : null;
    }
}

const maj = {
    build: 1764868800, commit: '3614893a1b2c', platform: 'linux-x86_64', enabled: true, creator: false,
    self_update: true, state: 'prete', message: 'Version 7c43686 prête : vérifiée, en attente de votre accord.', checked_at: 0, source: 'github', auto: false,
    latest: { build: 1764955200, commit: '7c43686d2e1f', published_at: 1764955200, notes: 'TMDB : une fiche refaite est de nouveau complétée', legacy: false },
    github: { build: 1764955200, commit: '7c43686d2e1f', published_at: 1764955200, notes: 'TMDB : une fiche refaite est de nouveau complétée', legacy: false },
    pending: { build: 1764955200, commit: '7c43686d2e1f', published_at: 1764955200, notes: 'TMDB : une fiche refaite est de nouveau complétée', legacy: false },
    checking: false, checks: 0, via: 'github', github_pause_until: 0,
};

/**
 * `?maj=` : ce que trouve le bouton « Rechercher une mise à jour » dans
 * l'aperçu (a_jour, nouvelle, erreur, pause). Sans ce paramètre, une
 * version attend déjà d'être installée.
 */
const updateScenario = params.get('maj');
if (updateScenario) {
    Object.assign(maj, {
        state: 'a_jour', message: '', pending: null, checked_at: Math.floor(Date.now() / 1000) - 7 * 60,
        latest: { ...maj.latest, build: maj.build, commit: maj.commit, notes: '' }, github: null,
    });
    if (updateScenario === 'pause') maj.github_pause_until = Math.floor(Date.now() / 1000) + 23 * 3600;
}

function updateCheck() {
    maj.checking = true;
    setTimeout(() => {
        const now = Math.floor(Date.now() / 1000);
        Object.assign(maj, { checking: false, checks: maj.checks + 1, checked_at: now, via: 'github', state: 'a_jour', message: '' });
        if (updateScenario === 'nouvelle') {
            const next = { build: now - 3600, commit: '7c43686d2e1f', published_at: now - 3600, notes: 'Mises à jour : GitHub vérifié toutes les 10 minutes\nNouvelle carte « Rechercher une mise à jour »', legacy: false };
            Object.assign(maj, { latest: next, github: next, pending: next, state: 'prete' });
        } else if (updateScenario === 'erreur') {
            Object.assign(maj, { via: '', state: 'erreur', message: 'GitHub ne répond pas (délai dépassé).' });
        } else if (updateScenario === 'pause') {
            // GitHub muet une 2e fois : pause de 24 h, les autres Veldra répondent.
            Object.assign(maj, { via: 'pair', state: 'erreur', message: 'GitHub ne répond pas (délai dépassé).', github_pause_until: now + 24 * 3600 });
        }
    }, 2200);
    return { ...maj };
}

/** Fin de chaque étape d'une recherche suivie, en ms (aperçu `?recherche=lente`). */
const PREVIEW_STEPS = [400, 1900, 2600, 3600];
const previewSteps = new Map();
function previewStep(id) {
    const start = previewSteps.get(id);
    if (start === undefined) return { etape: null };
    const spent = Date.now() - start;
    const done = PREVIEW_STEPS.filter((end) => end <= spent);
    return {
        etape: done.length,
        durees_ms: done.map((end, i) => end - (PREVIEW_STEPS[i - 1] ?? 0)),
        fini: done.length === PREVIEW_STEPS.length,
    };
}

const commands = {
    catalogue_step: ({ id }) => previewStep(id),
    ...shopCommands,
    ...seedboxCommands,
    ...torznabCommands,
    ...serverCommands,
    ...homeCommands,
    auth_state: () => ({ session, profiles: profiles.map(({ pseudo, fingerprint: f }) => ({ pseudo, fingerprint: f })) }),
    check_pseudo: ({ pseudo }) => {
        if (pseudo.length < 3 || pseudo.length > 24) throw 'Le pseudo doit contenir entre 3 et 24 caractères.';
        if (!/^[\p{L}\p{N}][\p{L}\p{N}_.-]*[\p{L}\p{N}]$/u.test(pseudo)) throw 'Le pseudo ne peut contenir que des lettres, des chiffres et les signes _ - .';
        if (profiles.some((p) => normalize(p.pseudo) === normalize(pseudo) && p.pseudo !== session?.pseudo)) throw 'Ce pseudo est déjà utilisé.';
        return null;
    },
    register: ({ pseudo, password, acceptTerms }) => {
        commands.check_pseudo({ pseudo });
        if (!acceptTerms) throw 'Il faut cocher la case pour créer un compte.';
        if (password.length < 10) throw 'Le mot de passe doit contenir au moins 10 caractères.';
        const p = { pseudo, password, fingerprint: fingerprint() };
        profiles.push(p);
        session = { pseudo, fingerprint: p.fingerprint };
        return session;
    },
    login: ({ pseudo, password, remember }) => {
        const p = profiles.find((x) => normalize(x.pseudo) === normalize(pseudo));
        if (!p || p.password !== password) throw 'Pseudo ou mot de passe incorrect.';
        remembered = remember;
        session = { pseudo: p.pseudo, fingerprint: p.fingerprint };
        return session;
    },
    logout: () => { session = null; remembered = false; },
    network_status: () => ({ state: 'connecte', dht_nodes: 214, dht_size: 9_800_000, peers: 3, online: 2, firewalled: true, download_bps: 2.4 * MB, upload_bps: 430 * 1024, uptime_secs: 3725, version: '0.1.0', upnp: settings.network.upnp ? 'ouvert' : 'desactive', wanted_shares: settings.shares.length ? 1 : 0, iroh_peers: 4, iroh_relayed: 1, iroh_relay: false }),

    account_info: () => ({ ...session, public_key: 'c0ffee'.repeat(10) + 'beef', remembered }),
    rename_pseudo: ({ newPseudo, password }) => {
        const p = profiles.find((x) => x.pseudo === session.pseudo);
        if (p.password !== password) throw 'Mot de passe actuel incorrect.';
        commands.check_pseudo({ pseudo: newPseudo });
        p.pseudo = newPseudo;
        session = { ...session, pseudo: newPseudo };
        return session;
    },
    change_password: ({ current, newPassword }) => {
        const p = profiles.find((x) => x.pseudo === session.pseudo);
        if (p.password !== current) throw 'Mot de passe actuel incorrect.';
        p.password = newPassword;
    },
    set_remember: ({ enabled }) => { remembered = enabled; },
    delete_account: ({ password }) => {
        const i = profiles.findIndex((x) => x.pseudo === session.pseudo);
        if (profiles[i].password !== password) throw 'Mot de passe actuel incorrect.';
        profiles.splice(i, 1);
        session = null;
    },
    // Sauvegarde du profil : l'aperçu fait semblant d'écrire et de relire le fichier.
    backup_export: ({ accountPassword }) => {
        const p = profiles.find((x) => x.pseudo === session.pseudo);
        if (p.password !== accountPassword) throw 'Mot de passe actuel incorrect.';
        return `/home/moi/veldra-mesh-${session.pseudo}.veldra`;
    },
    backup_pick: () => '/home/moi/veldra-mesh-Alice.veldra',
    backup_restore: ({ password, parts }) => {
        if (password !== 'sauvegarde-secrete') throw 'Mot de passe de la sauvegarde incorrect, ou fichier abîmé.';
        return { pseudo: parts.account ? 'Alice' : null, settings: parts.settings, secrets: parts.secrets ? 2 : 0, display: {} };
    },

    // Aperçu : trois Veldra répondent, rien de neuf à ajouter.
    // `?recherche=lente` : ce PC met 0,9 s, les autres Veldra 6 s.
    catalogue_remote_search: () => new Promise((done) => setTimeout(() => done({ asked: 3, answered: 3, added: 0 }), slowSearch ? 6000 : 600)),
    catalogue_search: async ({ query: q }) => {
        // « Charger plus » suivi : étapes simulées (voir `catalogue_step`).
        if (q.suivi) {
            previewSteps.set(q.suivi, Date.now());
            if (slowSearch) await new Promise((done) => setTimeout(done, PREVIEW_STEPS.at(-1)));
        } else if (slowSearch && q.limit > 1) await new Promise((done) => setTimeout(done, 900));
        const words = q.query.toLowerCase().split(/\s+/).filter(Boolean);
        const hidden = { pieges: ['pieges'], douteux: ['pieges', 'douteux'] }[settings.hide_publishers] ?? [];
        const base = (settings.sources.archive_org ? LISTINGS : []).filter((f) => !hidden.includes(f.publisher_rank)).filter((f) =>
            words.every((w) => `${f.title} ${f.subtitle} ${f.description}`.toLowerCase().includes(w))
            && (!q.year_min || f.year >= q.year_min) && (!q.year_max || f.year <= q.year_max));
        const counts = Object.entries(base.reduce((acc, f) => ({ ...acc, [f.category]: (acc[f.category] ?? 0) + 1 }), {}));
        const inCat = base.filter((f) => (!q.category || f.category === q.category) && (!q.ids || q.ids.includes(f.id)));
        const genreOf = (f) => GENRES[f.id.slice(0, 2)] ?? [];
        const genres = q.category ? Object.entries(inCat.flatMap(genreOf).reduce((acc, g) => ({ ...acc, [g]: (acc[g] ?? 0) + 1 }), {})) : [];
        const items = inCat.filter((f) => !q.genre || genreOf(f).includes(q.genre))
            .filter((f, i) => !q.publisher_keys?.length || i % 3 === q.publisher_keys.length % 3);
        const sorters = { titre: (a, b) => a.title.localeCompare(b.title), annee: (a, b) => b.year - a.year, taille: (a, b) => b.size_bytes - a.size_bytes };
        if (sorters[q.sort]) items.sort(sorters[q.sort]);
        // Partageurs douteux : après tous les autres, comme le service.
        items.sort((a, b) => Number(Boolean(a.publisher_rank)) - Number(Boolean(b.publisher_rank)));
        const eps = [{ season: 3, episode: null, complete: true }, { season: 1, episode: 5, complete: false }, { season: null, episode: null, complete: true }];
        const variants = ['1080p · MULTI · BluRay · x265', '720p · VOSTFR · WEB', '4K · VFF · WEB · HDR', null];
        const ratings = [{ average: 4.4, count: 12 }, null, { average: 3, count: 2 }];
        const withEp = (f, i) => ({ ...(f.category === 'serie' ? { ...f, episode: eps[i % eps.length] } : f), variant: variants[i % variants.length], genres: genreOf(f), rating: ratings[i % ratings.length] ?? undefined, copies: f.category === 'film' && i % 4 === 0 ? 3 : undefined });
        return { total: items.length, counts, genres, items: items.slice(q.offset, q.offset + q.limit).map(withEp), suggestion: items.length === 0 && words.length ? LISTINGS[0].title : undefined };
    },
    catalogue_copies: ({ id }) => {
        const f = LISTINGS.find((x) => x.id === id);
        if (!f || f.category !== 'film') return [];
        const others = LISTINGS.filter((x) => x.category === 'film' && x.id !== id).slice(0, 2);
        return [
            { id: others[0]?.id ?? id, publisher_name: 'Archive.org', publisher_fingerprint: '5FDA', origin: 'archive', size_bytes: f.size_bytes, peers: 38, rank: 'fiable', chosen: true },
            { id, publisher_name: f.publisher_name, publisher_fingerprint: f.publisher_fingerprint ?? 'E41B', origin: 'pair', size_bytes: f.size_bytes, peers: 0, rank: 'pieges', chosen: false },
            { id: others[1]?.id ?? id, publisher_name: 'CinéPhil', publisher_fingerprint: 'A07C', origin: 'pair', size_bytes: f.size_bytes, peers: 7, rank: 'neutre', chosen: false },
        ];
    },
    catalogue_listing: ({ id }) => {
        const f = LISTINGS.find((x) => x.id === id);
        const keys = { film: ['realisation', 'duree'], serie: ['saison', 'episodes'], musique: ['artiste', 'pistes'], livre: ['auteur', 'format'], document: ['format'], logiciel: ['version', 'systemes'], jeu: ['studio'], image: ['nombre'] };
        // Nosferatu : torrent piégé (un .exe), pour l'alerte des exécutables.
        const magnet = f.id === LISTINGS[0].id ? 'magnet:?xt=urn:btih:6c2e4f5d0a3f8e9c1d2a3f4e5d6c7b8a99887766&dn=Exemple' : f.magnet;
        return { ...f, magnet, work: f.category === 'serie' ? 'tv:39350' : null, detail_keys: keys[f.category] ?? [], ...listingExtra(f) };
    },
    // Notes et avis : une fiche déjà notée par deux personnes.
    listing_reviews: () => previewReviews(),
    listing_review_write: ({ rating, text, pseudo }) => {
        myReview = { author: 'a'.repeat(64), author_name: pseudo || 'Anonyme', author_fingerprint: '4F2A', rating, text, written_at: Math.floor(Date.now() / 1000), mine: true };
        return previewReviews();
    },
    listing_review_withdraw: () => {
        myReview = null;
        return previewReviews();
    },
    catalogue_listing_recheck: async ({ id }) => {
        await new Promise((resolve) => { setTimeout(resolve, 1500); });
        const now = Math.floor(Date.now() / 1000);
        if (id.startsWith('d1') || id.startsWith('d2')) return { health: { peers: 14, checked_at: now, alive_at: now }, hidden: false };
        return { health: { peers: 0, checked_at: Math.floor(Date.now() / 1000), alive_at: 0 }, hidden: true };
    },
    catalogue_torrent: ({ hash }) => {
        if (hash !== torrents[0]?.id) throw 'Aucune fiche pour ce téléchargement.';
        return { id: LISTINGS[0].id };
    },
    catalogue_image: () => ({ image_hex: null }),
    trailer_open: () => null,
    catalogue_sources: () => ({
        import: { running: false, imported: 0, last_error: null, finished_at: Math.floor(Date.now() / 1000) },
        used_bytes: 48 * MB,
        max_mb: 600 * 1024,
        counts: Object.fromEntries([['archive', settings.sources.archive_org ? LISTINGS.length : 0], ...settings.sources.custom.map((c) => [c.id, 0])]),
    }),
    catalogue_import: () => ({}),
    catalogue_masked: () => [{ publisher: 'b'.repeat(64), publisher_name: 'Spammeur', publisher_fingerprint: '9C1E', at: Math.floor(Date.now() / 1000) - 86400 }],
    catalogue_mask: () => ({ removed: 3 }),
    catalogue_unmask: () => ({ found: true }),
    // Chaînes suivies : deux partageurs déjà suivis.
    library_get: () => libraryView(),
    library_set: ({ config }) => { libraryConfig = structuredClone(config); return libraryView(); },
    library_preview: ({ config }) => libraryView(config),
    library_organize_all: () => ({ torrents: 2, outcome: { linked: 5, already: 0, failed: [] } }),
    library_test_server: () => ({}),
    stats: ({ days }) => {
        const today = Math.floor(Date.now() / 86400000);
        const n = days || 120;
        const list = Array.from({ length: n }, (_, i) => {
            const x = Math.sin(i * 1.7) * 0.5 + 0.5;
            const y = Math.cos(i * 1.3) * 0.5 + 0.5;
            return { up: Math.round((1 + x * 5) * 7e8), down: Math.round((0.5 + y * 4) * 6e8), seed_secs: 3600 * (6 + Math.round(x * 14)) };
        });
        const sum = (k) => list.reduce((a, d) => a + d[k], 0);
        const up = sum('up');
        const top = [['Big Buck Bunny', 0.43], ['Pioneer One S01', 0.28], ['Ghosts I-IV', 0.11], ['Blender 4.3', 0.09]];
        return { first_day: today - n + 1, days: list, up, down: sum('down'), seed_secs: sum('seed_secs'), since_day: today - 120,
            top: top.map(([name, part], i) => ({ id: String(i), name, up: Math.round(up * part), down: 0 })) };
    },
    alerts_list: () => ({ items: alerts, max: 50 }),
    alert_add: ({ words, category, quality, publishers }) => {
        if (words.trim().length < 2) throw 'Indiquez au moins un mot de deux lettres.';
        const a = { id: alerts.length + 1, words: words.trim(), category, quality, publishers, at: chNow(), seen_at: chNow(), notified_at: chNow(), last_hit: null, fresh: 0 };
        alerts.push(a);
        return a;
    },
    alert_update: ({ id, words, category, quality, publishers }) => {
        Object.assign(alerts.find((a) => a.id === id), { words, category, quality, publishers });
        return {};
    },
    alert_remove: ({ id }) => {
        alerts.splice(alerts.findIndex((a) => a.id === id), 1);
        return { found: true };
    },
    alerts_seen: ({ id }) => {
        alerts.filter((a) => id === null || a.id === id).forEach((a) => { a.fresh = 0; });
        return {};
    },
    channels_list: () => ({ items: channels.map((c) => ({ ...c, fresh: c.seen_at < chNow() - 3600 ? 3 : 0 })) }),
    channel_follow: ({ publisher, name }) => {
        if (!channels.some((c) => c.publisher === publisher)) channels.push({ publisher, name, fingerprint: publisher.slice(0, 4).toUpperCase(), at: chNow(), notify: true, seen_at: chNow(), notified_at: chNow(), fiches: 12, last_added: chNow() - 7200 });
        return {};
    },
    channel_unfollow: ({ publisher }) => { channels = channels.filter((c) => c.publisher !== publisher); return { found: true }; },
    channel_notify: ({ publisher, on }) => { channels.find((c) => c.publisher === publisher).notify = on; return {}; },
    channels_seen: ({ publisher }) => { channels.filter((c) => !publisher || c.publisher === publisher).forEach((c) => { c.seen_at = chNow(); }); return {}; },
    catalogue_enrich: () => ({}),
    catalogue_proposals: () => [
        { kind: 'archive', name: 'Films noirs', value: 'film_noir', category: 'film', by: ['bob', 'carla', 'dan'] },
        { kind: 'rss', name: 'Distributions Linux', value: 'https://exemple.org/linux.xml', category: 'logiciel', by: ['eve'] },
    ].filter((p) => !settings.sources.custom.some((c) => c.value === p.value)),
    shares_list: () => settings.shares.map((s, i) => (i === 0
        ? { path: s.path, status: 'preparation', total_bytes: 6.6 * GB, done_bytes: 4.3 * GB, error: null }
        : i === 2 ? { path: s.path, status: 'erreur', info_hash: '', total_bytes: 0, error: 'lecture impossible : accès refusé' }
        : { path: s.path, status: 'partage', info_hash: String(i).padStart(40, '0'), total_bytes: (1.1 + i * 0.7) * GB, error: null, wanted: i === 1, info: { year: 1990 + i * 3 }, media: i === 1 ? SHARE_MEDIA : {} })),

    torrents_list: () => { tick(); decorate(torrents); return torrents; },
    torrents_health: () => ({
        listening: true, port: settings.network.torrent_port, free_bytes: 2.3 * GB, reserve_bytes: settings.disk_reserve_gb * GB,
        disk_low: false, max_active: settings.max_active_downloads, active: 2, queued: 1, waiting_disk: 1,
        partial_bytes: 186 * MB, engine_bytes: 3.4 * MB,
    }),
    torrent_add: ({ magnet }) => {
        const hash = /xt=urn:btih:([0-9a-f]{40})/i.exec(magnet)?.[1]?.toLowerCase();
        if (!hash) throw "Ce n'est pas un lien magnet valide.";
        const name = new URLSearchParams(magnet.split('?')[1]).get('dn') ?? 'Récupération des informations…';
        if (!torrents.some((t) => t.id === hash)) torrents.unshift({ id: hash, name, state: 'metadonnees', progress: 0, downloaded_bytes: 0, uploaded_bytes: 0, total_bytes: 0, download_bps: 0, upload_bps: 0, eta_secs: null, error: null, folder: '' });
        return { id: hash };
    },
    // Aperçu : une seconde de « récupération », puis enregistré.
    torrent_file: ({ magnet }) => {
        if (!/xt=urn:btih:[0-9a-f]{40}/i.test(magnet)) return { state: 'erreur', code: 'lien', detail: '' };
        previewExports[magnet] ??= Date.now();
        if (Date.now() - previewExports[magnet] < 1000) return { state: 'recherche' };
        delete previewExports[magnet];
        return { state: 'enregistre', path: '~/Téléchargements/apercu.torrent' };
    },
    // Aperçu : une seconde de recherche ; « Exemple » contient un .exe.
    torrent_contents: ({ magnet }) => {
        if (!/xt=urn:btih:[0-9a-f]{40}/i.test(magnet)) return { state: 'erreur', code: 'lien', detail: '' };
        previewExports[`c${magnet}`] ??= Date.now();
        if (Date.now() - previewExports[`c${magnet}`] < 1000) return { state: 'recherche' };
        delete previewExports[`c${magnet}`];
        return /setup|exemple/i.test(magnet)
            ? { state: 'pret', name: 'Exemple', files: 3, names: ['Exemple/Setup.exe'], total: 1 }
            : { state: 'pret', name: 'Film', files: 2, names: [], total: 0 };
    },
    subtitles_search: ({ query, lang }) => {
        if (!keys.opensubtitles) throw 'no_key';
        return [1, 2, 3].map((n) => ({ file_id: 900 + n, name: `${query.replace(/ /g, '.')}.${lang}.${n === 1 ? 'WEB' : n === 2 ? 'BluRay' : 'HI'}.srt`, language: lang, downloads: 1200 / n, hearing_impaired: n === 3 }));
    },
    subtitles_download: ({ fileId }) => ({
        name: `opensubtitles-${fileId}.srt`, remaining: 17,
        text: '1\n00:00:00,500 --> 00:00:03,500\nSous-titre d\'OpenSubtitles (aperçu).\n\n2\n00:00:04,000 --> 00:00:07,000\n<i>Rien n\'est exécuté.</i>\n',
    }),
    torrent_seed_time: ({ id, days, until }) => {
        const item = torrents.find((t) => t.id === id);
        const finished = item.seed?.finished_at ?? (item.progress >= 1 ? Math.floor(Date.now() / 1000) - 3600 : null);
        item.seed = days || until ? {
            days, until, finished_at: finished, ended: false,
            deadline: until ?? (finished ? finished + days * 86400 : null),
        } : null;
        if (item.state === 'partage_fini') item.state = 'termine';
        return {};
    },
    torrent_action: ({ id, action }) => {
        const i = torrents.findIndex((t) => t.id === id);
        if (action === 'pause') torrents[i].state = 'pause';
        else if (action === 'reprendre' && torrents[i].state === 'partage_fini') {
            torrents[i].state = 'termine';
            torrents[i].seed = { ...torrents[i].seed, ended: false, finished_at: Math.floor(Date.now() / 1000), deadline: Math.floor(Date.now() / 1000) + (torrents[i].seed.days ?? 1) * 86400 };
        } else if (action === 'reprendre') torrents[i].state = 'actif';
        else torrents.splice(i, 1);
        return {};
    },

    settings_get: () => settings,
    settings_put: ({ settings: next }) => {
        settings = { ...next, cache_limit_mb: Math.min(600 * 1024, Math.max(400, next.cache_limit_mb)) };
        return settings;
    },
    fullscreen_mode: () => null,
    fullscreen_leave: () => null,
    pick_folder: () => '/home/alice/Vidéos',
    pick_torrent_file: () => '/home/alice/Téléchargements/Vidéos.torrent',
    shares_torrent_private: ({ path }) => ({ private: /priv/i.test(path) }),
    shares_analyse: () => {
        const G = 1024 ** 3;
        const T = '/home/alice/Vidéos/';
        const item = (path, category, gb, files = 2, videos = 1, torrent = null, dir = true) => ({
            path, name: path.split('/').pop(), category, bytes: gb * G, files, videos, dir, torrent,
        });
        const near = (file, state, found, total) => ({ file: T + file, state, found, total });
        return {
            ms: 870,
            done: true,
            described: 11,
            items: [
                item('Films/Anatomie.d.une.chute.2023.1080p.WEB', 'film', 6.3),
                item('Films/Dune.Part.Two.2024.MULTi.2160p.WEB-DL', 'film', 18.4, 3, 1, near('Films/Dune.Part.Two.2024.MULTi.2160p.WEB-DL.torrent', 'ok', 3, 3)),
                item('Films/Interstellar.2014.MULTi.1080p.BluRay', 'film', 14, 4, 1, near('Films/Interstellar.2014.MULTi.1080p.BluRay.torrent', 'different', 0, 4)),
                item('Films/Le.Comte.de.Monte-Cristo.2024.1080p.mkv', 'film', 9.8, 1, 1, near('Films/Le.Comte.de.Monte-Cristo.2024.1080p.torrent', 'ok', 1, 1), false),
                item('Films/2023/Oppenheimer.2023.FRENCH.1080p.BluRay.x264', 'film', 12.1, 2, 1, near('Films/2023/Oppenheimer.torrent', 'non-verifie', 0, 2)),
                item('Séries/Arcane.S01-S02.VOSTFR.1080p', 'serie', 31, 18, 18),
                item('Séries/Fallout.S02.MULTi.1080p.WEB', 'serie', 22.7, 8, 8, near('Séries/Fallout.S02.MULTi.1080p.WEB/Fallout.S02.torrent', 'partiel', 7, 8)),
                item('Séries/Shogun.2024.S01.FRENCH.720p', 'serie', 9.2, 10, 10),
                item('Jeux/Hades.II.v1.0-FitGirl', 'jeu', 9.1, 42, 0),
                item('Musique/Michel Sardou - Best Of', 'musique', 0.6, 22, 0),
                item('Pack effets', 'autre', 1.2, 30, 0),
            ],
        };
    },
    shares_associate: ({ torrents }) => torrents.map(({ file, item }) => {
        const name = file.split('/').pop().replace(/\.torrent$/, '');
        if (item) return { torrent: file, name, item, how: 'manuel', found: 4, total: 4 };
        if (/arcane/i.test(name)) return { torrent: file, name, item: 'Séries/Arcane.S01-S02.VOSTFR.1080p', how: 'fichiers', found: 18, total: 18 };
        if (/shogun/i.test(name)) return { torrent: file, name, item: 'Séries/Shogun.2024.S01.FRENCH.720p', how: 'nom', found: 9, total: 10 };
        return { torrent: file, name, how: '', found: 0, total: 3 };
    }),
    pick_torrent_files: () => ['/home/alice/Téléchargements/Arcane S1-S2 [Team].torrent', '/home/alice/Téléchargements/Shogun.2024.S01.FRENCH.720p.torrent', '/home/alice/Téléchargements/album-inconnu.torrent'],
    shares_torrents: ({ path }) => (path.endsWith('Vidéos') ? ['/home/alice/Téléchargements/Vidéos.torrent'] : []),
    open_folder: () => null,
    open_wireguard_download: () => null,
    set_autostart: () => null,
    service_restart: () => ({}),
    firewall_state: () => ({ kind: 'ufw', active: true }),
    firewall_allow: () => null,
    interface_get: () => interfacePrefs,
    notif_link_take: () => null,
    calendar_month: ({ month, sources }) => {
        const d = (n) => `${month}-${String(n).padStart(2, '0')}`;
        const all = [
            { source: 'tmdb', kind: 'film', date: d(3), title: 'Le Grand Voyage', detail: '' },
            { source: 'tmdb', kind: 'film', date: d(17), title: 'Nuit polaire', detail: '' },
            { source: 'tvmaze', kind: 'serie', date: d(5), title: 'Lupin', detail: 'S04' },
            { source: 'tvmaze', kind: 'serie', date: d(17), title: 'Les Rivières', detail: 'S01' },
            { source: 'igdb', kind: 'jeu', date: d(10), title: 'Horizon Nord', detail: 'PC, PS5' },
            { source: 'musicbrainz', kind: 'musique', date: d(12), title: 'Lumières', detail: 'Artiste libre' },
        ];
        return {
            events: calendarEvents.filter((e) => e.date.startsWith(month)),
            releases: all.filter((r) => sources.split(',').includes(r.source)),
            loading: [],
            errors: sources.includes('igdb') ? { igdb: 'clés IGDB absentes' } : {},
        };
    },
    weather: ({ city }) => ({
        place: { name: city, region: 'Île-de-France', country: 'France' },
        current: { temperature_2m: 7.4, apparent_temperature: 4.9, relative_humidity_2m: 81, weather_code: 3, wind_speed_10m: 14, is_day: 1 },
        daily: {
            time: [...Array(7)].map((_, i) => new Date(Date.now() + i * 864e5).toISOString().slice(0, 10)),
            weather_code: [3, 61, 2, 0, 71, 80, 1], temperature_2m_max: [8, 9, 7, 6, 3, 8, 10], temperature_2m_min: [3, 5, 2, 0, -2, 4, 5],
            precipitation_probability_max: [20, 80, 10, 0, 60, 70, 5],
        },
    }),
    update_pending: () => ({ pending: !updateScenario, current: 1, installed: 2 }),
    update_restart: () => location.reload(),
    pick_file: () => '/home/demo/Vidéos/Mon court métrage.mkv',
    maker_start: () => ({ running: true, done_bytes: 0, total_bytes: 700 * MB, result: null, error: null }),
    maker_status: () => ({ running: false, done_bytes: 700 * MB, total_bytes: 700 * MB, error: null, result: {
        name: 'Mon court métrage.mkv', file: '/home/demo/Téléchargements/Torrents créés/Mon court métrage.mkv.torrent', folder: '/home/demo/Téléchargements/Torrents créés',
        hash: 'a1b2c3d4e5f60718293a4b5c6d7e8f9012345678', size: 700 * MB, magnet: 'magnet:?xt=urn:btih:a1b2c3d4e5f60718293a4b5c6d7e8f9012345678&dn=Mon%20court%20m%C3%A9trage.mkv',
    } }),
    calendar_save: ({ event }) => {
        const saved = { ...event, id: event.id || Math.random().toString(16).slice(2) };
        calendarEvents = [...calendarEvents.filter((e) => e.id !== saved.id), saved];
        return saved;
    },
    calendar_delete: ({ id }) => { calendarEvents = calendarEvents.filter((e) => e.id !== id); return { ok: true }; },
    // Rescan complet simulé : 4 210 fiches, environ 35 par seconde.
    rescan_status: () => rescanState(),
    rescan_start: () => {
        const now = Math.floor(Date.now() / 1000);
        rescan = { started_at: now, total: 4210, cancelled: false, finished_at: null };
        return rescanState();
    },
    rescan_cancel: () => {
        if (rescan && !rescan.finished_at) Object.assign(rescan, { cancelled: true, finished_at: Math.floor(Date.now() / 1000) });
        return rescanState();
    },
    scan_status: () => {
        const now = Math.floor(Date.now() / 1000);
        const sc = (id, o) => ({ id, running: false, available: true, started_at: now - 600, finished_at: now - 60, seen: 0, updated: 0, current: '', error: '', ...o });
        return {
            import: { running: false, imported: 1268, last_error: null, finished_at: now - 3600 },
            sync: { next: now + 200, peers: 2 },
            scanners: [
                sc('tmdb', { running: true, seen: 412, updated: 287, current: 'NCIS S03 FRENCH 1080p' }),
                sc('tvmaze', { seen: 96, updated: 41 }),
                sc('musicbrainz', { seen: 38, updated: 30 }),
                sc('openlibrary', { seen: 12, updated: 9 }),
                sc('igdb', { available: false }),
            ],
            categories: [
                { category: 'film', total: 1847, with_image: 631, with_description: 640, waiting: 980 },
                { category: 'serie', total: 1430, with_image: 257, with_description: 262, waiting: 1100 },
                { category: 'musique', total: 210, with_image: 120, with_description: 15, waiting: 40 },
                { category: 'livre', total: 64, with_image: 40, with_description: 38, waiting: 10 },
                { category: 'jeu', total: 22, with_image: 0, with_description: 0, waiting: 22 },
            ],
        };
    },
    update_status: () => ({ ...maj, app_build: 1764868800 }),
    update_check: () => updateCheck(),
    update_set_source: ({ source }) => Object.assign(maj, {
        source,
        state: source === 'aucune' ? 'desactivees' : 'a_jour',
        github: source === 'github' ? maj.latest : null,
    }),
    update_set_auto: ({ auto }) => Object.assign(maj, { auto }),
    update_install: () => Object.assign(maj, { pending: null, state: 'installee', message: 'Version 7c43686 installée, redémarrage…' }),
    update_set_creator: () => Object.assign(maj, { creator: true }),
    update_forget_creator: () => Object.assign(maj, { creator: false }),
    update_countersign: () => Object.assign(maj, { latest: { ...maj.latest, legacy: true } }),
    app_restart: () => null,
    interface_set: ({ prefs }) => { interfacePrefs = prefs; return prefs; },
    api_keys: () => ['tmdb', 'acoustid', 'igdb_client_id', 'igdb_client_secret', 'google_books', 'opensubtitles'].map((id) => ({ id, hint: keys[id]?.slice(-4) ?? null })),
    api_key_set: ({ id, value }) => { if (value) keys[id] = value; else delete keys[id]; },
    api_key_test: ({ id }) => (keys[id] ?? '').length >= 16,
    key_helper_open: () => {
        throw new Error('Fenêtre TMDB : disponible dans l\'application seulement.');
    },

    messaging_heartbeat: () => ({ room: chatRoomOf(), me: ME }),
    mesh_relays: () => ({ relais: ['3fa94c0b1d2e7a65', 'c41e07b9a2d35f18'] }),
    messaging_people: () => PEOPLE.map((p) => ({ ...p, room: chatRoomOf(), local: false })),
    chat_messages: () => ({ room: chatRoomOf(), messages: chat }),
    chat_send: ({ text, replyTo, attachment }) => {
        const m = { ...message(ME, session?.pseudo ?? 'moi', text, replyTo), attachment: fakeAttachment(attachment) };
        chat.push(m);
        setTimeout(() => chat.push(message(PEOPLE[0].user, PEOPLE[0].pseudo, 'Bien reçu !', m.id)), 1500);
        return m;
    },
    // Salon d'une fiche : deux messages déjà là, une personne masquable.
    listing_chat: () => ({ room: 'ab'.repeat(20), me: ME, messages: listingChatMessages.filter((m) => !chatHidden.some((h) => h.user === m.from)) }),
    listing_chat_send: ({ text, replyTo }) => {
        const sent = { ...message(ME, session?.pseudo ?? 'moi', text, replyTo), room: 'ab'.repeat(20) };
        listingChatMessages.push(sent);
        return { room: sent.room, sent, messages: listingChatMessages.filter((m) => !chatHidden.some((h) => h.user === m.from)) };
    },
    chat_hidden: () => chatHidden,
    chat_hide: ({ user, pseudo }) => { chatHidden = [...chatHidden.filter((h) => h.user !== user), { user, pseudo, at: nowSecs() }]; return chatHidden; },
    chat_unhide: ({ user }) => { chatHidden = chatHidden.filter((h) => h.user !== user); return chatHidden; },
    // Comme l'application : les messages d'une personne bloquée, reçus après le blocage, sont refusés.
    direct_messages: ({ after }) => {
        const refused = (m) => chatHidden.some((h) => h.user === m.from && m.sent_at >= h.at);
        direct.splice(0, direct.length, ...direct.filter((m) => !refused(m)));
        return { me: ME, last: Math.max(after, ...direct.map((m) => m.row), 0), messages: direct.filter((m) => m.row > after) };
    },
    direct_forget: ({ rows }) => {
        direct.splice(0, direct.length, ...direct.filter((m) => !rows.includes(m.row)));
        return { effaces: rows.length };
    },
    vpn_status: () => ({ state: settings.network?.vpn_interface ? 'actif' : 'aucun', interface: settings.network?.vpn_interface ?? '', detected: true, cards: [{ name: 'wg0', vpn: true }, { name: 'enp3s0', vpn: false }, { name: 'wlan0', vpn: false }], tunnels: wgTunnels, wireguard: true, wireguard_missing: false,
        port_forward_enabled: settings.network?.vpn_port_forward !== false,
        gateway_setting: settings.network?.vpn_gateway ?? '',
        port_forward: !settings.network?.vpn_interface
            ? { state: 'sans_vpn', listening_port: 47813 }
            : settings.network?.vpn_port_forward === false
                ? { state: 'desactive', listening_port: 47813 }
                : { state: 'actif', port: 51234, listening_port: 51234, public_ip: '185.159.157.7', gateway: '10.2.0.1', renewed_secs_ago: 12, detail: '' } }),
    vpn_wireguard_import: () => { const tunnel = { interface: `vwg-fr-${wgTunnels.length + 12}`, endpoint: 'fr-12.protonvpn.net', active: false }; wgTunnels.push(tunnel); return tunnel; },
    vpn_wireguard_remove: ({ name }) => { wgTunnels = wgTunnels.filter((x) => x.interface !== name); return {}; },
    creator_write: () => ({}),
    creator_inbox: () => ({ creator: true, notes: [
        { id: 'a', text: 'Le filtre 4K ne trouve rien dans les séries.', images: [], version: '20261204', at: Math.floor(Date.now() / 1000) - 3600 },
        { id: 'b', text: 'Merci pour le suivi de séries, il est top !', images: [], version: '20261205', at: Math.floor(Date.now() / 1000) - 7200 },
        { id: 'c', text: 'Le plein écran se ferme quand je change de chaîne.', images: [], version: '20261206', at: Math.floor(Date.now() / 1000) - 86400 },
    ] }),
    direct_send: ({ to, text, replyTo, attachment }) => {
        const m = { ...message(ME, session?.pseudo ?? 'moi', text, replyTo), attachment: fakeAttachment(attachment), to, row: Math.max(0, ...direct.map((x) => x.row)) + 1 };
        direct.push(m);
        const who = PEOPLE.find((p) => p.user === to);
        if (who?.online) {
            setTimeout(() => direct.push({ ...message(to, who.pseudo, 'Merci, je regarde ça.', null), to: ME, row: Math.max(0, ...direct.map((x) => x.row)) + 1 }), 2000);
        }
        return m;
    },
};

const fakeAttachment = (a) => (a ? {
    kind: a.mime.startsWith('image/') ? 'image' : 'torrent', mime: a.mime,
    name: a.mime.startsWith('image/') ? a.name : `${a.name.replace(/\.torrent$/i, '')}.torrent`,
    size: Math.floor(a.data.length * 0.75), sha256: '0'.repeat(64), data: a.data,
} : null);
commands.torrent_preview = ({ data }) => {
    if (!atob(data).startsWith('d')) throw 'Ce fichier .torrent est illisible.';
    return { name: 'Big Buck Bunny', size: 276 * MB, files: 3, hash: 'dd8255ecdc7ca55fb0bbf81323d87062db1f6d1c', magnet: 'magnet:?xt=urn:btih:dd8255ecdc7ca55fb0bbf81323d87062db1f6d1c' };
};

// Messagerie factice : deux personnes en ligne, une hors ligne.
const ME = 'e1'.repeat(32);
const PEOPLE = [
    { user: '5a7b'.repeat(16), pseudo: 'Margaux', online: true },
    { user: '91c4'.repeat(16), pseudo: 'Tom_42', online: true },
    { user: '3e08'.repeat(16), pseudo: 'lucie.b', online: false },
];
const chatRoomOf = () => (interfacePrefs.locale ?? 'fr').split('-')[0];
const nowSecs = () => Math.floor(Date.now() / 1000);
const randomId = () => Array.from({ length: 32 }, () => Math.floor(Math.random() * 16).toString(16)).join('');
const message = (from, pseudo, text, replyTo, ago = 0) => ({ id: randomId(), from, pseudo, text, sent_at: nowSecs() - ago, reply_to: replyTo ?? null });
let chatHidden = [];
const listingChatMessages = [
    message(PEOPLE[0].user, PEOPLE[0].pseudo, 'Quelqu\'un a des sous-titres FR synchronisés pour cette version ?', null, 2 * 86400),
    message(PEOPLE[1].user, PEOPLE[1].pseudo, 'Oui, ceux de la VOSTFR WEB collent parfaitement, aucun décalage.', null, 86400),
];
const chat = [
    message(PEOPLE[1].user, 'Tom_42', 'Salut tout le monde ! Quelqu’un a déjà essayé la collection Prelinger ?', null, 1800),
    message(PEOPLE[0].user, 'Margaux', 'Oui, il y a de vraies pépites. Je partage aussi des concerts libres.', null, 1500),
    message(PEOPLE[0].user, 'Margaux', 'Regardez dans Musique > Concerts.', null, 1440),
];
chat.push(message(PEOPLE[1].user, 'Tom_42', 'Merci, je télécharge ça ce soir.', chat[1].id, 600));
const direct = [
    { ...message(PEOPLE[0].user, 'Margaux', 'Coucou ! Tu peux remettre en partage le concert de jeudi ?', null, 3600), to: ME, row: 1 },
];

decorate(torrents);
Object.assign(commands, mediaCommands(torrents));

export const previewBackend = {
    mediaUrl: (id, index) => mediaUrl(torrents, id, index),
    async call(command, args) {
        await new Promise((r) => setTimeout(r, 120));
        return commands[command](args);
    },
};
