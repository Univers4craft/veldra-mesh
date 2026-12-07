/**
 * Morceaux communs au chat et aux messages privés : affichage d'une liste de
 * messages (avec réponses citées) et zone d'écriture.
 *
 * Tout texte venu du réseau passe par `textContent` (voir `el`), jamais par
 * du HTML.
 */
import { attachmentNode, prepare } from './attach.js';
import { locale, t } from './i18n.js';
import { el, errorMessage, icon, toast } from './ui.js';

/** Regroupe les messages d'un même auteur écrits à moins de 5 minutes. */
const GROUP_SECS = 5 * 60;

/** « alice·40DF » : le pseudo et le début de la clé, pour les distinguer. */
// 8 caractères, comme `identity::fingerprint_of` : un sosie coûte des
// milliards d'essais, pas quelques dizaines de milliers.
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

/** Petit extrait d'un message, pour une citation. */
export const excerpt = (text) => (text.length > 90 ? `${text.slice(0, 90)}…` : text);

/** Texte d'un message, ou le nom de sa pièce jointe s'il n'a pas de texte. */
export const summary = (m) => m.text || (m.attachment ? `📎 ${m.attachment.name}` : '');

/**
 * Affiche `messages` (triés par date) dans `list`. Garde la vue en bas si
 * elle y était déjà, pour ne pas sauter pendant qu'on lit plus haut.
 */
export function renderMessages(list, messages, { me, onReply, onHide = null, onPerson = null, toBottom = false }) {
    const scroller = list;
    const atBottom = scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight < 60;
    const byId = new Map(messages.map((m) => [m.id, m]));
    let previous = null;
    const items = messages.map((m) => {
        const grouped = previous && previous.from === m.from && m.sent_at - previous.sent_at < GROUP_SECS && !m.reply_to;
        previous = m;
        const quoted = m.reply_to ? byId.get(m.reply_to) : null;
        // Clic sur l'avatar ou le pseudo d'un autre : sa carte (écrire, bloquer).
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
    // Une image qui finit de charger après coup garde la vue en bas (voir attach.js).
    list.dataset.stick = String(atBottom || toBottom);
    if (atBottom || toBottom) scroller.scrollTop = scroller.scrollHeight;
}

/**
 * Zone d'écriture : Entrée envoie, Maj+Entrée va à la ligne, une réponse en
 * cours et la pièce jointe s'affichent au-dessus.
 * `send(text, replyTo, attachment)` renvoie une promesse.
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

/** Ligne d'une personne (annuaire, conversations). */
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
