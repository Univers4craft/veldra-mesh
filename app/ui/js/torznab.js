/**
 * Réglages › Torznab : adresse et clé à donner à Prowlarr (ou Sonarr,
 * Radarr…) pour qu'il cherche dans le catalogue, et ouverture facultative
 * au réseau local (Prowlarr sur un NAS, par exemple).
 */
import { api } from './api.js';
import { t } from './i18n.js';
import { el, errorMessage, setLoading, toast } from './ui.js';

const PAGE = 's-torznab';

function copyButton(get) {
    return el('button', { class: 'btn btn--ghost btn--sm', type: 'button', text: t('tz.copy'), onclick: async () => {
        try {
            await navigator.clipboard.writeText(get());
            toast(t('tz.copied'));
        } catch {
            toast(t('tz.copyFailed'), 'error');
        }
    } });
}

export function initTorznab() {
    const section = document.getElementById(PAGE);
    if (!section) return;
    let state = null;

    const url = el('code', { class: 'code break' });
    const path = el('code', { class: 'code' });
    const key = el('code', { class: 'code break' });
    const lanUrls = el('dd');
    const lanRow = [el('dt', { text: t('tz.lanUrl') }), lanUrls];
    const renew = el('button', { class: 'btn btn--ghost btn--sm', type: 'button', text: t('tz.renew') });
    const lan = el('input', { class: 'setting__control', type: 'checkbox' });
    const lanError = el('p', { class: 'field__error', hidden: true });

    section.replaceChildren(
        el('div', { class: 'section__head' },
            el('h2', { class: 'section__title', text: t('tz.title') }),
            el('p', { class: 'section__text', text: t('tz.text') })),
        el('dl', { class: 'kv' },
            el('dt', { text: t('tz.url') }), el('dd', {}, url, ' ', copyButton(() => state?.url ?? '')),
            el('dt', { text: t('tz.path') }), el('dd', {}, path),
            el('dt', { text: t('tz.key') }), el('dd', {}, key, ' ', copyButton(() => state?.key ?? '')),
            ...lanRow),
        el('div', { class: 'row' }, renew),
        el('div', { class: 'section__group' },
            el('label', { class: 'setting switch' },
                el('span', { class: 'setting__label', text: t('tz.lan') }),
                el('span', { class: 'setting__help', text: t('tz.lanHelp') }),
                lan),
            lanError),
        el('div', { class: 'section__group' },
            el('h3', { class: 'section__group-title', text: t('tz.howTitle') }),
            el('ol', { class: 'steps' },
                el('li', { text: t('tz.how1') }),
                el('li', { text: t('tz.how2') }),
                el('li', { text: t('tz.how3') }),
                el('li', { text: t('tz.how4') })),
            el('p', { class: 'setting__help', text: t('tz.rules') })));

    function draw(next) {
        state = next;
        url.textContent = state.url;
        path.textContent = state.api_path;
        key.textContent = state.key;
        lan.checked = state.lan;
        const urls = state.lan_urls ?? [];
        lanUrls.replaceChildren(...urls.flatMap((u, i) => [i ? el('br') : '', el('code', { class: 'code', text: u })]));
        lanRow.forEach((n) => { n.hidden = !state.lan_open || !urls.length; });
        lanError.hidden = !state.lan_error;
        lanError.textContent = state.lan_error ?? '';
    }

    async function load() {
        try {
            draw(await api.torznab());
        } catch (err) {
            lanError.hidden = false;
            lanError.textContent = errorMessage(err);
        }
    }

    renew.addEventListener('click', async () => {
        setLoading(renew, true);
        try {
            draw(await api.torznabRenewKey());
            toast(t('tz.renewed'));
        } catch (err) {
            toast(errorMessage(err), 'error');
        } finally {
            setLoading(renew, false);
        }
    });
    lan.addEventListener('change', async () => {
        try {
            draw(await api.torznabSetLan(lan.checked));
        } catch (err) {
            lan.checked = !lan.checked;
            toast(errorMessage(err), 'error');
        }
    });
    load();
}
