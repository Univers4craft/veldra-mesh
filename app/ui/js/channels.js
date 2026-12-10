/**
 * Chaînes suivies : les partageurs que l'on suit (bouton « Suivre » de la
 * fiche). Une carte par chaîne (fiches, dernière publication, nouveautés,
 * prévenir ou non), puis leurs dernières publications. « Tout voir »
 * n'affiche que celles d'une chaîne. Tout reste sur ce PC.
 */
import { api } from './api.js';
import { card, lazyImages } from './catalogue-cards.js';
import { t } from './i18n.js';
import { el, errorMessage, icon, toast } from './ui.js';

const LATEST = 24;

/** « il y a 2 h », « hier », « il y a 3 j ». */
function ago(unix) {
    if (!unix) return t('channels.never');
    const secs = Math.max(0, Date.now() / 1000 - unix);
    if (secs < 3600) return t('channels.minutesAgo', { n: Math.max(1, Math.round(secs / 60)) });
    if (secs < 86400) return t('channels.hoursAgo', { n: Math.round(secs / 3600) });
    if (secs < 2 * 86400) return t('channels.yesterday');
    return t('channels.daysAgo', { n: Math.round(secs / 86400) });
}

export function initChannels() {
    const view = document.querySelector('[data-view="chaines"]');
    const empty = view.querySelector('[data-channels-empty]');
    const content = view.querySelector('[data-channels-content]');
    const list = view.querySelector('[data-channels-list]');
    const grid = view.querySelector('[data-channels-grid]');
    const gridTitle = view.querySelector('[data-channels-grid-title]');
    const showAll = view.querySelector('[data-channels-all]');
    const images = lazyImages(null);
    let only = null;
    let channels = [];

    showAll.addEventListener('click', () => { only = null; drawLatest(); });

    async function refresh() {
        try {
            channels = (await api.channels()).items;
        } catch {
            return; // service indisponible : la vue reste telle quelle
        }
        empty.hidden = channels.length > 0;
        content.hidden = channels.length === 0;
        list.replaceChildren(...channels.map(channelCard));
        if (only && !channels.some((c) => c.publisher === only)) only = null;
        drawLatest();
        updateBadge();
    }

    function updateBadge() {
        const fresh = channels.reduce((n, c) => n + (c.fresh || 0), 0);
        const badge = document.querySelector('[data-channels-badge]');
        badge.textContent = String(fresh);
        badge.hidden = fresh === 0;
    }

    function channelCard(c) {
        const bell = el('button', {
            class: `btn btn--ghost btn--sm${c.notify ? ' channel__bell--on' : ''}`,
            type: 'button',
            title: c.notify ? t('channels.notifyOnHelp') : t('channels.notifyOffHelp'),
            onclick: async () => {
                try {
                    await api.channelNotify(c.publisher, !c.notify);
                    refresh();
                } catch (err) {
                    toast(errorMessage(err), 'error');
                }
            },
        }, icon('bell', 'icon--sm'), el('span', { text: c.notify ? t('channels.notifyOn') : t('channels.notifyOff') }));
        return el('li', { class: `card channel${only === c.publisher ? ' channel--selected' : ''}` },
            el('div', { class: 'channel__who' },
                el('span', { class: 'channel__avatar', text: (c.name || '?').slice(0, 1).toUpperCase() }),
                el('div', { class: 'channel__name' },
                    el('strong', { text: c.name }),
                    el('span', { class: 'muted', text: ` · ${c.fingerprint}` })),
                c.fresh > 0 && el('span', { class: 'badge', text: t('channels.fresh', { n: c.fresh }) })),
            el('div', { class: 'channel__stats muted' },
                el('span', { text: t(c.fiches === 1 ? 'channels.listing' : 'channels.listings', { n: c.fiches }) }),
                el('span', { text: t('channels.last', { when: ago(c.last_added) }) })),
            el('div', { class: 'channel__actions' },
                bell,
                el('button', {
                    class: 'btn btn--ghost btn--sm', type: 'button',
                    onclick: () => { only = c.publisher; drawLatest(); api.channelsSeen(c.publisher).then(refresh).catch(() => {}); },
                }, icon('grid', 'icon--sm'), el('span', { text: t('channels.seeAll') })),
                el('button', {
                    class: 'btn btn--ghost btn--sm', type: 'button', text: t('channels.unfollow'),
                    onclick: async () => {
                        try {
                            await api.channelUnfollow(c.publisher);
                            toast(t('channels.unfollowed', { name: c.name }));
                            refresh();
                        } catch (err) {
                            toast(errorMessage(err), 'error');
                        }
                    },
                })));
    }

    async function drawLatest() {
        list.querySelectorAll('.channel').forEach((node, i) => node.classList.toggle('channel--selected', channels[i]?.publisher === only));
        const keys = only ? [only] : channels.map((c) => c.publisher);
        const name = channels.find((c) => c.publisher === only)?.name;
        gridTitle.textContent = only ? t('channels.allOf', { name }) : t('channels.latest');
        showAll.hidden = !only;
        if (!keys.length) { grid.replaceChildren(); return; }
        try {
            const result = await api.catalogueSearch({ query: '', sort: 'recent', offset: 0, limit: only ? 120 : LATEST, publisher_keys: keys });
            grid.replaceChildren(...result.items.map((item) => card(item, () => {
                document.dispatchEvent(new CustomEvent('fiche:open', { detail: item.id }));
            }, images)));
            if (!result.items.length) grid.replaceChildren(el('p', { class: 'muted', text: t('channels.nothingYet') }));
        } catch {
            /* service indisponible : nouvel essai à la prochaine visite */
        }
    }

    document.addEventListener('view:show', (event) => {
        if (event.detail !== 'chaines') return;
        refresh().then(() => {
            if (channels.some((c) => c.fresh > 0)) api.channelsSeen().then(() => setTimeout(refresh, 4000)).catch(() => {});
        });
    });
    document.addEventListener('channels:changed', refresh);
    refresh();
    return { refresh };
}

/** Bouton « Suivre » / « Ne plus suivre » du partageur, sur la fiche. */
export function followButton(f) {
    if (f.origin !== 'pair' || !f.publisher) return null;
    const label = el('span');
    const button = el('button', { class: 'btn btn--block btn--sm channel-follow', type: 'button' }, icon('star', 'icon--sm'), label);
    let following = false;
    const draw = () => {
        label.textContent = following ? t('channels.following', { name: f.publisher_name }) : t('channels.follow', { name: f.publisher_name });
        button.classList.toggle('btn--primary', !following);
        button.classList.toggle('btn--ghost', following);
    };
    draw();
    api.channels().then((r) => {
        following = r.items.some((c) => c.publisher === f.publisher.toLowerCase());
        draw();
    }).catch(() => {});
    button.addEventListener('click', async () => {
        button.disabled = true;
        try {
            if (following) {
                await api.channelUnfollow(f.publisher);
                toast(t('channels.unfollowed', { name: f.publisher_name }));
            } else {
                await api.channelFollow(f.publisher, f.publisher_name);
                toast(t('channels.followed', { name: f.publisher_name }), 'success');
            }
            following = !following;
            draw();
            document.dispatchEvent(new Event('channels:changed'));
        } catch (err) {
            toast(errorMessage(err), 'error');
        } finally {
            button.disabled = false;
        }
    });
    return button;
}
