/**
 * « Où télécharger » : le bouton Télécharger d'une fiche envoie le torrent
 * dans Veldra Mesh (défaut), dans un logiciel torrent de ce PC (par son
 * interface web, ou en ouvrant le lien magnet avec le logiciel du système),
 * sur la seedbox, ou demande à chaque fois. La flèche à côté du bouton
 * permet toujours de choisir un autre endroit pour un torrent.
 */
import { api } from './api.js';
import { t } from './i18n.js';
import { closeMenu, openMenu } from './person-menu.js';
import { openSeedboxDialog, seedboxConfig, sendMagnet } from './seedbox.js';
import { el, errorMessage, icon, setLoading, toast } from './ui.js';

export const SOFTWARE = { qbittorrent: 'qBittorrent', deluge: 'Deluge', transmission: 'Transmission', utorrent: 'µTorrent / BitTorrent', autre: null };
/** Logiciels dont Veldra Mesh sait parler à l'interface web. */
const WEBUI = new Set(['qbittorrent', 'deluge', 'transmission']);

let config = { mode: 'veldra', client: null };
const reload = () => api.destination().then((c) => { config = c; }).catch(() => {});
reload();

const softwareName = (c) => SOFTWARE[c?.software] ?? t('dest.yourSoftware');
const seedboxHost = (s) => { try { return new URL(s.url).host; } catch { return s.url; } };

/** Endroits proposés dans le menu, dans l'ordre. */
function targets() {
    const list = [{ id: 'veldra', icon: 'logo', label: t('dest.menuVeldra') }];
    const c = config.client;
    if (c?.how === 'webui' && c.configured) {
        list.push({ id: 'client', icon: 'download', label: t('dest.menuClient', { name: softwareName(c) }) });
    }
    const sb = seedboxConfig();
    if (sb.configured) {
        list.push({ id: 'seedbox', icon: 'cloud', label: t('dest.menuSeedbox'), sub: `${seedboxKind(sb.kind)} · ${seedboxHost(sb)}` });
    }
    list.push({ id: 'systeme', icon: 'magnet', label: t('dest.menuSystem'), sub: c?.how === 'systeme' ? softwareName(c) : null });
    return list;
}

const seedboxKind = (k) => ({ qbittorrent: 'qBittorrent', transmission: 'Transmission', deluge: 'Deluge', rtorrent: 'rTorrent' })[k] ?? k;

/** Endroit par défaut d'un clic sur Télécharger, ou null pour demander. */
function defaultTarget() {
    if (config.mode === 'client') return config.client?.how === 'webui' ? 'client' : 'systeme';
    if (config.mode === 'seedbox') return seedboxConfig().configured ? 'seedbox' : 'veldra';
    if (config.mode === 'demander') return null;
    return 'veldra';
}

/** Envoie le torrent de la fiche à l'endroit choisi. */
async function send(target, fiche, button) {
    setLoading(button, true);
    try {
        if (target === 'veldra') {
            await api.torrentAdd(fiche.magnet);
            toast(t('dl.added', { name: fiche.title }));
            location.hash = 'telechargements';
            button.closest('dialog')?.close();
        } else if (target === 'seedbox') {
            await sendMagnet(fiche.magnet, fiche.title);
        } else if (target === 'client') {
            await api.clientSend(fiche.magnet);
            toast(t('dest.sentClient', { name: fiche.title, software: softwareName(config.client) }));
        } else {
            await api.openMagnet(fiche.magnet);
            toast(t('dest.opened', { name: fiche.title }));
        }
    } catch (err) {
        toast(errorMessage(err), 'error');
    } finally {
        setLoading(button, false);
    }
}

function menu(anchor, fiche, main) {
    const chosen = defaultTarget();
    const items = targets().map((x) => el('button', {
        class: 'pmenu__item dest-menu__item', type: 'button', role: 'menuitem',
        onclick: () => { closeMenu(); send(x.id, fiche, main); },
    }, icon(x.icon, 'icon--sm'),
    el('span', { class: 'dest-menu__text' }, el('span', { text: x.label }), x.sub && el('small', { class: 'muted', text: x.sub })),
    x.id === chosen && icon('check-circle', 'icon--sm dest-menu__check')));
    openMenu(anchor, [
        el('div', { class: 'dest-menu__title muted', text: t('dest.menuTitle') }),
        ...items,
        el('hr', { class: 'pmenu__sep' }),
        el('button', {
            class: 'pmenu__item', type: 'button', role: 'menuitem',
            onclick: () => { closeMenu(); anchor.closest('dialog')?.close(); location.hash = 'reglages'; document.dispatchEvent(new CustomEvent('settings:page', { detail: 's-telechargements' })); },
        }, icon('settings', 'icon--sm'), el('span', { text: t('dest.menuSettings') })),
    ]);
}

