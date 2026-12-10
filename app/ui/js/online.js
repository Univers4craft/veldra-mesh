/**
 * "Online" page: all connected people, without limit, with a
 * search by username. It is reached from "Contacts online" on the right.
 */
import { api } from './api.js';
import { t } from './i18n.js';
import { personRow } from './talk.js';

const EVERY = 10_000;

export function initOnline({ onWriteTo }) {
    const view = document.querySelector('[data-view="en-ligne"]');
    const list = view.querySelector('[data-online-list]');
    const none = view.querySelector('[data-online-none]');
    const search = view.querySelector('[data-online-search]');
    let people = [];
    let timer = null;

    function render() {
        const words = search.value.trim().toLowerCase();
        const shown = words ? people.filter((p) => p.pseudo.toLowerCase().includes(words)) : people;
        view.querySelector('[data-online-all-count]').textContent = String(people.length);
        list.replaceChildren(...shown.map((p) => personRow(p, {
            action: t('chat.writeTo', { pseudo: p.pseudo }),
            onClick: () => onWriteTo(p),
        })));
        none.hidden = shown.length > 0;
        none.textContent = words ? t('online.noMatch', { q: search.value.trim() }) : t('online.nobody');
    }

    async function refresh() {
        if (view.hidden) {
            clearInterval(timer);
            return;
        }
        try {
            const me = (await api.messagingHeartbeat(true))?.me;
            people = (await api.messagingPeople())
                .filter((p) => p.online && p.user !== me)
                .sort((a, b) => a.pseudo.localeCompare(b.pseudo));
            render();
        } catch {
            /* service unavailable: retry on the next tick */
        }
    }

    search.addEventListener('input', render);
    document.addEventListener('view:show', (event) => {
        clearInterval(timer);
        if (event.detail !== 'en-ligne') return;
        refresh();
        timer = setInterval(refresh, EVERY);
        search.focus();
    });
}
