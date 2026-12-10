/**
 * Fake service of the browser preview: notifications, series tracking,
 * seasons to complete, sharing goals, duplicates and requests.
 */
const now = () => Math.floor(Date.now() / 1000);
const GB = 1024 ** 3;
const id32 = (s) => s.padEnd(32, '0');

let notices = [
    { id: 3, at: now() - 120, kind: 'episode', vars: { title: 'Pioneer One', episode: 'S01E04' }, link: `fiche:${id32('a5')}`, read: false },
    { id: 2, at: now() - 3600, kind: 'demande_dispo', vars: { title: 'Sintel' }, link: `fiche:${id32('a4')}`, read: false },
    { id: 1, at: now() - 86_400, kind: 'objectif', vars: { name: 'Big Buck Bunny 1080p' }, link: 'app:goals', read: true },
];
const show = (extra) => ({
    overview: "Après la chute d'un satellite, un agent fédéral enquête sur un mystérieux cosmonaute venu du passé.",
    genres: ['Drame', 'Science-Fiction'], status: 'en_cours', network: 'Vodo', rating: 7.4,
    first_year: 2010, last_year: 2024,
    last: { season: 1, episode: 4, name: 'Le retour', date: '2024-06-01' },
    next: { season: 2, episode: 1, name: 'Nouveau départ', date: new Date(Date.now() + 3 * 86_400_000).toISOString().slice(0, 10) },
    seasons: [{ number: 1, name: 'Saison 1', episodes: 6, year: 2010 }, { number: 2, name: 'Saison 2', episodes: 2, year: 2024 }],
    ...extra,
});
let follows = [
    { work: 'tv:39350', title: 'Pioneer One', cover: id32('a5'), quality: '1080p', auto: true, fresh: 1, torrents: 4, latest: { episode: 'S01E04', fiche: id32('a5') }, show: show() },
    { work: 'tv:39351', title: 'Elephants Dream', cover: null, quality: '', auto: false, fresh: 0, torrents: 2, latest: { episode: 'S01E02', fiche: id32('a4') }, show: show({ status: 'terminee', next: null, rating: 6.8, genres: ['Animation'] }) },
    { work: 'tv:39352', title: 'Cosmos Laundromat', cover: null, quality: '720p', auto: false, fresh: 0, torrents: 1, latest: null, show: null },
];
let rules = { target: { ratio: 1.5, hours: 0 }, action: 'notifier' };
const goalItems = [
    { id: 'dd8255ecdc7ca55fb0bbf81323d87062db1f6d1c', name: 'Big Buck Bunny 1080p', total_bytes: 0.9 * GB, uploaded_bytes: 1.5 * GB, seeded_secs: 41_000, own_target: false, reached: true, seeding: true },
    { id: '08ada5a7a6183aae1e09d831df6748d566095a10', name: 'Sintel 4K', total_bytes: 2.1 * GB, uploaded_bytes: 0.7 * GB, seeded_secs: 9000, own_target: false, reached: false, seeding: true },
];
let wishes = [
    { work: 'movie:10378', kind: 'movie', tmdb: 10378, title: 'Big Buck Bunny', year: 2008, poster_hex: null, by: ['Margaux', 'Tom_42', 'lucie.b'], mine: false, requested_at: now() - 7200, available: null },
    { work: 'tv:1', kind: 'tv', tmdb: 1, title: 'Pioneer One', year: 2010, poster_hex: null, by: ['Tom_42'], mine: true, requested_at: now() - 3600, available: id32('a5') },
];

export const homeCommands = {
    notifications: () => ({ items: notices, unread: notices.filter((n) => !n.read).length }),
    notifications_read: () => { notices = notices.map((n) => ({ ...n, read: true })); return {}; },
    notifications_remove: ({ id }) => { notices = id === null ? [] : notices.filter((n) => n.id !== id); return {}; },

    follows_list: () => ({ items: follows, suggested: [{ work: 'tv:42', title: 'Elephants Dream', cover: null }] }),
    follow_add: ({ work, title }) => {
        if (!follows.some((f) => f.work === work)) follows.push({ work, title, cover: null, quality: '', auto: false, fresh: 0, torrents: 1, latest: null });
        return {};
    },
    follow_set: ({ work, quality, auto }) => { follows = follows.map((f) => (f.work === work ? { ...f, quality, auto } : f)); return {}; },
    follow_remove: ({ work }) => { follows = follows.filter((f) => f.work !== work); return {}; },
    follows_seen: () => { follows = follows.map((f) => ({ ...f, fresh: 0 })); return {}; },
    follow_backdrop: () => ({ image_hex: null }),
    follows_seasons: () => follows.map((f) => ({
        work: f.work, title: f.title, cover: f.cover, missing: 3, available: 2,
        seasons: [
            { season: 1, total: 6, have: [1, 2, 3], available: [{ episode: 4, fiche: id32('a5') }, { episode: 5, fiche: id32('a5') }], pack: id32('a5'), missing: [6] },
            { season: 2, total: 2, have: [], available: [], pack: null, missing: [1, 2] },
        ],
    })),

    goals_get: () => ({
        rules,
        items: goalItems.map((i) => {
            const ratio = i.uploaded_bytes / i.total_bytes;
            return { ...i, ratio, target: rules.target, progress: Math.min(1, ratio / (rules.target.ratio || 1)) };
        }),
    }),
    goals_set: ({ rules: next }) => { rules = next; return {}; },
    goal_set: () => ({}),

    duplicates: () => [{
        title: 'Sintel', reclaimable_bytes: 1.1 * GB,
        items: [
            { kind: 'telechargement', id: 'a'.repeat(40), name: 'Sintel.2010.2160p', size_bytes: 2.1 * GB, folder: '/home/alice/Téléchargements' },
            { kind: 'partage', id: 'b'.repeat(40), name: 'Sintel 1080p', size_bytes: 1.1 * GB, folder: '/home/alice/Vidéos/Sintel' },
        ],
    }],
    duplicates_of: ({ id }) => (id === id32('a4') ? [{ kind: 'partage', id: 'b'.repeat(40), name: 'Sintel 1080p', size_bytes: 1.1 * GB, folder: '' }] : []),

    wishes_list: () => wishes,
    wishes_search: ({ query }) => [
        { kind: 'movie', tmdb: 10378, title: `${query} (film)`, year: 2008, overview: 'Un lapin géant face à trois rongeurs farceurs.', poster_hex: null },
        { kind: 'tv', tmdb: 77, title: `${query} (série)`, year: 2019, overview: '', poster_hex: null },
    ],
    wish_add: ({ kind, tmdb }) => {
        const work = `${kind}:${tmdb}`;
        const found = wishes.find((w) => w.work === work);
        if (found) found.mine = true;
        else wishes.unshift({ work, kind, tmdb, title: 'Nouvelle demande', year: 2024, poster_hex: null, by: ['moi'], mine: true, requested_at: now(), available: null });
        return wishes;
    },
    wish_withdraw: ({ work }) => { wishes = wishes.filter((w) => !(w.work === work && w.mine && w.by.length === 1)); return {}; },
};
