/**
 * Chat : le salon public de la langue de l'utilisateur. Tout le monde y lit
 * et y écrit ; on peut répondre à un message et écrire en privé à quelqu'un.
 * Les messages voyagent chiffrés entre les services des participants.
 */
import { api } from './api.js';
import { t } from './i18n.js';
import { menuItem, openMenu, personHeader } from './person-menu.js';
import { bindComposer, personRow, renderMessages } from './talk.js';
import { errorMessage, prefs, setText, toast } from './ui.js';

const POLL_MS = 2000;
const PEOPLE_MS = 10000;
/** Personnes montrées dans le panneau de droite ; le reste est sur la page « En ligne ». */
const PANEL_MAX = 5;

export function initChat({ onWriteTo }) {
    const view = document.querySelector('[data-view="chat"]');
    const list = view.querySelector('[data-chat-list]');
    const badge = document.querySelector('[data-chat-badge]');
    let me = '';
    let room = '';
    let messages = [];
    let timer = null;
    let peopleTimer = null;
    let visible = false;
    /** Personnes en ligne (tous salons), pour la carte d'un pseudo. */
    let online = [];
    // Chat coupé (réglage de ce PC) : ni pastille ni salon visible, mais les
    // messages continuent d'arriver et sont tous là quand on le réactive.
    const OFF_KEY = 'veldra.chat.coupe';
    const item = document.querySelector('[data-chat-item]');
    const toggle = document.querySelector('[data-chat-toggle]');
    const offCard = view.querySelector('[data-chat-off]');
    const isOff = () => prefs.get(OFF_KEY) != null;

    const composer = bindComposer(view.querySelector('[data-chat-form]'), async (text, replyTo, attachment) => {
        try {
            const sent = await api.chatSend(text, replyTo, attachment);
            messages = [...messages.filter((m) => m.id !== sent.id), sent];
            show(true);
        } catch (err) {
            toast(errorMessage(err), 'error');
            throw err;
        }
    });

    toggle.addEventListener('change', () => setEnabled(toggle.checked));
    view.querySelector('[data-chat-on]').addEventListener('click', () => setEnabled(true));

    function setEnabled(on) {
        if (on === !isOff()) return;
        if (on) {
            const since = Number(prefs.get(OFF_KEY));
            const n = messages.filter((m) => m.sent_at > since && m.from !== me).length;
            prefs.remove(OFF_KEY);
            toast(n ? t('chat.backOnCount', { n }) : t('chat.backOn'));
        } else {
            prefs.set(OFF_KEY, String(Math.floor(Date.now() / 1000)));
        }
        applyOff();
        show(visible);
        if (on && visible) composer.focus();
    }

    function applyOff() {
        const off = isOff();
        toggle.checked = !off;
        setText('[data-chat-toggle-label]', t(off ? 'chat.off' : 'chat.on'), view);
        item.toggleAttribute('data-off', off);
        view.toggleAttribute('data-off', off);
        offCard.hidden = !off;
        view.querySelector('.talk').inert = off;
        if (off) badge.hidden = true;
    }
    applyOff();

    // Pendant la coupure : combien de messages attendent dans le salon.
    function showWaiting() {
        const since = Number(prefs.get(OFF_KEY));
        const n = messages.filter((m) => m.sent_at > since && m.from !== me).length;
        const count = view.querySelector('[data-chat-off-count]');
        count.hidden = n === 0;
        count.textContent = t('chat.offWaiting', { n });
    }

    document.addEventListener('view:show', (event) => {
        visible = event.detail === 'chat';
        if (visible && !isOff()) {
            markRead();
            refresh();
            refreshPeople();
            composer.focus();
        }
    });

    async function refresh() {
        try {
            const reply = await api.chatMessages();
            room = reply.room;
            messages = reply.messages;
            show();
        } catch {
            /* service momentanément injoignable : on réessaie au prochain tour */
        }
    }

    function show(toBottom = false) {
        renderMessages(list, messages, { me, toBottom, onReply: (m) => composer.setReply(m), onHide: hide, onPerson: showCard });
        view.querySelector('[data-chat-empty]').hidden = messages.length > 0;
        if (isOff()) showWaiting();
        else if (visible) markRead();
        else showUnread();
    }

    // Carte d'une personne, au clic sur son pseudo : écrire en privé, bloquer.
    function showCard(m, anchor) {
        const person = { user: m.from, pseudo: m.pseudo, online: online.some((p) => p.user === m.from) };
        openMenu(anchor, [
            personHeader(person),
            menuItem('mail', t('chat.writeTo', { pseudo: m.pseudo }), () => onWriteTo(person)),
            menuItem('reply', t('chat.reply'), () => composer.setReply(m)),
            menuItem('block', t('block.person', { pseudo: m.pseudo }), () => hide(m), { danger: true }),
        ]);
    }

    // Bloquer quelqu'un : ses messages disparaissent ici et dans les salons
    // des fiches (la liste, pour revenir en arrière, est sous le salon de
    // chaque fiche).
    async function hide(m) {
        try {
            await api.chatHide(m.from, m.pseudo);
            messages = messages.filter((x) => x.from !== m.from);
            show();
            toast(t('chat.hidden', { pseudo: m.pseudo }));
        } catch (err) {
            toast(errorMessage(err), 'error');
        }
    }

    // Messages arrivés pendant qu'on regardait ailleurs (hors les siens).
    const readKey = () => `veldra.chat.lu.${room}`;
    function markRead() {
        const last = messages.at(-1);
        if (last) prefs.set(readKey(), String(last.sent_at));
        badge.hidden = true;
    }
    function showUnread() {
        const seen = Number(prefs.get(readKey()) ?? 0);
        const count = messages.filter((m) => m.sent_at > seen && m.from !== me).length;
        badge.hidden = count === 0;
        badge.textContent = count > 99 ? '99+' : String(count);
    }

    async function refreshPeople() {
        try {
            const everyone = (await api.messagingPeople()).filter((p) => p.online && p.user !== me);
            online = everyone;
            showContacts(everyone);
            const people = everyone.filter((p) => p.room === room);
            setText('[data-online-count]', String(people.length + 1), view);
            view.querySelector('[data-chat-people]').replaceChildren(...people.map((p) => personRow(p, {
                action: t('chat.writeTo', { pseudo: p.pseudo }),
                onClick: () => onWriteTo(p),
            })));
            view.querySelector('[data-chat-alone]').hidden = people.length > 0;
        } catch {
            /* idem */
        }
    }

    // Panneau de droite : toutes les personnes en ligne, quel que soit le salon.
    function showContacts(everyone) {
        document.querySelector('[data-contacts]').replaceChildren(...everyone.slice(0, PANEL_MAX).map((p) => personRow(p, {
            action: t('chat.writeTo', { pseudo: p.pseudo }),
            onClick: () => onWriteTo(p),
        })));
        document.querySelector('[data-contacts-none]').hidden = everyone.length > 0;
        const more = document.querySelector('[data-contacts-more]');
        more.hidden = everyone.length <= PANEL_MAX;
        more.textContent = t('panel.seeAll', { n: everyone.length });
    }

    return {
        start(identity) {
            me = identity.me;
            room = identity.room;
            refresh();
            refreshPeople();
            timer = setInterval(refresh, POLL_MS);
            peopleTimer = setInterval(refreshPeople, PEOPLE_MS);
        },
        stop() {
            clearInterval(timer);
            clearInterval(peopleTimer);
            messages = [];
            list.replaceChildren();
            showContacts([]);
        },
    };
}
