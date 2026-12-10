/**
 * Catalogue cards: poster (generated or listing image), title,
 * version and info marks, deferred image loading, and
 * spreading of duplicates in the grid.
 */
import { api } from './api.js';
import { t } from './i18n.js';
import { el, formatBytes, icon } from './ui.js';
import { ratingBadge } from './listing-reviews.js';

export const CATEGORIES = ['film', 'serie', 'musique', 'livre', 'document', 'logiciel', 'jeu', 'image', 'autre'];
/** Two versions of the same work are separated by at least this many cards. */
const SPACING = 30;
/** Cards kept at most for the next page (see `spread`). */
const WAITING_MAX = 8;

/**
 * Spreads the cards: a work already shown among the last `SPACING`
 * waits its turn. `memo` keeps, from one page to the next, the
 * last works shown and those that are waiting; `last` empties the wait
 * (last page: everything is shown, even too close).
 */
export function spread(items, memo, last) {
    const out = [];
    const queue = [...memo.waiting, ...items];
    memo.waiting = [];
    const place = (item) => {
        out.push(item);
        memo.recent.push(workKey(item));
        if (memo.recent.length > SPACING) memo.recent.shift();
    };
    let progress = true;
    while (queue.length && progress) {
        progress = false;
        for (let i = 0; i < queue.length; i += 1) {
            if (memo.recent.includes(workKey(queue[i]))) continue;
            place(queue.splice(i, 1)[0]);
            progress = true;
            break;
        }
    }
    // At most WAITING_MAX cards wait for the next page; the others
    // are shown right away, even too close: a page made mostly
    // of versions of the same work (XXX, classics) otherwise showed only
    // about ten cards, and "Load more" added none.
    if (last) queue.forEach(place);
    else {
        queue.splice(WAITING_MAX).forEach(place);
        memo.waiting = queue;
    }
    return out;
}

/** The same work: same title (without accents or punctuation), same year, same episode. */
function workKey(item) {
    const title = item.title.normalize('NFD').replace(/[\u0300-\u036f]/g, '').toLowerCase().replace(/[^a-z0-9]+/g, ' ').trim();
    const ep = item.episode ? `${item.episode.season ?? ''}x${item.episode.episode ?? ''}` : '';
    return `${item.category}|${title}|${item.year ?? ''}|${ep}`;
}

/** Generated poster (category color and icon) or listing image. */
export function poster(category, title, imageHex) {
    const node = el('div', { class: 'poster', dataset: { category } },
        icon(`cat-${CATEGORIES.includes(category) ? category : 'autre'}`, 'poster__icon'),
        el('span', { class: 'poster__initials', text: title }));
    if (imageHex) setImage(node, imageHex);
    return node;
}

/** Adds the image once decoded: no empty poster or flash on screen. */
export function setImage(posterNode, imageHex) {
    const src = imageDataUrl(imageHex);
    if (!src) return;
    const img = el('img', { class: 'poster__img', alt: '', decoding: 'async' });
    img.src = src;
    img.decode()
        .then(() => posterNode.append(img))
        .catch(() => { /* unreadable image: generated poster kept */ });
}

/**
 * Loads a poster's image when it nears the screen, four at a
 * time at most: a fast scroll does not fire hundreds of calls.
 * A poster that left the screen before its turn waits for the next pass.
 */
export function lazyImages(root) {
    const queue = new Set();
    let running = 0;
    const pump = () => {
        while (running < 4 && queue.size) {
            const node = queue.values().next().value;
            queue.delete(node);
            observer.unobserve(node);
            running += 1;
            api.catalogueImage(node.dataset.listingId)
                .then((r) => { if (r.image_hex) setImage(node, r.image_hex); })
                .catch(() => { /* generated poster kept */ })
                .finally(() => { running -= 1; pump(); });
        }
    };
    const observer = new IntersectionObserver((entries) => {
        for (const entry of entries) {
            if (entry.isIntersecting) queue.add(entry.target);
            else queue.delete(entry.target);
        }
        pump();
    }, { root, rootMargin: '400px 0px' });
    return observer;
}

