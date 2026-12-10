/**
 * Cartes du catalogue : affiche (générée ou image de la fiche), titre,
 * marques de version et infos, chargement différé des images, et
 * répartition des doublons dans la grille.
 */
import { api } from './api.js';
import { t } from './i18n.js';
import { el, formatBytes, icon } from './ui.js';
import { ratingBadge } from './listing-reviews.js';

export const CATEGORIES = ['film', 'serie', 'musique', 'livre', 'document', 'logiciel', 'jeu', 'image', 'autre'];
/** Deux versions d'une même œuvre sont séparées par au moins ce nombre de cartes. */
const SPACING = 30;
/** Cartes gardées au plus pour la page suivante (voir `spread`). */
const WAITING_MAX = 8;

/**
 * Répartit les cartes : une œuvre déjà montrée parmi les `SPACING`
 * dernières attend son tour. `memo` garde, d'une page à l'autre, les
 * dernières œuvres montrées et celles qui attendent ; `last` vide l'attente
 * (dernière page : tout est montré, même trop près).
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
    // Au plus WAITING_MAX cartes attendent la page suivante ; les autres
    // sont montrées tout de suite, même trop près : une page faite surtout
    // de versions d'une même œuvre (XXX, classiques) n'affichait sinon
    // qu'une dizaine de cartes, et « Charger plus » n'en ajoutait aucune.
    if (last) queue.forEach(place);
    else {
        queue.splice(WAITING_MAX).forEach(place);
        memo.waiting = queue;
    }
    return out;
}

/** Une même œuvre : même titre (sans accents ni ponctuation), même année, même épisode. */
function workKey(item) {
    const title = item.title.normalize('NFD').replace(/[\u0300-\u036f]/g, '').toLowerCase().replace(/[^a-z0-9]+/g, ' ').trim();
    const ep = item.episode ? `${item.episode.season ?? ''}x${item.episode.episode ?? ''}` : '';
    return `${item.category}|${title}|${item.year ?? ''}|${ep}`;
}

/** Affiche générée (couleur et icône de la catégorie) ou image de la fiche. */
export function poster(category, title, imageHex) {
    const node = el('div', { class: 'poster', dataset: { category } },
        icon(`cat-${CATEGORIES.includes(category) ? category : 'autre'}`, 'poster__icon'),
        el('span', { class: 'poster__initials', text: title }));
    if (imageHex) setImage(node, imageHex);
    return node;
}

/** Ajoute l'image une fois décodée : pas d'affiche vide ni de flash à l'écran. */
export function setImage(posterNode, imageHex) {
    const src = imageDataUrl(imageHex);
    if (!src) return;
    const img = el('img', { class: 'poster__img', alt: '', decoding: 'async' });
    img.src = src;
    img.decode()
        .then(() => posterNode.append(img))
        .catch(() => { /* image illisible : affiche générée gardée */ });
}

/**
 * Charge l'image d'une affiche quand elle approche de l'écran, quatre à la
 * fois au plus : un défilement rapide ne lance pas des centaines d'appels.
 * Une affiche sortie de l'écran avant son tour attend le prochain passage.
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
                .catch(() => { /* affiche générée gardée */ })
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

/** Partageur mal noté (réputation, #29) : « Partageur douteux », « Pièges signalés ». */
export function rankBadge(rank) {
    if (rank !== 'douteux' && rank !== 'pieges') return null;
    return el('span', {
        class: `rank-badge rank-badge--${rank}`,
        text: t(`rep.badge.${rank}`),
        title: t(`rep.help.${rank}`),
    });
}

/** Séries : « S03E05 · Épisode », « S03 · Complète » (saison entière) ou « Intégrale ». */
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

/** D'où vient la fiche sur ce PC (jamais transmis aux pairs). */
export function originLabel(origin) {
    if (['archive', 'pair', 'moi'].includes(origin)) return t(`origin.${origin}`);
    return origin ? t('origin.custom') : null;
}

/** Seuls JPEG, PNG et WebP sont affichés, reconnus à leurs premiers octets. */
/** Valeur de chaque chiffre hexadécimal, indexée par code de caractère. */
const HEX = (() => {
    const table = new Uint8Array(128);
    for (let i = 0; i < 16; i += 1) {
        table['0123456789abcdef'.charCodeAt(i)] = i;
        table['0123456789ABCDEF'.charCodeAt(i)] = i;
    }
    return table;
})();
const CHUNK = 0x8000;

/** Adresse data: d'une image en hexadécimal (JPEG, PNG ou WebP), sinon null. */
export function imageDataUrl(hex) {
    if (!/^[0-9a-f]+$/i.test(hex) || hex.length % 2) return null;
    const head = hex.slice(0, 8).toLowerCase();
    const type = head.startsWith('ffd8ff') ? 'image/jpeg'
        : head === '89504e47' ? 'image/png'
        : head === '52494646' ? 'image/webp'
        : null;
    if (!type) return null;
    // Conversion rapide (une affiche fait souvent 100 Ko) : table des
    // chiffres, puis texte assemblé par blocs plutôt qu'octet par octet.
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
