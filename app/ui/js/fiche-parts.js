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
    if (s < 3600) return t('fiche.agoMin', { n: Math.max(1, Math.round(s / 60)) });
    if (s < 86400) return t('fiche.agoHour', { n: Math.round(s / 3600) });
    return t('fiche.agoDay', { n: Math.round(s / 86400) });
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
 * ou « serveur » pour Archive.org, toujours servi par ses serveurs.
 */
export function healthState(f) {
    const h = f.health;
    const web = magnetSources(f.magnet).web.length > 0;
    if (!h) return f.origin === 'archive' || web ? { tone: 'ok', key: 'serveur' } : null;
    if (h.peers >= 10) return { tone: 'ok', key: 'bonne' };
    if (h.peers > 0) return { tone: 'warn', key: 'faible' };
    if (f.origin === 'archive' || web) return { tone: 'ok', key: 'serveur' };
    return { tone: 'bad', key: 'aucune' };
}

/** Pastille courte pour l'en-tête : « ● 37 sources ». */
export function healthPill(f) {
    const state = healthState(f);
    if (!state) return null;
    const text = f.health?.peers > 0 ? t('fiche.sources', { n: nf(f.health.peers) }) : t(`fiche.health.${state.key}`);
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
        line('users', t('fiche.dhtPeers'), h ? nf(h.peers) : '—'),
        ...web.map((w) => line('globe', t('fiche.webSource', { host: w }), t('fiche.ok'), 'fp-ok')),
        ...trackers.slice(0, 4).map((tr) => line('server', tr, '')),
    ];
    if (trackers.length > 4) sources.push(el('li', { class: 'fp-muted', text: t('fiche.moreTrackers', { n: trackers.length - 4 }) }));
    return el('section', { class: `fp-health fp-health--${state.tone}` },
        el('div', { class: 'fp-health__head' },
            el('span', { class: 'fp-health__label' }, el('span', { class: 'fp-dot' }), t(`fiche.health.${state.key}`)),
            h?.checked_at > 0 && el('span', { class: 'fp-muted', text: t('fiche.checked', { when: ago(h.checked_at) }) })),
        h && el('div', { class: 'fp-meter' }, bar('fp-meter__bar', Math.min(1, h.peers / 20) * 100)),
        h?.alive_at > 0 && h.peers === 0 && el('p', { class: 'fp-muted fp-small', text: t('fiche.lastAlive', { when: ago(h.alive_at) }) }),
        el('ul', { class: 'fp-sources' }, sources));
}

export function avatar(name, cls = '') {
    return el('span', { class: `fp-avatar ${cls}`, text: (name || '?').slice(0, 1).toUpperCase() });
}

/** Niveau de réputation calculé par le service (#29) : couleur et libellé. */
const LEVEL = {
    piege: ['bad', 'rep.level.piege'],
    douteux: ['warn', 'rep.level.douteux'],
    nouveau: ['muted', 'rep.new'],
    etabli: ['ok', 'rep.settled'],
};

/** Partageur : pseudo, empreinte, provenance, réputation quand elle existe. */
export function publisherBlock(f, mask) {
    const [tone, key] = LEVEL[f.reputation?.level] ?? ['muted', null];
    const r = key ? { label: t(key) } : null;
    return el('section', { class: 'fp-publisher' },
        el('div', { class: 'fp-publisher__who' },
            avatar(f.publisher_name),
            el('div', {},
                el('strong', { text: f.publisher_name }),
                el('span', { class: 'fp-muted', text: ` · ${f.publisher_fingerprint}` }),
                r?.label
                    ? el('div', { class: `fp-rank fp-rank--${tone}` }, icon('shield', 'icon--sm'), r.label)
                    : originLabel(f.origin) && el('div', { class: 'fp-muted fp-small', text: originLabel(f.origin) }))),
        mask);
}

export function stars(note, cls = '') {
    const full = Math.round(note);
    return el('span', { class: `fp-stars ${cls}`, role: 'img', 'aria-label': t('fiche.stars', { n: note }) },
        ...[1, 2, 3, 4, 5].map((i) => el('span', { class: i <= full ? 'is-on' : '', text: '★' })));
}

/** Avis (quand le service en donne) : note moyenne, répartition, derniers avis. */
export function reviewsBlock(f, limit = 2) {
    const r = f.reviews;
    if (!r?.count) return null;
    const max = Math.max(1, ...r.dist);
    return el('div', { class: 'fp-reviews' },
        el('div', { class: 'fp-rating' },
            el('div', { class: 'fp-rating__big' },
                el('strong', { text: r.average.toLocaleString(locale(), { maximumFractionDigits: 1 }) }),
                stars(r.average), el('span', { class: 'fp-muted', text: t('fiche.reviewsCount', { n: nf(r.count) }) })),
            el('div', { class: 'fp-rating__dist' }, ...[5, 4, 3, 2, 1].map((n) => el('div', { class: 'fp-rating__row' },
                el('span', { text: String(n) }),
                el('span', { class: 'fp-rating__track' }, bar('', (r.dist[n - 1] / max) * 100)),
                el('span', { class: 'fp-muted', text: nf(r.dist[n - 1]) }))))),
        el('ul', { class: 'fp-review-list' }, (r.items ?? []).slice(0, limit).map((rv) => el('li', { class: 'fp-review' },
            avatar(rv.author, 'fp-avatar--sm'),
            el('div', {},
                el('div', { class: 'fp-review__head' },
                    el('strong', { text: rv.author }), stars(rv.note, 'fp-stars--sm'),
                    rv.at && el('span', { class: 'fp-muted fp-review__when', text: ago(rv.at) })),
                rv.text && el('p', { text: rv.text }))))));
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
