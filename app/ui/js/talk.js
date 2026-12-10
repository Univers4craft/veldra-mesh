/**
 * Pieces shared by the chat and private messages: display of a list of
 * messages (with quoted replies) and the writing area.
 *
 * Any text coming from the network goes through `textContent` (see `el`), never through
 * HTML.
 */
import { attachmentNode, prepare } from './attach.js';
import { locale, t } from './i18n.js';
import { el, errorMessage, icon, toast } from './ui.js';

/** Groups the messages of the same author written less than 5 minutes apart. */
const GROUP_SECS = 5 * 60;

/** "alice·40DF": the username and the start of the key, to tell them apart. */
// 8 characters, like `identity::fingerprint_of`: a lookalike costs
// billions of attempts, not a few tens of thousands.
export const fingerprint = (user) => user.slice(0, 8).toUpperCase();

export function avatarLetter(pseudo) {
    return (pseudo || '?').charAt(0).toUpperCase();
}

function formatTime(unixSecs) {
    const date = new Date(unixSecs * 1000);
    const today = new Date().toDateString() === date.toDateString();
    const opts = today ? { hour: '2-digit', minute: '2-digit' } : { day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' };
    return date.toLocaleString(locale(), opts);
}

/** Short excerpt of a message, for a quote. */
export const excerpt = (text) => (text.length > 90 ? `${text.slice(0, 90)}…` : text);

/** Text of a message, or the name of its attachment if it has no text. */
export const summary = (m) => m.text || (m.attachment ? `📎 ${m.attachment.name}` : '');

/** Distance from the bottom (px) below which we consider ourselves "at the bottom". */
const NEAR_BOTTOM = 80;

const isNearBottom = (list) => list.scrollHeight - list.scrollTop - list.clientHeight < NEAR_BOTTOM;

function scrollToEnd(list, smooth = false) {
    list.scrollTo({ top: list.scrollHeight, behavior: smooth ? 'smooth' : 'auto' });
}

/**
 * Tracking of the bottom of the list, set once per list:
 * - a hidden list (view or tab not yet displayed) has no height:
 *   when it appears, we scroll it to the bottom if it was meant to stay there;
 * - we note whether the person scrolls up to read (it is then no longer "stuck");
 * - the "New messages" button brings it back to the bottom.
 */
function follow(list) {
    if (list.talkFollow) return list.talkFollow;
    const jump = el('button', { class: 'btn btn--sm talk__jump', type: 'button', hidden: true },
        el('span', { text: t('chat.newMessages') }), el('span', { 'aria-hidden': 'true', text: '↓' }));
    jump.addEventListener('click', () => {
        jump.hidden = true;
        list.dataset.stick = 'true';
        scrollToEnd(list, true);
    });
    list.parentElement?.classList.add('talk__jump-host');
    list.after(jump);
    list.addEventListener('scroll', () => {
        if (list.clientHeight === 0) return;
        const near = isNearBottom(list);
        list.dataset.stick = String(near);
        if (near) jump.hidden = true;
    }, { passive: true });
    if ('ResizeObserver' in window) {
        new ResizeObserver(() => {
            if (list.clientHeight > 0 && list.dataset.stick !== 'false') scrollToEnd(list);
        }).observe(list);
    }
    list.talkFollow = { jump };
    return list.talkFollow;
}

/**
 * Displays `messages` (sorted by date) in `list`. A new message scrolls
 * the view down on its own if we were at the bottom (or if the list was
 * hidden); if we are reading higher up, the view does not move and a
 * "New messages ↓" button appears.
 */
export function renderMessages(list, messages, { me, onReply, onHide = null, onPerson = null, toBottom = false }) {
    const scroller = list;
    const { jump } = follow(list);
    // Hidden list: no measurement possible, we keep what we knew (at the bottom by default).
    const hidden = scroller.clientHeight === 0;
    const atBottom = hidden ? list.dataset.stick !== 'false' : isNearBottom(scroller);
    const lastBefore = list.dataset.last ?? '';
    const byId = new Map(messages.map((m) => [m.id, m]));
    let previous = null;
    const items = messages.map((m) => {
        const grouped = previous && previous.from === m.from && m.sent_at - previous.sent_at < GROUP_SECS && !m.reply_to;
        previous = m;
        const quoted = m.reply_to ? byId.get(m.reply_to) : null;
        // Click on another person's avatar or username: their card (write, block).
        const clickable = onPerson && m.from !== me;
        const avatar = el('span', { class: 'avatar msg__avatar', 'aria-hidden': 'true', text: avatarLetter(m.pseudo) });
        const author = [el('strong', { class: 'msg__author', text: m.pseudo }), el('span', { class: 'msg__fp', text: `·${fingerprint(m.from)}` })];
        const personButton = (cls, ...children) => el('button', {
            class: cls, type: 'button', 'aria-haspopup': 'menu', title: t('block.cardTitle', { pseudo: m.pseudo }),
            onclick: (event) => onPerson(m, event.currentTarget),
        }, ...children);
        return el('li', { class: 'msg', dataset: { mine: String(m.from === me), grouped: String(Boolean(grouped)) } },
            grouped ? null : (clickable ? personButton('msg__avatar-btn', avatar) : avatar),
            el('div', { class: 'msg__body' },
                grouped ? null : el('p', { class: 'msg__meta' },
                    clickable ? personButton('msg__who', ...author) : author,
                    el('time', { class: 'msg__time', text: formatTime(m.sent_at) })),
                m.reply_to ? el('p', { class: 'msg__quote', text: quoted ? `${quoted.pseudo} : ${excerpt(summary(quoted))}` : t('chat.quoteMissing') }) : null,
                m.text ? el('p', { class: 'msg__text', text: m.text }) : null,
                m.attachment ? attachmentNode(m) : null),
            el('span', { class: 'msg__actions' },
                el('button', {
                    class: 'icon-btn msg__reply', type: 'button', title: t('chat.reply'), 'aria-label': t('chat.reply'),
                    onclick: () => onReply(m),
                }, icon('reply', 'icon--sm')),
                onHide && m.from !== me ? el('button', {
                    class: 'icon-btn msg__reply', type: 'button',
                    title: t('chat.hide', { pseudo: m.pseudo }), 'aria-label': t('chat.hide', { pseudo: m.pseudo }),
                    onclick: () => onHide(m),
                }, icon('block', 'icon--sm')) : null));
    });
    list.replaceChildren(...items);
    const last = messages.at(-1);
    list.dataset.last = last?.id ?? '';
    // An image that finishes loading afterwards keeps the view at the bottom (see attach.js).
    const stick = atBottom || toBottom;
    list.dataset.stick = String(stick);
    if (stick) {
        jump.hidden = true;
        scrollToEnd(scroller);
    } else if (last && lastBefore && last.id !== lastBefore && last.from !== me) {
        // Just above the bottom of the list (CSSOM: the CSP refuses style="").
        const host = list.parentElement.getBoundingClientRect();
        jump.style.bottom = `${Math.max(0, host.bottom - list.getBoundingClientRect().bottom) + 12}px`;
        jump.hidden = false;
    }
}

/**
 * Writing area: Enter sends, Shift+Enter goes to a new line, a reply in
 * progress and the attachment are displayed above.
 * `send(text, replyTo, attachment)` returns a promise.
 */
export function bindComposer(form, send) {
    const input = form.elements.text;
    const picker = form.elements.file;
    const replyBox = form.querySelector('[data-reply]');
    const fileBox = form.querySelector('[data-attached]');
    let replyTo = null;
    let attached = null;

    picker.addEventListener('change', async () => {
        const file = picker.files[0];
        picker.value = '';
        if (!file) return;
        try {
            setAttached(await prepare(file));
        } catch (err) {
            toast(errorMessage(err), 'error');
        }
    });
    form.querySelector('[data-attached-remove]').addEventListener('click', () => setAttached(null));
    function setAttached(value) {
        attached = value;
        fileBox.hidden = !value;
        if (value) {
            form.querySelector('[data-attached-name]').textContent = value.label;
            input.focus();
        }
    }

    input.addEventListener('keydown', (event) => {
        if (event.key === 'Enter' && !event.shiftKey && !event.isComposing) {
            event.preventDefault();
            form.requestSubmit();
        }
    });
    form.querySelector('[data-reply-cancel]').addEventListener('click', () => setReply(null));

    let busy = false;
    form.addEventListener('submit', async (event) => {
        event.preventDefault();
        const text = input.value.trim();
        if ((!text && !attached) || busy) return;
        busy = true;
        try {
            const file = attached ? { name: attached.name, mime: attached.mime, data: attached.data } : null;
            await send(text, replyTo?.id ?? null, file);
            input.value = '';
            setReply(null);
            setAttached(null);
        } finally {
            busy = false;
            input.focus();
        }
    });

    function setReply(message) {
        replyTo = message;
        replyBox.hidden = !message;
        if (message) {
            form.querySelector('[data-reply-text]').textContent = t('chat.replyingTo', { pseudo: message.pseudo, text: excerpt(summary(message)) });
            input.focus();
        }
    }

    return { setReply, focus: () => input.focus() };
}

/** Row of a person (directory, conversations). */
export function personRow(person, { action, onClick, extra = null, unread = 0 }) {
    return el('li', { class: 'person' },
        el('button', { class: 'person__main', type: 'button', onclick: onClick, title: action },
            el('span', { class: 'avatar person__avatar', 'aria-hidden': 'true', text: avatarLetter(person.pseudo) },
                el('span', { class: 'person__dot', dataset: { online: String(Boolean(person.online)) } })),
            el('span', { class: 'person__name' },
                el('strong', { text: person.pseudo }),
                el('span', { class: 'msg__fp', text: `·${fingerprint(person.user)}` })),
            extra,
            unread ? el('span', { class: 'badge person__unread', text: String(unread) }) : null));
}