/** Bouton Télécharger d'une fiche, avec sa flèche pour choisir un autre endroit. */
export function downloadButton(fiche) {
    const target = defaultTarget();
    const sub = target === 'client' ? softwareName(config.client)
        : target === 'seedbox' ? t('dest.subSeedbox')
            : target === 'systeme' ? (config.client?.software && config.client.software !== 'autre' ? softwareName(config.client) : t('dest.subSystem'))
                : null;
    const main = el('button', { class: 'btn btn--primary dl-split__main', type: 'button' },
        icon('download', 'icon--sm'),
        el('span', { class: 'dl-split__label' }, el('span', { text: t('cat.download') }), sub && el('small', { text: t('dest.into', { place: sub }) })));
    const caret = el('button', {
        class: 'btn btn--primary dl-split__caret', type: 'button', 'aria-haspopup': 'menu', 'aria-expanded': 'false',
        'aria-label': t('dest.chooseOther'), title: t('dest.chooseOther'),
    }, icon('chevron', 'icon--sm'));
    if (!fiche.magnet) {
        main.disabled = true;
        caret.disabled = true;
    }
    main.addEventListener('click', () => {
        const now = defaultTarget();
        if (now) send(now, fiche, main);
        else menu(main.parentElement, fiche, main);
    });
    caret.addEventListener('click', () => menu(main.parentElement, fiche, main));
    return el('div', { class: 'dl-split' }, main, caret);
}

/** Réglages › Téléchargements › Où télécharger. */
export function initDestination(view) {
    const box = view.querySelector('[data-dest]');
    if (!box) return;
    const radios = [...box.querySelectorAll('input[name="dest"]')];
    const software = box.querySelector('[data-dest-software]');
    const how = [...box.querySelectorAll('input[name="dest-how"]')];
    const webForm = box.querySelector('[data-form="dest-webui"]');
    const status = box.querySelector('[data-dest-status]');
    const sbDesc = box.querySelector('[data-dest-seedbox-desc]');
    const sbStatus = box.querySelector('[data-dest-seedbox-status]');

    const save = async (patch) => {
        try {
            config = await api.destinationSave({ ...patch });
        } catch (err) {
            toast(errorMessage(err), 'error');
        }
        render();
    };

    radios.forEach((r) => r.addEventListener('change', () => save({ mode: r.value })));
    software.addEventListener('change', () => {
        const webui = WEBUI.has(software.value);
        const keep = WEBUI.has(config.client?.software) ? config.client.how : 'webui';
        save({ client: { software: software.value, how: webui ? keep : 'systeme' } });
    });
    how.forEach((r) => r.addEventListener('change', () => save({ client: { how: r.value } })));
    box.querySelector('[data-dest-seedbox-setup]').addEventListener('click', () => openSeedboxDialog(() => render()));
    webForm.addEventListener('submit', async (event) => {
        event.preventDefault();
        const f = webForm.elements;
        const submit = webForm.querySelector('[type="submit"]');
        setLoading(submit, true);
        try {
            config = await api.destinationSave({ client: { url: f.url.value.trim(), username: f.username.value.trim(), password: f.password.value || null } });
            await api.clientTest();
            config.client.last_ok = true;
            setStatus('ok', t('dest.connected', { name: softwareName(config.client) }));
        } catch (err) {
            setStatus('error', errorMessage(err));
        } finally {
            setLoading(submit, false);
        }
    });

    function setStatus(kind, text) {
        status.className = `dest__status dest__status--${kind}`;
        status.replaceChildren(icon(kind === 'ok' ? 'check-circle' : 'alert', 'icon--sm'), el('span', { text }));
    }

    function render() {
        radios.forEach((r) => { r.checked = r.value === config.mode; });
        const c = config.client ?? { software: 'qbittorrent', how: 'webui' };
        software.value = c.software;
        const webui = WEBUI.has(c.software);
        how.forEach((r) => {
            r.checked = r.value === (webui ? c.how : 'systeme');
            r.disabled = !webui && r.value === 'webui';
        });
        box.querySelector('[data-dest-how]').closest('.field').hidden = !webui;
        box.querySelector('[data-dest-panel="client"]').hidden = config.mode !== 'client';
        webForm.hidden = !(webui && c.how === 'webui');
        box.querySelector('[data-dest-system-help]').hidden = webui && c.how === 'webui';
        const f = webForm.elements;
        if (document.activeElement?.form !== webForm) {
            f.url.value = c.url ?? '';
            f.username.value = c.username ?? '';
            f.password.value = '';
            f.password.placeholder = c.has_password ? t('seedbox.passwordKept') : '';
        }
        box.querySelector('[data-dest-user]').hidden = c.software === 'deluge';
        box.querySelector('[data-dest-web-help]').textContent = t(`dest.webHelp.${c.software}`);
        if (c.configured && c.last_ok) setStatus('ok', t('dest.connected', { name: softwareName(c) }));
        else status.replaceChildren();

        const sb = seedboxConfig();
        sbDesc.textContent = sb.configured ? `${seedboxKind(sb.kind)} · ${seedboxHost(sb)}` : t('dest.seedboxNone');
        box.querySelector('[data-dest-panel="seedbox"]').hidden = config.mode !== 'seedbox';
        sbStatus.className = `dest__status dest__status--${sb.configured ? 'ok' : 'error'}`;
        sbStatus.replaceChildren(icon(sb.configured ? 'check-circle' : 'alert', 'icon--sm'),
            el('span', { text: sb.configured ? t('dest.seedboxReady', { name: `${seedboxKind(sb.kind)} · ${seedboxHost(sb)}` }) : t('dest.seedboxMissing') }));
        box.querySelector('[data-dest-seedbox-setup]').textContent = t(sb.configured ? 'dest.seedboxEdit' : 'dest.seedboxSetup');
    }

    api.destination().then((c) => { config = c; render(); }).catch(() => render());
    document.addEventListener('seedbox:changed', render);
    return { refresh: render };
}
