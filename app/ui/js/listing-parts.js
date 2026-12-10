/**
 * Blocs de la fiche du catalogue (mise en page « tableau de bord ») :
 * santé et sources, partageur, avis, NFO, version et genres. Un bloc sans
 * donnée n'est pas affiché. Tout texte venu du réseau passe par `el()`.
 */
import { originLabel } from './catalogue-cards.js';
import { locale, t } from './i18n.js';
import { el, icon } from './ui.js';

const nf = (n) => Number(n).toLocaleString(locale());
/** Barre de largeur donnée (CSSOM : la CSP refuse les attributs style). */
const bar = (cls, pct) => {
    const node = el('span', { class: cls });
    node.style.width = `${Math.max(0, Math.min(100, Math.round(pct)))}%`;
    return node;
};

/** « il y a 5 min », « il y a 3 h », « il y a 2 j ». */
export function ago(ts) {
    const s = Math.max(0, Math.floor(Date.now() / 1000) - ts);
    if (s < 3600) return t('listing.agoMin', { n: Math.max(1, Math.round(s / 60)) });
    if (s < 86400) return t('listing.agoHour', { n: Math.round(s / 3600) });
    return t('listing.agoDay', { n: Math.round(s / 86400) });
}

/** Sources web (ws=) et trackers (tr=) écrits dans le lien magnet. */
export function magnetSources(magnet) {
    const out = { web: [], trackers: [] };
    if (!magnet) return out;
    const host = (u) => { try { return new URL(u).host; } catch { return null; } };
    const params = new URLSearchParams(magnet.split('?')[1] ?? '');
    for (const ws of params.getAll('ws')) { const h = host(ws); if (h && !out.web.includes(h)) out.web.push(h); }
    for (const tr of params.getAll('tr')) { const h = host(tr); if (h && !out.trackers.includes(h)) out.trackers.push(h); }
    return out;
}

/**
 * État de santé : « bonne » (10 sources et plus), « faible », « aucune »,
 * « serveur » pour Archive.org, toujours servi par ses serveurs, « pair »
 * quand seul un autre Veldra l'a vue vivante, ou « inconnue » quand ce PC
 * ne l'a pas encore relevée (fiche arrivée récemment d'un autre partageur).
 * Le nombre de sources relevé par un autre Veldra compte comme le nôtre
 * (`h.by_peer`, voir `catalogue::health` côté service).
 */
export function healthState(f) {
    const h = f.health;
    const web = magnetSources(f.magnet).web.length > 0;
    if (!h) {
        if (f.origin === 'archive' || web) return { tone: 'ok', key: 'serveur' };
        return healthCheckable(f) ? { tone: 'muted', key: 'inconnue' } : null;
    }
    // Nombre annoncé par un autre Veldra, pas encore mesuré par ce PC :
    // affiché comme tel, jamais comme une santé « bonne ».
    if (h.by_peer && h.peers > 0) return { tone: 'muted', key: 'annoncee' };
    if (h.peers >= 10) return { tone: 'ok', key: 'bonne' };
    if (h.peers === 0 && !(h.checked_at > 0) && h.alive_at > 0) return { tone: 'ok', key: 'pair' };
    if (h.peers > 0) return { tone: 'warn', key: 'faible' };
    if (f.origin === 'archive' || web) return { tone: 'ok', key: 'serveur' };
    return { tone: 'bad', key: 'aucune' };
}

/**
 * Ce PC peut-il chercher le torrent sur le DHT ? Jamais pour ses propres
 * fiches ni les fiches taguées « prive » (le service refuse aussi).
 */
export function healthCheckable(f) {
    return f.origin !== 'moi' && !(f.tags ?? []).includes('prive') && /xt=urn:btih:/i.test(f.magnet ?? '');
}

/** Relevé local à lancer tout seul à l'ouverture : aucun relevé de ce PC. */
export function needsLocalCheck(f) {
    const h = f.health;
    return healthCheckable(f) && (!h || h.by_peer || !(h.checked_at > 0));
}

/** Pastille courte pour l'en-tête : « ● 37 sources ». */
export function healthPill(f) {
    const state = healthState(f);
    if (!state) return null;
    const n = f.health?.peers > 0 ? nf(f.health.peers) : null;
    const text = n === null ? t(`listing.health.${state.key}`)
        : t(f.health.by_peer ? 'listing.sourcesByPeer' : 'listing.sources', { n });
    return el('span', { class: `fp-pill fp-pill--${state.tone}` }, el('span', { class: 'fp-dot' }), text);
}

