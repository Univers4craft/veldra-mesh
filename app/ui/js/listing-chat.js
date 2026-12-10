/**
 * Discussion room of a listing: a small conversation specific to the
 * listing (quality, version, subtitles…), plain text only. Messages
 * go through the Veldra chat (signed, encrypted from service to service,
 * with a proof of work) and are kept for a few months.
 *
 * The room only loads when the block is opened, then refreshes as long
 * as it is open. Any text coming from the network goes through `el()`.
 */
import { api } from './api.js';
import { t } from './i18n.js';
import { excerpt, renderMessages, summary } from './talk.js';
import { el, errorMessage, icon, toast } from './ui.js';

const POLL_MS = 5000;
const MAX_TEXT = 2000;

export function listingChat(f) {
    const list = el('ol', { class: 'talk__list listing-chat__list', 'aria-live': 'polite' });
    const empty = el('p', { class: 'field__help', text: t('fchat.empty') });
    const count = el('span', { class: 'badge badge--muted', hidden: true });
    const hiddenBox = el('div', { class: 'listing-chat__hidden' });
    const input = el('textarea', {
        class: 'input composer__input', name: 'text', rows: '2', maxlength: String(MAX_TEXT),
        placeholder: t('fchat.placeholder'), 'aria-label': t('fchat.title'),
    });
    const replyText = el('span', { class: 'composer__quote' });
    const replyBox = el('div', { class: 'composer__reply', hidden: true },
        icon('reply', 'icon--sm'), replyText,
        el('button', {
            class: 'icon-btn', type: 'button', title: t('chat.cancelReply'), 'aria-label': t('chat.cancelReply'),
            onclick: () => setReply(null),
        }, icon('close', 'icon--sm')));
    const send = el('button', { class: 'btn btn--primary', type: 'submit' }, icon('send', 'icon--sm'), t('chat.send'));
    const form = el('form', { class: 'composer listing-chat__composer', novalidate: true },
        replyBox, el('div', { class: 'composer__row' }, input, send));
    const box = el('details', { class: 'listing-chat' },
        el('summary', { class: 'listing-chat__title' }, icon('chat', 'icon--sm'), el('span', { text: t('fchat.title') }), count),
        el('p', { class: 'field__help', text: t('fchat.help') }),
        list, empty, form, hiddenBox);

    let me = '';
    let messages = [];
    let replyTo = null;
    let timer = null;
    let busy = false;

    function setReply(m) {
        replyTo = m;
        replyBox.hidden = !m;
        if (m) {
            replyText.textContent = t('chat.replyingTo', { pseudo: m.pseudo, text: excerpt(summary(m)) });
            input.focus();
        }
    }

    function show(toBottom = false) {
        renderMessages(list, messages, { me, toBottom, onReply: setReply, onHide: hide });
        empty.hidden = messages.length > 0;
        count.hidden = messages.length === 0;
        count.textContent = String(messages.length);
    }

    async function refresh(toBottom = false) {
        try {
            const reply = await api.listingChat(f.id);
            me = reply.me || me;
            messages = reply.messages ?? [];
            show(toBottom);
        } catch {
            /* service momentarily unreachable: retry on the next tick */
        }
    }

    async function hide(m) {
        try {
            await api.chatHide(m.from, m.pseudo);
            messages = messages.filter((x) => x.from !== m.from);
            show();
            toast(t('chat.hidden', { pseudo: m.pseudo }));
            renderHidden();
        } catch (err) {
            toast(errorMessage(err), 'error');
        }
    }

    // Hidden people: a discreet link to show them again.
    async function renderHidden() {
        const people = await api.chatHidden().catch(() => []);
        if (!people.length) {
            hiddenBox.replaceChildren();
            return;
        }
        const items = el('ul', { class: 'listing-chat__hidden-list', hidden: true }, people.map((p) => el('li', {},
            el('span', { text: p.pseudo || p.user.slice(0, 8) }),
            el('button', {
                class: 'btn btn--ghost btn--sm', type: 'button', text: t('fchat.unhide'),
                onclick: async () => {
                    await api.chatUnhide(p.user).catch((err) => toast(errorMessage(err), 'error'));
                    renderHidden();
                    refresh();
                },
            }))));
        hiddenBox.replaceChildren(
            el('button', {
                class: 'btn btn--ghost btn--sm', type: 'button', text: t('fchat.hiddenCount', { n: people.length }),
                onclick: () => { items.hidden = !items.hidden; },
            }),
            items);
    }

    input.addEventListener('keydown', (event) => {
        if (event.key === 'Enter' && !event.shiftKey && !event.isComposing) {
            event.preventDefault();
            form.requestSubmit();
        }
    });
    form.addEventListener('submit', async (event) => {
        event.preventDefault();
        const text = input.value.trim();
        if (!text || busy) return;
        busy = true;
        send.disabled = true;
        try {
            const reply = await api.listingChatSend(f.id, text, replyTo?.id ?? null);
            me = reply.sent?.from ?? me;
            messages = reply.messages ?? messages;
            input.value = '';
            setReply(null);
            show(true);
        } catch (err) {
            toast(errorMessage(err), 'error');
        } finally {
            busy = false;
            send.disabled = false;
            input.focus();
        }
    });

    box.addEventListener('toggle', () => {
        clearInterval(timer);
        timer = null;
        if (!box.open) return;
        refresh(true);
        renderHidden();
        timer = setInterval(() => {
            // Listing closed (dialog closed or another listing): we stop.
            if (!box.isConnected || !box.closest('dialog')?.open) {
                clearInterval(timer);
                timer = null;
                return;
            }
            refresh();
        }, POLL_MS);
    });

    return box;
}
