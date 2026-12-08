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
    const password = el('input', { class: 'input', type: 'password', autocomplete: 'current-password', placeholder: t('srv.cle.password') });
    const button = (key, iconName, kind = 'ghost') => el('button', { class: `btn btn--${kind} btn--sm`, type: 'button' },
        icon(iconName, 'icon--sm'), el('span', { text: t(key) }));
    const save = button('srv.cle.save', 'download', 'primary');
    const restoreFile = button('srv.cle.restoreFile', 'upload');
    const restoreCopy = button('srv.cle.restoreCopy', 'refresh');
    let pending = null;
    const confirmText = el('p');
    const confirmBox = el('div', { class: 'alert alert--info srv-confirm', hidden: true },
        confirmText,
        el('div', { class: 'row' },
            el('button', { class: 'btn btn--danger btn--sm', type: 'button', text: t('srv.cle.restoreYes'), onclick: () => restore(pending) }),
            el('button', { class: 'btn btn--ghost btn--sm', type: 'button', text: t('srv.cancel'), onclick: () => { confirmBox.hidden = true; } })));
    const root = el('div', { class: 'section__group', hidden: true },
        el('h3', { class: 'section__group-title', text: t('srv.cle.title') }),
        el('p', { class: 'section__text', text: t('srv.cle.intro') }),
        el('dl', { class: 'kv' },
            el('dt', { text: t('srv.fingerprint') }), fingerprint,
            el('dt', { text: t('srv.cle.copy') }), copyInfo),
        el('label', { class: 'field' }, el('span', { class: 'field__label', text: t('srv.cle.passwordLabel') }), password,
            el('span', { class: 'field__help', text: t('srv.cle.passwordHelp') })),
        el('div', { class: 'row' }, save, restoreFile, restoreCopy),
        confirmBox);

    save.addEventListener('click', async () => {
        if (!password.value) { toast(t('srv.cle.noPassword'), 'error'); password.focus(); return; }
        setLoading(save, true);
        try {
            const path = await api.serveurKeySave(password.value);
            if (path) {
                toast(t('srv.cle.saved', { path }));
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
        if (!copy && !password.value) { toast(t('srv.cle.noPassword'), 'error'); password.focus(); return; }
        pending = copy;
        confirmText.textContent = t('srv.cle.restoreAsk');
        confirmBox.hidden = false;
    }

    async function restore(copy) {
        confirmBox.hidden = true;
        const b = copy ? restoreCopy : restoreFile;
        setLoading(b, true);
        try {
            const done = await api.serveurKeyRestore(copy ? '' : password.value, copy);
            if (done) {
                toast(t('srv.cle.restored'));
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
            const info = await api.serveurKeyInfo();
            restoreCopy.hidden = !info.copie;
            copyInfo.textContent = info.copie ? t('srv.cle.copyAt', { date: formatDate(info.created_at) }) : t('srv.cle.noCopy');
            fingerprint.textContent = info.fingerprint || '—';
        } catch {
            fingerprint.textContent = '—';
            copyInfo.textContent = t('srv.cle.noCopy');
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
