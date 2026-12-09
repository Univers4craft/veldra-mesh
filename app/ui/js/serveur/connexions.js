/**
 * Réglages › Serveur : barre des serveurs enregistrés (Linux, Docker, NAS),
 * côte à côte, chacun avec son nom, son type et une pastille d'état. Un
 * clic pilote ce serveur (un seul à la fois) ; « Ajouter un serveur » ouvre
 * l'assistant. La modification et la suppression sont dans l'onglet
 * Sécurité du serveur piloté.
 */
import { api } from '../api.js';
import { t } from '../i18n.js';
import { el, errorMessage, formatDate, icon, toast } from '../ui.js';
import { TYPE_ICON } from './relais.js';

const TYPE_LABEL = { linux: 'srv.typeLinux', docker: 'srv.typeDocker', nas: 'srv.typeNas' };

/** Adresse lisible : identifiant@hôte:port (SSH) ou hôte:port (direct). */
export function address(c) {
    const where = `${c.host}:${c.port}`;
    return c.kind === 'ssh' && c.username ? `${c.username}@${where}` : where;
}

export function connectionList({ onAdd, onConnected, onChanged }) {
    const add = el('button', { class: 'srv-server srv-server--add', type: 'button' },
        icon('plus', 'icon--sm'), el('span', { text: t('srv.addServer') }));
    const list = el('div', { class: 'srv-servers', role: 'list' });
    const root = el('div', { class: 'srv-servers-bar' }, list);

    let data = { connections: [], active: null };
    /** État de la connexion active : 'ok', 'arret', 'erreur' ou null (pas encore lu). */
    let live = null;
    let busy = null;
    let adding = false;

    add.addEventListener('click', () => onAdd());

    function status(c) {
        if (busy === c.id) return { dot: 'busy', text: t('srv.connecting') };
        if (c.id === data.active) {
            if (live === 'erreur') return { dot: 'warn', text: t('srv.stateUnreachable') };
            if (live === 'arret') return { dot: 'off', text: t('srv.inactive') };
            if (live === 'absent') return { dot: 'off', text: t('srv.notInstalledShort') };
            return { dot: live === 'ok' ? 'ok' : 'busy', text: t(live === 'ok' ? 'srv.active' : 'srv.reading') };
        }
        if (c.last_ok) return { dot: 'off', text: t('srv.stateLast', { date: formatDate(c.last_ok) }) };
        return { dot: 'off', text: t('srv.stateNever') };
    }

    function card(c) {
        const active = c.id === data.active;
        const st = status(c);
        const b = el('button', {
            class: `srv-server${active ? ' is-active' : ''}`, type: 'button', role: 'listitem',
            'aria-pressed': String(active), title: address(c),
        },
        el('span', { class: `srv-server__icon srv-server__icon--${c.type}` }, icon(TYPE_ICON[c.type] ?? 'server', 'icon--sm')),
        el('span', { class: 'srv-server__text' },
            el('span', { class: 'srv-server__name', text: c.name }),
            el('span', { class: 'srv-server__meta' },
                el('span', { class: `srv-dot srv-dot--${st.dot}` }),
                el('span', { text: `${t(TYPE_LABEL[c.type] ?? 'srv.typeLinux')} · ${st.text}` }))));
        b.addEventListener('click', () => { if (!active && !busy) connectTo(c); });
        return b;
    }

    function draw() {
        add.classList.toggle('is-active', adding);
        list.replaceChildren(...data.connections.map(card), add);
    }

    async function connectTo(c) {
        busy = c.id;
        draw();
        try {
            const test = await api.serveurConnect(c.id);
            data = { ...data, active: c.id };
            live = null;
            onConnected(c, test);
        } catch (err) {
            data = { ...data, active: c.id };
            live = 'erreur';
            toast(errorMessage(err), 'error');
            onConnected(c, null, errorMessage(err));
        } finally {
            busy = null;
            draw();
            onChanged();
        }
    }

    /** `state` : { connections, active } du service. */
    function show(state) {
        data = { connections: state.connections ?? [], active: state.active ?? null };
        if (!data.active) live = null;
        draw();
    }

    return {
        root,
        show,
        connectTo,
        setLive: (s) => { live = s; draw(); },
        setAdding: (on) => { adding = on; draw(); },
        active: () => data.connections.find((c) => c.id === data.active) ?? null,
        all: () => data.connections,
    };
}
