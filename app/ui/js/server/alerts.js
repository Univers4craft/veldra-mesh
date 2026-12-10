/**
 * Settings › Server: alerts. This PC rereads the server state every
 * 5 to 10 minutes and notifies (Home and system notifications)
 * when it has not answered for 15 minutes, when it is running out of space, or
 * when a server update was installed or failed.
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
                await api.serverAlertsSave(prefs);
                toast(t('srv.alert.saved'));
            } catch (err) {
                inputs[k].checked = !inputs[k].checked;
                toast(errorMessage(err), 'error');
            }
        });
    }

    async function load() {
        try {
            const prefs = await api.serverAlerts();
            for (const k of KEYS) inputs[k].checked = prefs[k] !== false;
            loaded = true;
        } catch {
            /* retried on the next display */
        }
    }

    /** `state`: relay state; hidden as long as the server is not installed. */
    function show(state) {
        root.hidden = !state?.installed;
        if (!root.hidden && !loaded) load();
    }

    return { root, show };
}
