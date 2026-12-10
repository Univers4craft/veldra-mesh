/**
 * Community ratings and reviews on a catalogue listing. Each review
 * is signed by its author's sharing key and passes from Veldra to
 * Veldra; it targets the torrent, so it follows the same torrent published by
 * several people. The text comes from the network: everything goes through `el()`.
 */
import { api } from './api.js';
import { locale, t } from './i18n.js';
import { el, errorMessage, formatDate, toast } from './ui.js';

const MAX_TEXT = 1000;

/** "★★★★☆" for a rating from 1 to 5. */
export function starsText(rating) {
    const n = Math.max(0, Math.min(5, Math.round(rating)));
    return '★'.repeat(n) + '☆'.repeat(5 - n);
}

/** Small rating on catalogue cards: "★ 4.3 (12)". */
export function ratingBadge(rating) {
    if (!rating?.count) return null;
    const avg = rating.average.toLocaleString(locale(), { minimumFractionDigits: 1, maximumFractionDigits: 1 });
    return el('span', {
        class: 'rating-badge',
        text: `★ ${avg} (${rating.count})`,
        title: t('rev.badgeTitle', { avg, n: rating.count }),
    });
}

async function pseudo() {
    const state = await api.authState().catch(() => ({}));
    return state.session?.pseudo ?? '';
}

/**
 * "Ratings and reviews" block of the listing; fills in on its own. Without a title
 * (`titled: false`) when the card that hosts it already has one.
 */
export function listingReviews(f, { titled = true } = {}) {
    const title = () => titled && el('h4', { class: 'reviews__title', text: t('rev.title') });
    const box = el('section', { class: 'reviews', 'aria-label': t('rev.title') },
        title(), el('p', { class: 'field__help', text: t('rev.loading') }));

    function render(board) {
        box.replaceChildren(...[title(), summary(board)].filter(Boolean));
        if (board.can_review) box.append(form(board));
        else if (board.target) box.append(el('p', { class: 'field__help', text: t('rev.own') }));
        const items = board.items ?? [];
        if (items.length > 0) box.append(el('ul', { class: 'reviews__list' }, items.map(item)));
    }

    function summary(board) {
        if (!board.rating) return el('p', { class: 'field__help', text: t('rev.none') });
        const { average, count } = board.rating;
        const avg = average.toLocaleString(locale(), { minimumFractionDigits: 1, maximumFractionDigits: 1 });
        const bars = [5, 4, 3, 2, 1].map((s) => {
            const n = board.stars[s - 1];
            // Width set through the CSSOM: the CSP refuses style attributes.
            const fill = el('span', { class: 'reviews__fill' });
            fill.style.width = `${Math.round((n / count) * 100)}%`;
            return el('div', { class: 'reviews__bar' },
                el('span', { text: `${s} ★` }),
                el('span', { class: 'reviews__track' }, fill),
                el('span', { class: 'reviews__n', text: String(n) }));
        });
        return el('div', { class: 'reviews__summary' },
            el('div', { class: 'reviews__score' },
                el('strong', { class: 'reviews__avg', text: avg }),
                el('span', { class: 'reviews__stars', text: starsText(average), 'aria-hidden': 'true' }),
                el('span', { class: 'field__help', text: t('rev.count', { n: count }) })),
            el('div', { class: 'reviews__bars' }, bars));
    }

    function form(board) {
        let rating = board.mine?.rating ?? 0;
        const picks = [1, 2, 3, 4, 5].map((s) => el('button', {
            class: 'reviews__pick', type: 'button', text: '★',
            'aria-label': t('rev.pick', { n: s }),
            onclick: () => { rating = s; paint(); },
        }));
        const paint = () => picks.forEach((b, i) => b.setAttribute('aria-pressed', String(i < rating)));
        paint();
        const text = el('textarea', {
            class: 'input textarea', maxlength: String(MAX_TEXT), rows: '3',
            placeholder: t('rev.placeholder'), 'aria-label': t('rev.textLabel'),
        });
        text.value = board.mine?.text ?? '';
        const send = el('button', { class: 'btn btn--primary btn--sm', type: 'button', text: t(board.mine ? 'rev.update' : 'rev.send') });
        send.addEventListener('click', async () => {
            if (rating < 1) {
                toast(t('rev.needRating'), 'error');
                return;
            }
            send.disabled = true;
            try {
                render(await api.listingReviewWrite(f.id, rating, text.value, await pseudo()));
                toast(t('rev.sent'));
                document.dispatchEvent(new Event('catalogue:changed'));
            } catch (err) {
                toast(errorMessage(err), 'error');
                send.disabled = false;
            }
        });
        const withdraw = board.mine && el('button', {
            class: 'btn btn--ghost btn--sm', type: 'button', text: t('rev.withdraw'),
            onclick: async (event) => {
                event.currentTarget.disabled = true;
                try {
                    render(await api.listingReviewWithdraw(f.id));
                    toast(t('rev.withdrawn'));
                    document.dispatchEvent(new Event('catalogue:changed'));
                } catch (err) {
                    toast(errorMessage(err), 'error');
                }
            },
        });
        return el('div', { class: 'reviews__form' },
            el('div', { class: 'reviews__picks', role: 'group', 'aria-label': t('rev.yourRating') }, picks),
            text,
            el('div', { class: 'reviews__actions' }, send, withdraw),
            el('p', { class: 'field__help', text: t('rev.signed') }));
    }

    function item(r) {
        let armed = false;
        const mask = el('button', { class: 'btn btn--ghost btn--sm reviews__mask', type: 'button', text: t('rev.mask') });
        mask.addEventListener('click', async () => {
            if (!armed) {
                armed = true;
                mask.textContent = t('cat.maskConfirm', { name: r.author_name });
                return;
            }
            mask.disabled = true;
            try {
                await api.catalogueMask(r.author, r.author_name);
                toast(t('rev.masked', { name: r.author_name }));
                load();
                document.dispatchEvent(new Event('catalogue:changed'));
            } catch (err) {
                toast(errorMessage(err), 'error');
                mask.disabled = false;
            }
        });
        return el('li', { class: 'reviews__item' },
            el('div', { class: 'reviews__head' },
                el('span', { class: 'reviews__stars', text: starsText(r.rating), title: t('rev.pick', { n: r.rating }) }),
                el('strong', { text: r.author_name }),
                el('span', { class: 'field__help', text: `${r.author_fingerprint} · ${formatDate(r.written_at)}` }),
                mask),
            r.text && el('p', { class: 'reviews__text', text: r.text }));
    }

    async function load() {
        try {
            render(await api.listingReviews(f.id));
        } catch {
            box.replaceChildren(...[title(),
                el('p', { class: 'field__help', text: t('rev.unavailable') })].filter(Boolean));
        }
    }
    load();
    return box;
}