/** Santé : état, jauge, et la liste des sources (pairs, sources web, trackers). */
export function healthBlock(f) {
    const state = healthState(f);
    if (!state) return null;
    const h = f.health;
    const { web, trackers } = magnetSources(f.magnet);
    const line = (iconName, label, value, cls = '') => el('li', {},
        icon(iconName, 'icon--sm'), el('span', { text: label }), el('b', { class: cls, text: value }));
    const sources = [
        line('users', t('listing.dhtPeers'), h ? nf(h.peers) : '—'),
        ...web.map((w) => line('globe', t('listing.webSource', { host: w }), t('listing.ok'), 'fp-ok')),
        ...trackers.slice(0, 4).map((tr) => line('server', tr, '')),
    ];
    if (trackers.length > 4) sources.push(el('li', { class: 'fp-muted', text: t('listing.moreTrackers', { n: trackers.length - 4 }) }));
    return el('section', { class: `fp-health fp-health--${state.tone}` },
        el('div', { class: 'fp-health__head' },
            el('span', { class: 'fp-health__label' }, el('span', { class: 'fp-dot' }), t(`listing.health.${state.key}`)),
            h?.checked_at > 0 && el('span', { class: 'fp-muted', text: t(h.by_peer ? 'listing.checkedByPeer' : 'listing.checked', { when: ago(h.checked_at) }) })),
        h && !h.by_peer && el('div', { class: 'fp-meter' }, bar('fp-meter__bar', Math.min(1, h.peers / 20) * 100)),
        h?.alive_at > 0 && h.peers === 0 && el('p', { class: 'fp-muted fp-small', text: t('listing.lastAlive', { when: ago(h.alive_at) }) }),
        el('ul', { class: 'fp-sources' }, sources));
}

export function avatar(name, cls = '') {
    return el('span', { class: `fp-avatar ${cls}`, text: (name || '?').slice(0, 1).toUpperCase() });
}

const RANK = { fiable: 'ok', neutre: 'muted', nouveau: 'muted', douteux: 'warn', pieges: 'bad' };

/** « Partageur fiable · noté par 12 personnes ». */
function reputationLabel(r) {
    if (!r?.rank || !RANK[r.rank]) return null;
    const who = r.reviewers > 0 ? ` · ${t('rep.reviewers', { n: nf(r.reviewers) })}` : '';
    return `${t(`rep.rank.${r.rank}`)}${who}`;
}

/** Partageur : pseudo, empreinte, provenance, réputation quand elle existe. */
export function publisherBlock(f, mask) {
    const r = f.reputation && { ...f.reputation, label: reputationLabel(f.reputation) };
    const tone = RANK[r?.rank] ?? 'muted';
    return el('section', { class: 'fp-publisher' },
        el('div', { class: 'fp-publisher__who' },
            avatar(f.publisher_name),
            el('div', {},
                el('strong', { text: f.publisher_name }),
                el('span', { class: 'fp-muted', text: ` · ${f.publisher_fingerprint}` }),
                r?.label
                    ? el('div', { class: `fp-rank fp-rank--${tone}`, title: t(`rep.help.${r.rank}`) }, icon('shield', 'icon--sm'), r.label)
                    : originLabel(f.origin) && el('div', { class: 'fp-muted fp-small', text: originLabel(f.origin) }))),
        mask);
}

/** NFO en police à chasse fixe (dessins ASCII gardés). */
export function nfoBlock(f) {
    if (!f.nfo) return null;
    return el('pre', { class: 'fp-nfo', text: f.nfo });
}

/** Version (« 1080p · MULTI ») et genres. */
export function variantTags(f) {
    const v = (f.variant ?? '').split('·').map((s) => s.trim()).filter(Boolean);
    if (!v.length) return null;
    return el('div', { class: 'fp-variant' }, v.map((x) => el('span', { class: 'fp-tag fp-tag--accent', text: x })));
}

export function genreTags(f) {
    const g = f.genres ?? [];
    if (!g.length) return null;
    return el('div', { class: 'fp-genres' }, g.map((x) => el('span', { class: 'fp-tag', text: t(`genre.${x}`) })));
}
