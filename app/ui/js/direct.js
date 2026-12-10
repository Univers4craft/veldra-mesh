/**
 * End-to-end encrypted private messages. The app polls the mailbox
 * every three seconds: the service only gives it sealed
 * envelopes, opened on the Rust side with the session key.
 */
import { api } from './api.js';
import { t } from './i18n.js';
import { avatarLetter, bindComposer, excerpt, fingerprint, personRow, renderMessages, summary } from './talk.js';
import { menuItem, menuSeparator, openMenu } from './person-menu.js';
import { bindDialog, el, errorMessage, prefs, setText, toast } from './ui.js';

const POLL_MS = 3000;

export function initDirect() {
    const view = document.querySelector('[data-view="messages"]');
    const list = view.querySelector('[data-dm-list]');
    const form = view.querySelector('[data-dm-form]');
    const badge = document.querySelector('[data-dm-badge]');
    const dialog = document.getElementById('dm-new-dialog');
    bindDialog(dialog);

    let me = '';
    let last = 0;
    let timer = null;
    let visible = false;
    let open = null; // { user, pseudo }
    /** Messages per correspondent (public key). */
    const threads = new Map();
    let people = [];
    let read = {};
    /** Blocked keys (the same list as "Block" in the rooms). */
    let blocked = new Set();

    const composer = bindComposer(form, async (text, replyTo, attachment) => {
        try {
            await api.directSend(open.user, text, replyTo, attachment);
            await refresh();
            if (open) showThread(true);
        } catch (err) {
            toast(errorMessage(err), 'error');
            throw err;
        }
    });

    document.addEventListener('view:show', (event) => {
        visible = event.detail === 'messages';
        if (visible) {
            refreshPeople();
            loadBlocked().then(() => { if (open) showThread(); });
            showConversations();
            if (open) showThread();
        }
    });

    // Conversation header: the "⋯" menu (including Block / Unblock).
    view.querySelector('[data-dm-unblock]').addEventListener('click', () => toggleBlock());
    view.querySelector('[data-dm-more]').addEventListener('click', (event) => {
        const person = personOf(open.user);
        const isBlocked = blocked.has(person.user);
        openMenu(event.currentTarget, [
            menuItem('copy', t('block.copyKey'), () => {
                navigator.clipboard?.writeText(person.user);
                toast(t('block.keyCopied'));
            }),
            menuItem('trash', t('block.clear'), () => confirmClear(person)),
            menuSeparator(),
            menuItem('block', isBlocked ? t('block.unblock') : t('block.person', { pseudo: person.pseudo }), () => toggleBlock(), { danger: !isBlocked }),
        ], { align: 'end' });
    });

    // Erase the conversation from this PC, after confirmation.
    const clearDialog = document.getElementById('dm-clear-dialog');
    function confirmClear(person) {
        clearDialog.querySelector('[data-dm-clear-title]').textContent = t('block.clearTitle', { pseudo: person.pseudo });
        clearDialog.returnValue = '';
        clearDialog.showModal();
        clearDialog.addEventListener('close', async () => {
            if (clearDialog.returnValue !== 'confirm') return;
            const rows = (threads.get(person.user) ?? []).map((m) => m.row);
            try {
                await api.directForget(rows);
                threads.delete(person.user);
                closeThread();
                showConversations();
                showUnread();
                toast(t('block.cleared', { pseudo: person.pseudo }));
            } catch (err) {
                toast(errorMessage(err), 'error');
            }
        }, { once: true });
    }

    /** No conversation open anymore: back to the welcome message. */
    function closeThread() {
        open = null;
        list.replaceChildren();
        form.hidden = true;
        view.querySelector('[data-dm-head]').hidden = true;
        view.querySelector('[data-dm-blocked]').hidden = true;
        view.querySelector('[data-dm-placeholder]').hidden = false;
    }

    async function loadBlocked() {
        try {
            blocked = new Set((await api.chatHidden()).map((h) => h.user));
        } catch {
            /* service momentarily unreachable */
        }
    }

    async function toggleBlock() {
        const person = personOf(open.user);
        try {
            if (blocked.has(person.user)) {
                await api.chatUnhide(person.user);
                blocked.delete(person.user);
                toast(t('block.unblocked', { pseudo: person.pseudo }));
            } else {
                await api.chatHide(person.user, person.pseudo);
                blocked.add(person.user);
                toast(t('block.blocked', { pseudo: person.pseudo }));
            }
            showThread();
        } catch (err) {
            toast(errorMessage(err), 'error');
        }
    }

    view.querySelector('[data-dm-new]').addEventListener('click', async () => {
        await refreshPeople();
        dialog.querySelector('[data-dm-filter]').value = '';
        showPicker('');
        dialog.showModal();
    });
    dialog.querySelector('[data-dm-filter]').addEventListener('input', (e) => showPicker(e.target.value));

    function showPicker(filter) {
        const needle = filter.trim().toLowerCase();
        const choices = people.filter((p) => p.user !== me && p.pseudo.toLowerCase().includes(needle));
        dialog.querySelector('[data-dm-people]').replaceChildren(...choices.map((p) => personRow(p, {
            action: t('chat.writeTo', { pseudo: p.pseudo }),
            extra: el('span', { class: 'muted person__room', text: p.online ? t('dm.online') : t('dm.offline') }),
            onClick: () => { dialog.close(); writeTo(p); },
        })));
        dialog.querySelector('[data-dm-nobody]').hidden = choices.length > 0;
    }

    async function refreshPeople() {
        try {
            people = await api.messagingPeople();
        } catch {
            /* service momentarily unreachable */
        }
    }

    async function refresh() {
        try {
            const reply = await api.directMessages(last);
            me = reply.me;
            last = reply.last;
            for (const m of reply.messages) {
                const other = m.from === me ? m.to : m.from;
                const thread = threads.get(other) ?? [];
                if (!thread.some((x) => x.id === m.id)) thread.push(m);
                thread.sort((a, b) => a.sent_at - b.sent_at || a.row - b.row);
                threads.set(other, thread);
            }
            if (reply.messages.length) {
                if (visible) {
                    showConversations();
                    if (open) showThread();
                }
                showUnread();
            }
        } catch {
            /* same */
        }
    }

    // Read up to where, per correspondent (line number in the mailbox).
    const readKey = () => `veldra.dm.lu.${me}`;
    function loadRead() {
        try { read = JSON.parse(prefs.get(readKey()) ?? '{}'); } catch { read = {}; }
    }
    function unreadIn(user) {
        return (threads.get(user) ?? []).filter((m) => m.from !== me && m.row > (read[user] ?? 0)).length;
    }
    function markRead(user) {
        const thread = threads.get(user) ?? [];
        if (!thread.length) return;
        read[user] = Math.max(...thread.map((m) => m.row));
        prefs.set(readKey(), JSON.stringify(read));
        showUnread();
    }
    function showUnread() {
        const total = [...threads.keys()].reduce((n, u) => n + unreadIn(u), 0);
        badge.hidden = total === 0;
        badge.textContent = total > 99 ? '99+' : String(total);
    }

    /** Most recent known username of a correspondent. */
    function personOf(user) {
        const known = people.find((p) => p.user === user);
        const lastFromThem = [...(threads.get(user) ?? [])].reverse().find((m) => m.from === user);
        return {
            user,
            pseudo: known?.pseudo ?? lastFromThem?.pseudo ?? open?.pseudo ?? fingerprint(user),
            online: known?.online ?? false,
        };
    }

    function showConversations() {
        const users = [...threads.keys()].sort((a, b) => (threads.get(b).at(-1)?.sent_at ?? 0) - (threads.get(a).at(-1)?.sent_at ?? 0));
        view.querySelector('[data-dm-conversations]').replaceChildren(...users.map((user) => {
            const lastMessage = threads.get(user).at(-1);
            const row = personRow(personOf(user), {
                action: t('dm.open'),
                extra: el('span', { class: 'muted person__room', text: excerpt(summary(lastMessage)) }),
                unread: open?.user === user && visible ? 0 : unreadIn(user),
                onClick: () => writeTo(personOf(user)),
            });
            if (open?.user === user) row.setAttribute('aria-current', 'true');
            return row;
        }));
        view.querySelector('[data-dm-none]').hidden = users.length > 0;
    }

    function showThread(toBottom = false) {
        const person = personOf(open.user);
        view.querySelector('[data-dm-head]').hidden = false;
        setText('[data-dm-avatar]', avatarLetter(person.pseudo), view);
        setText('[data-dm-name]', `${person.pseudo}·${fingerprint(person.user)}`, view);
        setText('[data-dm-status]', person.online ? t('dm.online') : t('dm.offlineNote'), view);
        view.querySelector('[data-dm-placeholder]').hidden = true;
        const isBlocked = blocked.has(person.user);
        view.querySelector('[data-dm-blocked]').hidden = !isBlocked;
        setText('[data-dm-blocked-text]', t('block.banner', { pseudo: person.pseudo }), view);
        form.hidden = isBlocked;
        renderMessages(list, threads.get(open.user) ?? [], { me, toBottom, onReply: (m) => composer.setReply(m) });
        markRead(open.user);
    }

    /** Opens (or starts) the conversation with someone. */
    function writeTo(person) {
        open = { user: person.user, pseudo: person.pseudo };
        if (location.hash !== '#messages') location.hash = '#messages';
        showConversations();
        showThread();
        list.scrollTop = list.scrollHeight;
        composer.focus();
    }

    return {
        writeTo,
        start(identity) {
            me = identity.me;
            loadRead();
            loadBlocked();
            refresh();
            refreshPeople();
            timer = setInterval(refresh, POLL_MS);
        },
        stop() {
            clearInterval(timer);
            threads.clear();
            last = 0;
            closeThread();
            badge.hidden = true;
        },
    };
}
