/**
 * Réglages › Serveur › Sécurité : la connexion à ce serveur (adresse,
 * identifiant, empreinte de sa clé SSH), avec « Modifier », « Se
 * déconnecter » et « Accepter la nouvelle clé » quand elle a changé ; et la
 * zone sensible (désinstaller le relais, oublier ce serveur).
 */
import { api } from '../api.js';
import { t } from '../i18n.js';
import { el, errorMessage, icon, setLoading, toast } from '../ui.js';
import { address } from './connexions.js';

export function connectionCard({ onEdit, onDisconnected, onTrusted }) {
    const info = el('dl', { class: 'kv' });
    const edit = el('button', { class: 'btn btn--ghost btn--sm', type: 'button' }, icon('edit', 'icon--sm'), el('span', { text: t('srv.edit') }));
    const disconnect = el('button', { class: 'btn btn--ghost btn--sm', type: 'button' }, icon('close', 'icon--sm'), el('span', { text: t('srv.disconnect') }));
    const trust = el('button', { class: 'btn btn--primary btn--sm', type: 'button', text: t('srv.trust'), hidden: true });
    const help = el('p', { class: 'srv-card__lead', text: t('srv.connHelp') });
    const root = el('section', { class: 'srv-card' },
        el('div', { class: 'srv-card__head' },
            el('h3', { class: 'srv-card__title' }, icon('cat-logiciel', 'icon--sm'), el('span', { text: t('srv.connCard') })),
            el('div', { class: 'row' }, edit, disconnect)),
        help, info, el('div', { class: 'row' }, trust));
    let conn = null;

    edit.addEventListener('click', () => onEdit(conn));
    disconnect.addEventListener('click', async () => {
        setLoading(disconnect, true);
        try {
            await api.serveurDisconnect();
            toast(t('srv.disconnected'));
            onDisconnected();
        } catch (err) {
            toast(errorMessage(err), 'error');
        } finally {
            setLoading(disconnect, false);
        }
    });
    trust.addEventListener('click', async () => {
        setLoading(trust, true);
        try {
            await api.serveurTrust();
            toast(t('srv.trusted'));
            onTrusted();
        } catch (err) {
            toast(errorMessage(err), 'error');
        } finally {
            setLoading(trust, false);
        }
    });

    /** `c` : connexion pilotée ; `state` : état du relais ; `error` : message si injoignable. */
    function show(c, state, error) {
        conn = c;
        if (!c) return;
        const row = (k, v, cls) => [el('dt', { text: k }), el('dd', { class: cls, text: v })];
        const secret = c.kind === 'ssh'
            ? t(c.auth === 'key' ? 'srv.viaKey' : 'srv.viaPassword')
            : t('srv.viaToken');
        info.replaceChildren(
            ...row(t('srv.name'), c.name),
            ...row(t('srv.kind'), t(`srv.type${c.type === 'nas' ? 'Nas' : c.type === 'docker' ? 'Docker' : 'Linux'}`)),
            ...row(t('srv.address'), address(c), 'mono break'),
            ...row(t('srv.method'), `${secret} · ${t('srv.inKeychain')}`),
            ...(c.fingerprint ? row(t('srv.fingerprint'), c.fingerprint, 'mono break') : []),
            ...(state?.installed && c.kind === 'ssh' && state.mode ? row(t('srv.mode'), state.mode === 'systeme' ? t('srv.modeSystem') : t('srv.modeUser', { user: state.user ?? c.username })) : []));
        trust.hidden = !(error && /clé du serveur a changé|server key changed/i.test(error));
    }

    return { root, show };
}

export function dangerCard({ uninstall, onForgotten }) {
    const forget = el('button', { class: 'btn btn--ghost btn--sm btn--danger-ghost', type: 'button' }, icon('trash', 'icon--sm'), el('span', { text: t('srv.forget') }));
    const confirmText = el('p');
    const yes = el('button', { class: 'btn btn--danger btn--sm', type: 'button', text: t('srv.deleteYes') });
    const confirmBox = el('div', { class: 'alert alert--info srv-confirm', hidden: true },
        confirmText,
        el('div', { class: 'row' }, yes,
            el('button', { class: 'btn btn--ghost btn--sm', type: 'button', text: t('srv.cancel'), onclick: () => { confirmBox.hidden = true; } })));
    const root = el('section', { class: 'srv-card srv-card--danger' },
        el('div', { class: 'srv-card__head' },
            el('h3', { class: 'srv-card__title' }, icon('alert', 'icon--sm'), el('span', { text: t('srv.danger') }))),
        uninstall,
        el('div', { class: 'srv-danger__item' },
            el('div', { class: 'srv-danger__text' },
                el('strong', { text: t('srv.forgetTitle') }),
                el('span', { text: t('srv.forgetHelp') })),
            forget, confirmBox));
    let conn = null;

    forget.addEventListener('click', () => {
        confirmText.textContent = t('srv.deleteAsk', { name: conn?.name ?? '' });
        confirmBox.hidden = false;
    });
    yes.addEventListener('click', async () => {
        setLoading(yes, true);
        try {
            const list = await api.serveurDelete(conn.id);
            toast(t('srv.deleted', { name: conn.name }));
            confirmBox.hidden = true;
            onForgotten(list);
        } catch (err) {
            toast(errorMessage(err), 'error');
        } finally {
            setLoading(yes, false);
        }
    });

    return { root, show: (c) => { conn = c; confirmBox.hidden = true; } };
}
