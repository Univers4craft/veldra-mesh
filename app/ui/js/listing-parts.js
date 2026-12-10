/**
 * Blocks of the catalogue listing ("dashboard" layout):
 * health and sources, sharer, reviews, NFO, version and genres. A block without
 * data is not displayed. Any text coming from the network goes through `el()`.
 */
import { originLabel } from './catalogue-cards.js';
import { locale, t } from './i18n.js';
import { el, icon } from './ui.js';

const nf = (n) => Number(n).toLocaleString(locale());
/** Bar of a given width (CSSOM: the CSP refuses style attributes). */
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

/** Web sources (ws=) and trackers (tr=) written in the magnet link. */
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
 * Health state: "good" (10 sources or more), "weak", "none",
 * "server" for Archive.org, always served by its servers, "peer"
 * when only another Veldra has seen it alive, or "unknown" when this PC
 * has not measured it yet (listing recently arrived from another sharer).
 * The number of sources measured by another Veldra counts like ours
 * (`h.by_peer`, see `catalogue::health` on the service side).
 */
export function healthState(f) {
    const h = f.health;
    const web = magnetSources(f.magnet).web.length > 0;
    if (!h) {
        if (f.origin === 'archive' || web) return { tone: 'ok', key: 'serveur' };
        return healthCheckable(f) ? { tone: 'muted', key: 'inconnue' } : null;
    }
    // Number announced by another Veldra, not yet measured by this PC:
    // displayed as such, never as "good" health.
    if (h.by_peer && h.peers > 0) return { tone: 'muted', key: 'annoncee' };
    if (h.peers >= 10) return { tone: 'ok', key: 'bonne' };
    if (h.peers === 0 && !(h.checked_at > 0) && h.alive_at > 0) return { tone: 'ok', key: 'pair' };
    if (h.peers > 0) return { tone: 'warn', key: 'faible' };
    if (f.origin === 'archive' || web) return { tone: 'ok', key: 'serveur' };
    return { tone: 'bad', key: 'aucune' };
}

/**
 * Can this PC look for the torrent on the DHT? Never for its own
 * listings or listings tagged "private" (the service refuses too).
 */
export function healthCheckable(f) {
    return f.origin !== 'moi' && !(f.tags ?? []).includes('prive') && /xt=urn:btih:/i.test(f.magnet ?? '');
}

/** Local check to launch on its own on opening: no check from this PC. */
export function needsLocalCheck(f) {
    const h = f.health;
    return healthCheckable(f) && (!h || h.by_peer || !(h.checked_at > 0));
}

/** Short badge for the header: "● 37 sources". */
export function healthPill(f) {
    const state = healthState(f);
    if (!state) return null;
    const n = f.health?.peers > 0 ? nf(f.health.peers) : null;
    const text = n === null ? t(`listing.health.${state.key}`)
        : t(f.health.by_peer ? 'listing.sourcesByPeer' : 'listing.sources', { n });
    return el('span', { class: `fp-pill fp-pill--${state.tone}` }, el('span', { class: 'fp-dot' }), text);
}

/** Health: state, gauge, and the list of sources (peers, web sources, trackers). */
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

/** "Reliable sharer · rated by 12 people". */
function reputationLabel(r) {
    if (!r?.rank || !RANK[r.rank]) return null;
    const who = r.reviewers > 0 ? ` · ${t('rep.reviewers', { n: nf(r.reviewers) })}` : '';
    return `${t(`rep.rank.${r.rank}`)}${who}`;
}

/** Sharer: username, fingerprint, origin, reputation when it exists. */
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

/** NFO in a fixed-width font (ASCII art kept). */
export function nfoBlock(f) {
    if (!f.nfo) return null;
    return el('pre', { class: 'fp-nfo', text: f.nfo });
}

/** Version ("1080p · MULTI") and genres. */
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
