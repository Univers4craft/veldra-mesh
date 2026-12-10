/**
 * Réglages › Serveur : mises à jour du serveur, indépendantes de
 * l'application. Le serveur a ses propres versions (étiquettes
 * serveur-vX.Y.Z), signées comme celles de l'application ; il les installe
 * tout seul (la nuit par défaut) et garde la version précédente pour un
 * retour en arrière. Ses réglages (automatique, nuit) sont dans le
 * formulaire « Réglages du relais » (voir config.js).
 */
import { api } from '../api.js';
import { t } from '../i18n.js';
import { el, errorMessage, formatDate, icon, setLoading, toast } from '../ui.js';

export function relayUpdates({ onChanged }) {
    const current = el('div', { class: 'srv-update__num' });
    const currentHelp = el('div', { class: 'srv-update__help' });
    const signature = el('div', { class: 'srv-update__sig' }, icon('shield', 'icon--sm'), el('span', { text: t('srv.update.signed') }));
    const status = el('p', { class: 'field__help srv-update__status' });
    const history = el('div', { class: 'srv-update__history' });
    const button = (key, iconName, kind = 'ghost') => el('button', { class: `btn btn--${kind} btn--sm`, type: 'button' },
        icon(iconName, 'icon--sm'), el('span', { text: t(key) }));
    const check = button('srv.update.check', 'refresh');
    const install = button('srv.update.install', 'download', 'primary');
    const rollback = button('srv.update.rollback', 'clock');
    const confirmBox = el('div', { class: 'alert alert--info srv-confirm', hidden: true },
        el('p', { text: t('srv.update.rollbackAsk') }),
        el('div', { class: 'row' },
            el('button', { class: 'btn btn--danger btn--sm', type: 'button', text: t('srv.update.rollbackYes'), onclick: () => run(rollback, 'maj-precedente') }),
            el('button', { class: 'btn btn--ghost btn--sm', type: 'button', text: t('srv.cancel'), onclick: () => { confirmBox.hidden = true; } })));
    const root = el('div', { class: 'section__group', hidden: true },
        el('h3', { class: 'section__group-title', text: t('srv.update.title') }),
        el('p', { class: 'section__text srv-update__intro', text: t('srv.update.intro') }),
        el('div', { class: 'srv-update__version' }, el('div', {}, current, currentHelp), signature),
        status, history,
        el('div', { class: 'row' }, install, check, rollback),
        confirmBox);

    check.addEventListener('click', () => run(check, 'maj-verifier'));
    install.addEventListener('click', () => run(install, 'maj-installer'));
    rollback.addEventListener('click', () => { confirmBox.hidden = false; });

    async function run(b, action) {
        confirmBox.hidden = true;
        setLoading(b, true);
        try {
            await api.serverAction(action);
            toast(t(action === 'maj-verifier' ? 'srv.update.checking' : 'srv.update.restarting'));
            setTimeout(onChanged, action === 'maj-verifier' ? 8000 : 15000);
        } catch (err) {
            toast(errorMessage(err), 'error');
        } finally {
            setLoading(b, false);
        }
    }

    const label = (m) => (m.serveur_version ? t('srv.update.server', { v: m.serveur_version }) : m.commit);

    /** `state` : état du relais ; sans `maj` (relais arrêté ou trop ancien), le bloc est caché. */
    function show(state) {
        const m = state?.maj;
        root.hidden = !m || !m.relais;
        if (root.hidden) return;
        current.textContent = label(m);
        const latest = m.serveur;
        const pending = m.pending;
        currentHelp.textContent = pending
            ? t('srv.update.ready')
            : latest && latest.build > m.build
                ? t('srv.update.newer', { v: latest.version })
                : t('srv.update.upToDate');
        signature.hidden = !(latest || m.latest);
        status.textContent = m.state === 'erreur' || m.state === 'prete' || m.state === 'installee' ? m.message : '';
        status.hidden = !status.textContent;
        status.classList.toggle('srv-update__status--error', m.state === 'erreur');
        install.hidden = !pending;
        rollback.hidden = !m.precedent;
        const rows = (m.historique ?? []).map((h) => el('div', { class: 'srv-update__row' },
            el('span', { class: 'srv-update__v', text: h.version }),
            el('span', { text: h.date ? formatDate(Date.parse(h.date) / 1000) : '' }),
            el('span', { text: h.notes || '' })));
        history.hidden = rows.length === 0;
        history.replaceChildren(...rows);
    }

    return { root, show };
}
