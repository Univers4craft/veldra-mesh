/**
 * Réglages › Serveur : clé du serveur. Elle donne son identité au relais
 * (ses pairs le reconnaissent, ses partages gardent leur adresse). Ce PC en
 * garde une copie à jour tout seul ; « Sauvegarder » l'écrit dans un fichier
 * chiffré par le mot de passe du compte, à remettre sur un nouveau serveur
 * ou après une réinstallation du NAS.
 */
import { api } from '../api.js';
import { t } from '../i18n.js';
import { el, errorMessage, formatDate, icon, setLoading, toast } from '../ui.js';

export function relayKey({ onChanged }) {
    const fingerprint = el('dd', { class: 'break' });
    const copyInfo = el('dd');
    const password = el('input', { class: 'input', type: 'password', autocomplete: 'current-password', placeholder: t('srv.key.password') });
    const button = (key, iconName, kind = 'ghost') => el('button', { class: `btn btn--${kind} btn--sm`, type: 'button' },
        icon(iconName, 'icon--sm'), el('span', { text: t(key) }));
    const save = button('srv.key.save', 'download', 'primary');
    const restoreFile = button('srv.key.restoreFile', 'upload');
    const restoreCopy = button('srv.key.restoreCopy', 'refresh');
    let pending = null;
    const confirmText = el('p');
    const confirmBox = el('div', { class: 'alert alert--info srv-confirm', hidden: true },
        confirmText,
        el('div', { class: 'row' },
            el('button', { class: 'btn btn--danger btn--sm', type: 'button', text: t('srv.key.restoreYes'), onclick: () => restore(pending) }),
            el('button', { class: 'btn btn--ghost btn--sm', type: 'button', text: t('srv.cancel'), onclick: () => { confirmBox.hidden = true; } })));
    const root = el('div', { class: 'section__group', hidden: true },
        el('h3', { class: 'section__group-title', text: t('srv.key.title') }),
        el('p', { class: 'section__text', text: t('srv.key.intro') }),
        el('dl', { class: 'kv' },
            el('dt', { text: t('srv.fingerprint') }), fingerprint,
            el('dt', { text: t('srv.key.copy') }), copyInfo),
        el('label', { class: 'field' }, el('span', { class: 'field__label', text: t('srv.key.passwordLabel') }), password,
            el('span', { class: 'field__help', text: t('srv.key.passwordHelp') })),
        el('div', { class: 'row' }, save, restoreFile, restoreCopy),
        confirmBox);

    save.addEventListener('click', async () => {
        if (!password.value) { toast(t('srv.key.noPassword'), 'error'); password.focus(); return; }
        setLoading(save, true);
        try {
            const path = await api.serverKeySave(password.value);
            if (path) {
                toast(t('srv.key.saved', { path }));
                password.value = '';
            }
            load();
        } catch (err) {
            toast(errorMessage(err), 'error');
        } finally {
            setLoading(save, false);
        }
    });
    restoreFile.addEventListener('click', () => ask(false));
    restoreCopy.addEventListener('click', () => ask(true));

    function ask(copy) {
        if (!copy && !password.value) { toast(t('srv.key.noPassword'), 'error'); password.focus(); return; }
        pending = copy;
        confirmText.textContent = t('srv.key.restoreAsk');
        confirmBox.hidden = false;
    }

    async function restore(copy) {
        confirmBox.hidden = true;
        const b = copy ? restoreCopy : restoreFile;
        setLoading(b, true);
        try {
            const done = await api.serverKeyRestore(copy ? '' : password.value, copy);
            if (done) {
                toast(t('srv.key.restored'));
                password.value = '';
                setTimeout(onChanged, 10000);
            }
        } catch (err) {
            toast(errorMessage(err), 'error');
        } finally {
            setLoading(b, false);
        }
    }

    async function load() {
        try {
            const info = await api.serverKeyInfo();
            restoreCopy.hidden = !info.copie;
            copyInfo.textContent = info.copie ? t('srv.key.copyAt', { date: formatDate(info.created_at) }) : t('srv.key.noCopy');
            fingerprint.textContent = info.fingerprint || '—';
        } catch {
            fingerprint.textContent = '—';
            copyInfo.textContent = t('srv.key.noCopy');
        }
    }

    /** `state` : état du relais ; caché tant qu'il n'est pas installé et en marche. */
    function show(state) {
        root.hidden = !state?.installed || !state?.status;
        if (root.hidden) return;
        load();
    }

    return { root, show };
}
