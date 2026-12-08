/**
 * Réglages › Serveur : alertes. Ce PC relit l'état du serveur toutes les
 * 5 à 10 minutes et prévient (notifications de l'accueil et du système)
 * quand il ne répond plus depuis 15 minutes, quand il manque de place, ou
 * quand une mise à jour du serveur s'est installée ou a échoué.
 */
import { api } from '../api.js';
import { t } from '../i18n.js';
import { el, errorMessage, toast } from '../ui.js';

const KEYS = ['hors_ligne', 'disque', 'maj'];

export function relayAlerts() {
    const inputs = Object.fromEntries(KEYS.map((k) => [k, el('input', { type: 'checkbox' })]));
    const row = (k) => el('label', { class: 'setting switch' },
        el('span', { class: 'setting__label', text: t(`srv.alert.${k}`) }),
        el('span', { class: 'setting__help', text: t(`srv.alert.${k}Help`) }),
        el('span', { class: 'setting__control' }, inputs[k]));
    const root = el('div', { class: 'section__group', hidden: true },
        el('h3', { class: 'section__group-title', text: t('srv.alert.title') }),
        el('p', { class: 'section__text', text: t('srv.alert.intro') }),
        ...KEYS.map(row));
    let loaded = false;

    for (const k of KEYS) {
        inputs[k].addEventListener('change', async () => {
            const prefs = Object.fromEntries(KEYS.map((key) => [key, inputs[key].checked]));
            try {
                await api.serveurAlertsSave(prefs);
                toast(t('srv.alert.saved'));
            } catch (err) {
                inputs[k].checked = !inputs[k].checked;
                toast(errorMessage(err), 'error');
            }
        });
    }

    async function load() {
        try {
            const prefs = await api.serveurAlerts();
            for (const k of KEYS) inputs[k].checked = prefs[k] !== false;
            loaded = true;
        } catch {
            /* réessayé au prochain affichage */
        }
    }

    /** `state` : état du relais ; caché tant que le serveur n'est pas installé. */
    function show(state) {
        root.hidden = !state?.installed;
        if (!root.hidden && !loaded) load();
    }

    return { root, show };
}
