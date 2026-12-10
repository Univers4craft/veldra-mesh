/**
 * Mode « Vitrine » du catalogue, façon plateforme de streaming : une grande
 * affiche à la une, puis des rangées qui défilent de côté, une par genre
 * (ou par catégorie quand on regarde tout le catalogue).
 */
import { t } from './i18n.js';
import { el, icon } from './ui.js';
import { poster } from './catalogue-cards.js';

const FIRST_ROW = 20;
const MIN_ROW = 3;
const MAX_ROWS = 10;

/**
 * Remplit `root` avec les fiches déjà chargées. `makeCard(item)` rend une
 * carte, `open(item)` ouvre sa fiche, `images` charge les affiches.
 */
export function renderShowcase(root, items, { byGenre, makeCard, open, images }) {
    if (!items.length) {
        root.replaceChildren();
        return;
    }
    const hero = items.find((i) => i.has_image) ?? items[0];
    const groups = new Map();
    for (const item of items) {
        const key = byGenre ? item.genres?.[0] : item.category;
        if (!key) continue;
        if (!groups.has(key)) groups.set(key, []);
        groups.get(key).push(item);
    }
    const rows = [...groups.entries()]
        .filter(([, list]) => list.length >= MIN_ROW)
        .sort((a, b) => b[1].length - a[1].length)
        .slice(0, MAX_ROWS)
        .map(([key, list]) => row(byGenre ? t(`genre.${key}`) : t(`category.${key}`), list, makeCard));

    root.replaceChildren(
        heroBlock(hero, open, images),
        row(t('cat.show.first'), items.slice(0, FIRST_ROW), makeCard),
        ...rows);
}

function heroBlock(item, open, images) {
    const art = poster(item.category, item.title, null);
    art.classList.add('showcase__art');
    if (item.has_image) {
        art.dataset.listingId = item.id;
        images.observe(art);
    }
    const meta = [item.year, item.subtitle, item.variant].filter(Boolean).join(' · ');
    return el('section', { class: 'showcase__hero' },
        art,
        el('div', { class: 'showcase__hero-text' },
            el('span', { class: 'showcase__kicker', text: t(`category.${item.category}`) }),
            el('h3', { class: 'showcase__hero-title', text: item.title }),
            meta && el('p', { class: 'showcase__hero-meta', text: meta }),
            el('button', { class: 'btn btn--primary', type: 'button', onclick: () => open(item) },
                icon('play', 'icon--sm'), t('cat.show.open'))));
}

function row(title, list, makeCard) {
    const track = el('div', { class: 'showcase__track' }, list.map(makeCard));
    const scroll = (dir) => track.scrollBy({ left: dir * track.clientWidth * 0.85, behavior: 'smooth' });
    return el('section', { class: 'showcase__row' },
        el('h3', { class: 'showcase__row-title', text: title }),
        el('div', { class: 'showcase__rail' },
            el('button', { class: 'showcase__arrow showcase__arrow--prev', type: 'button', 'aria-label': t('cat.show.prev'), onclick: () => scroll(-1) }, icon('chevron')),
            track,
            el('button', { class: 'showcase__arrow showcase__arrow--next', type: 'button', 'aria-label': t('cat.show.next'), onclick: () => scroll(1) }, icon('chevron', 'showcase__flip'))));
}
