/**
 * Réglages › Serveur : page web du serveur (Docker, NAS). Adresse à ouvrir
 * dans un navigateur du réseau local, et compte qu'elle connaît : celui de
 * l'application, envoyé tout seul à chaque connexion avec mot de passe.
 * Pour qui se connecte sans retaper son mot de passe, un bouton l'envoie.
 */
import { api } from '../api.js';
import { t } from '../i18n.js';
import { el, errorMessage, formatDate, icon, setLoading, toast } from '../ui.js';

export function relayWebPage() {
    const link = el('a', { class: 'link', target: '_blank', rel: 'noopener' });
    const account = el('dd');
    const password = el('input', { class: 'input', type: 'password', autocomplete: 'current-password', placeholder: t('srv.cle.password') });
    const send = el('button', { class: 'btn btn--ghost btn--sm', type: 'button' }, icon('key', 'icon--sm'), el('span', { text: t('srv.web.send') }));
    const root = el('div', { class: 'section__group', hidden: true },
        el('h3', { class: 'section__group-title', text: t('srv.web.title') }),
        el('p', { class: 'section__text', text: t('srv.web.intro') }),
        el('dl', { class: 'kv' },
            el('dt', { text: t('srv.web.address') }), el('dd', {}, link),
            el('dt', { text: t('srv.web.account') }), account),
        el('label', { class: 'field' }, el('span', { class: 'field__label', text: t('srv.cle.passwordLabel') }), password,
            el('span', { class: 'field__help', text: t('srv.web.help') })),
        el('div', { class: 'row' }, send),
        el('p', { class: 'field__help', text: t('srv.web.limits') }));

    send.addEventListener('click', async () => {
        if (!password.value) { toast(t('srv.cle.noPassword'), 'error'); password.focus(); return; }
        setLoading(send, true);
        try {
            await api.serveurWebAccount(password.value);
            password.value = '';
            toast(t('srv.web.sent'));
        } catch (err) {
            toast(errorMessage(err), 'error');
        } finally {
            setLoading(send, false);
        }
    });

    /** `state` : état du relais ; `config` : connexion enregistrée. */
    function show(state, config) {
        root.hidden = !state?.page_web;
        if (root.hidden) return;
        const url = `http://${config?.host ?? ''}:${state.page_web}`;
        link.href = url;
        link.textContent = url;
        const acc = state.compte_web;
        account.textContent = acc ? t('srv.web.accountOk', { pseudo: acc.pseudo, date: formatDate(acc.set_at) }) : t('srv.web.noAccount');
    }

    return { root, show };
}
