/**
 * Home notifications: the taskbar bell (in place
 * of the time, already shown large on the desktop) and its panel. The
 * service produces them (followed episode, request available, sharing
 * goal, finished download…); each text comes from `notif.<kind>`.
 * A new notification is also announced by a small message, and the
 * number of unread ones is also displayed to the right of "Home" in the
 * sidebar, so it is visible from everywhere in the app.
 */
import { api } from '../api.js';
import { locale, t } from '../i18n.js';
import { el, errorMessage, icon, toast } from '../ui.js';

const MAX_SHOWN = 60;

/** Text of a notification, in the interface language. */
export function noticeText(n) {
    const key = `notif.${n.kind}`;
    const text = t(key, n.vars ?? {});
    return text === key ? (n.vars?.text ?? n.vars?.name ?? n.kind) : text;
}

/** Follows a notification link: listing, software page or desktop app. */
export function follow(link) {
    if (!link) return;
    if (link.startsWith('fiche:')) {
        document.dispatchEvent(new CustomEvent('fiche:open', { detail: link.slice(6) }));
    } else if (link.startsWith('app:')) {
        location.hash = 'accueil';
        document.dispatchEvent(new CustomEvent('desktop:open', { detail: link.slice(4) }));
    } else if (link.startsWith('reglages:')) {
        location.hash = 'reglages';
        document.dispatchEvent(new CustomEvent('settings:page', { detail: link.slice(9) }));
    } else if (link.startsWith('#')) {
        location.hash = link.slice(1);
    }
}

function ago(at) {
    const secs = Math.max(0, Math.round(Date.now() / 1000 - at));
    const rtf = new Intl.RelativeTimeFormat(locale(), { numeric: 'auto' });
    if (secs < 60) return rtf.format(0, 'second');
    if (secs < 3600) return rtf.format(-Math.round(secs / 60), 'minute');
    if (secs < 86_400) return rtf.format(-Math.round(secs / 3600), 'hour');
    return rtf.format(-Math.round(secs / 86_400), 'day');
}

export function createNotifications(button, count, panel, sideBadge = null) {
    let items = [];
    let lastId = null;

    function render() {
        const list = items.slice(0, MAX_SHOWN);
        const unread = items.filter((n) => !n.read).length;
        showCount(unread);
        button.classList.toggle('os-tray__bell--unread', unread > 0);
        if (panel.hidden) return;
        const action = (label, run) => el('button', { class: 'btn btn--ghost btn--sm', type: 'button', text: label, onclick: run });
        panel.replaceChildren(
            el('div', { class: 'os-notifs__head' },
                el('strong', { text: t('notif.title') }),
                items.length > 0 && action(t('notif.clear'), () => act(() => api.notificationsRemove(null)))),
            list.length
                ? el('ul', { class: 'os-notifs__list' }, ...list.map(row))
                : el('p', { class: 'os-notifs__empty', text: t('notif.empty') }));
    }

    function showCount(unread) {
        const text = unread > 99 ? '99+' : String(unread);
        for (const badge of [count, sideBadge]) {
            if (!badge) continue;
            badge.textContent = text;
            badge.hidden = unread === 0;
        }
        if (sideBadge) sideBadge.title = unread ? t('notif.unread', { n: unread }) : '';
    }

    function row(n) {
        return el('li', { class: `os-notif${n.read ? '' : ' os-notif--unread'}` },
            el('button', {
                class: 'os-notif__main', type: 'button',
                onclick: () => { close(); follow(n.link); },
            },
            icon(KIND_ICONS[n.kind] ?? 'info', 'icon--sm os-notif__icon'),
            el('span', { class: 'os-notif__text', text: noticeText(n) }),
            el('span', { class: 'os-notif__time', text: ago(n.at) })),
            el('button', {
                class: 'icon-btn os-notif__remove', type: 'button', title: t('notif.remove'), 'aria-label': t('notif.remove'),
                onclick: () => act(() => api.notificationsRemove(n.id)),
            }, icon('close', 'icon--sm')));
    }

    async function act(run) {
        try {
            await run();
            await refresh();
        } catch (err) {
            toast(errorMessage(err), 'error');
        }
    }

    async function refresh() {
        const reply = await api.notifications();
        items = reply.items ?? [];
        const newest = items[0]?.id ?? 0;
        // New ones are announced; not those already there on opening.
        if (lastId !== null) {
            items.filter((n) => n.id > lastId && !n.read).slice(0, 3).forEach((n) => toast(noticeText(n)));
        }
        lastId = Math.max(lastId ?? 0, newest);
        render();
    }

    function open() {
        panel.hidden = false;
        button.setAttribute('aria-expanded', 'true');
        render();
        if (items.some((n) => !n.read)) {
            api.notificationsRead().then(() => {
                items = items.map((n) => ({ ...n, read: true }));
                showCount(0);
                button.classList.remove('os-tray__bell--unread');
            }).catch(() => {});
        }
    }

    function close() {
        panel.hidden = true;
        button.setAttribute('aria-expanded', 'false');
        // Read on opening: they lose their highlight once closed.
        render();
    }

    button.addEventListener('click', () => (panel.hidden ? open() : close()));
    return { refresh, open, close };
}

const KIND_ICONS = {
    episode: 'play',
    fini: 'download',
    demande_dispo: 'star',
    objectif: 'gauge',
    objectif_pause: 'pause',
    plugin: 'package',
};