export function card(item, onOpen, images) {
    const meta = [item.subtitle, item.year].filter(Boolean).join(' · ') || t(`category.${item.category}`);
    const art = poster(item.category, item.title, null);
    if (item.has_image) {
        art.dataset.listingId = item.id;
        images.observe(art);
    }
    return el('button', { class: 'poster-card', type: 'button', onclick: onOpen, dataset: { listingId: item.id } },
        art,
        el('span', { class: 'poster-card__info' },
            el('span', { class: 'poster-card__title', text: item.title }),
            el('span', { class: 'poster-card__tags' },
                episodeBadge(item.episode),
                item.variant && el('span', { class: 'variant-badge', text: item.variant, title: item.variant }),
                item.copies > 1 && el('span', { class: 'copies-badge', text: `×${item.copies}`, title: t('copies.badge', { n: item.copies }) }),
                ratingBadge(item.rating),
                rankBadge(item.publisher_rank)),
            el('span', { class: 'poster-card__meta', text: meta }),
            el('span', { class: 'poster-card__extra' },
                item.size_bytes > 0 && el('span', { text: formatBytes(item.size_bytes) }),
                el('span', { text: `${item.publisher_name} · ${item.publisher_fingerprint}` }),
                originLabel(item.origin) && el('span', { text: originLabel(item.origin) }))));
}

/** Poorly rated sharer (reputation, #29): "Dubious sharer", "Traps reported". */
export function rankBadge(rank) {
    if (rank !== 'douteux' && rank !== 'pieges') return null;
    return el('span', {
        class: `rank-badge rank-badge--${rank}`,
        text: t(`rep.badge.${rank}`),
        title: t(`rep.help.${rank}`),
    });
}

/** Series: "S03E05 · Episode", "S03 · Complete" (whole season) or "Complete series". */
export function episodeBadge(ep) {
    if (!ep) return null;
    const pad = (n) => String(n).padStart(2, '0');
    let text;
    if (ep.season && ep.episode) text = `S${pad(ep.season)}E${pad(ep.episode)} · ${t('episode.single')}`;
    else if (ep.season) text = `S${pad(ep.season)} · ${t('episode.complete')}`;
    else if (ep.episode) text = `${t('episode.episode', { n: ep.episode })}`;
    else text = t('episode.integral');
    return el('span', { class: `episode-badge episode-badge--${ep.complete ? 'complete' : 'single'}`, text });
}

/** Where the listing comes from on this PC (never sent to peers). */
export function originLabel(origin) {
    if (['archive', 'pair', 'moi'].includes(origin)) return t(`origin.${origin}`);
    return origin ? t('origin.custom') : null;
}

/** Only JPEG, PNG and WebP are displayed, recognized by their first bytes. */
/** Value of each hexadecimal digit, indexed by character code. */
const HEX = (() => {
    const table = new Uint8Array(128);
    for (let i = 0; i < 16; i += 1) {
        table['0123456789abcdef'.charCodeAt(i)] = i;
        table['0123456789ABCDEF'.charCodeAt(i)] = i;
    }
    return table;
})();
const CHUNK = 0x8000;

/** data: address of an image in hexadecimal (JPEG, PNG or WebP), otherwise null. */
export function imageDataUrl(hex) {
    if (!/^[0-9a-f]+$/i.test(hex) || hex.length % 2) return null;
    const head = hex.slice(0, 8).toLowerCase();
    const type = head.startsWith('ffd8ff') ? 'image/jpeg'
        : head === '89504e47' ? 'image/png'
        : head === '52494646' ? 'image/webp'
        : null;
    if (!type) return null;
    // Fast conversion (a poster is often 100 KB): digit table,
    // then text assembled in blocks rather than byte by byte.
    const bytes = new Uint8Array(hex.length / 2);
    for (let i = 0, j = 0; i < bytes.length; i += 1, j += 2) {
        bytes[i] = (HEX[hex.charCodeAt(j)] << 4) | HEX[hex.charCodeAt(j + 1)];
    }
    const parts = [];
    for (let i = 0; i < bytes.length; i += CHUNK) {
        parts.push(String.fromCharCode.apply(null, bytes.subarray(i, i + CHUNK)));
    }
    return `data:${type};base64,${btoa(parts.join(''))}`;
}
