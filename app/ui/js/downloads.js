/**
 * Téléchargements : client torrent intégré au service. Ajout par lien
 * magnet, progression, débits, pause, reprise et retrait. La liste est
 * rafraîchie toutes les deux secondes et alimente aussi le panneau de droite.
 * Les explications (pairs, problèmes, place disque) sont dans download-problems.js,
 * les fichiers, la lecture et la santé détaillée dans download-details.js.
 */
import { api } from './api.js';
import * as details from './download-details.js';
import { availabilityLine, problemBox, queueSummary, isSearching, renderHealth, searchingBox } from './download-problems.js';
import { executablesBox } from './listing-executables.js';
import { playbackLine } from './resume.js';
import { seedButton, seedLine } from './seed-time.js';
import { locale, t } from './i18n.js';
import { el, errorMessage, formatBytes, formatDuration, formatSpeed, icon, setLoading, toast } from './ui.js';

const POLL_MS = 2000;
const ACTIVE = ['metadonnees', 'demarrage', 'actif'];

export function initDownloads() {
    const view = document.querySelector('[data-view="telechargements"]');
    const list = view.querySelector('[data-dl-list]');
    const form = view.querySelector('[data-dl-add]');
    const removeDialog = document.getElementById('remove-dialog');
    let timer = null;
    let downloadDir = '';

    form.addEventListener('submit', async (event) => {
        event.preventDefault();
        const magnet = form.elements.magnet.value.trim();
        if (!magnet) return;
        const button = form.querySelector('[type="submit"]');
        setLoading(button, true);
        try {
            await api.torrentAdd(magnet);
            form.reset();
            toast(t('dl.addedShort'));
            refresh();
        } catch (err) {
            toast(errorMessage(err), 'error');
        } finally {
            setLoading(button, false);
        }
    });

    view.querySelector('[data-dl-folder]').addEventListener('click', async () => {
        try {
            if (!downloadDir) downloadDir = (await api.settings()).download_dir;
            await api.openFolder(downloadDir);
        } catch (err) {
            toast(errorMessage(err), 'error');
        }
    });
    document.addEventListener('settings:changed', (event) => { downloadDir = event.detail.download_dir; });

    async function act(item, action) {
        try {
            await api.torrentAction(item.id, action);
            refresh();
        } catch (err) {
            toast(errorMessage(err), 'error');
        }
    }

    function askRemove(item) {
        removeDialog.querySelector('[data-remove-name]').textContent = item.name;
        removeDialog.querySelector('[name="files"]').checked = false;
        removeDialog.returnValue = '';
        removeDialog.showModal();
        removeDialog.addEventListener('close', () => {
            if (removeDialog.returnValue !== 'confirm') return;
            const files = removeDialog.querySelector('[name="files"]').checked;
            act(item, files ? 'supprimer-fichiers' : 'supprimer');
        }, { once: true });
    }

    function toggle(item) {
        details.toggle(item.id);
        refresh();
    }

    async function refresh() {
        let items;
        try {
            items = await api.torrents();
        } catch {
            return; // service momentanément absent : le panneau réseau le signale déjà
        }
        renderMini(items);
        if (view.hidden) return;
        const health = await api.torrentsHealth().catch(() => null);
        renderHealth(view.querySelector('[data-dl-health]'), health);
        details.forget(items.map((i) => i.id));
        list.replaceChildren(...items.map((item) => row(item, { act, askRemove, health, toggle, refresh })));
        view.querySelector('[data-dl-empty]').hidden = items.length > 0;
        const active = items.filter((i) => ACTIVE.includes(i.state)).length;
        view.querySelector('[data-dl-summary]').textContent = items.length
            ? [t('dl.summary', { n: items.length, active }), queueSummary(health)].filter(Boolean).join(' · ')
            : '';
    }

    document.addEventListener('view:show', (event) => {
        if (event.detail === 'telechargements') refresh();
    });

    return {
        start() {
            refresh();
            timer = setInterval(refresh, POLL_MS);
        },
        stop() { clearInterval(timer); },
    };
}

function stateLabel(item) {
    return t(`dl.state.${item.state}`);
}

/** Ouvre la fiche du catalogue d'où vient ce téléchargement. */
async function openListingOf(item) {
    try {
        const { id } = await api.catalogueTorrent(item.id);
        document.dispatchEvent(new CustomEvent('fiche:open', { detail: id }));
    } catch {
        toast(t('dl.noListing'), 'error');
    }
}

function row(item, { act, askRemove, health, toggle, refresh }) {
    const paused = ['pause', 'file', 'partage_fini'].includes(item.state);
    const meta = [
        item.total_bytes ? `${formatBytes(item.downloaded_bytes)} / ${formatBytes(item.total_bytes)}` : null,
        item.state === 'actif' ? `↓ ${formatSpeed(item.download_bps)}` : null,
        item.state === 'actif' || item.state === 'termine' ? `↑ ${formatSpeed(item.upload_bps)}` : null,
        item.eta_secs ? t('dl.eta', { time: formatDuration(item.eta_secs) }) : null,
        item.uploaded_bytes ? t('dl.shared', { size: formatBytes(item.uploaded_bytes) }) : null,
    ].filter(Boolean);
    const warn = item.state === 'erreur' || item.state === 'disque' || Boolean(item.problem) || Boolean(item.executables?.unexpected);
    const percent = Math.round(item.progress * 1000) / 10;
    const button = (name, label, onclick) => el('button', {
        class: 'icon-btn', type: 'button', title: label, 'aria-label': label, onclick,
    }, icon(name));

    return el('li', { class: 'card download' },
        el('div', { class: 'download__head' },
            el('button', {
                class: 'download__name download__name--link',
                type: 'button',
                text: item.name,
                title: t('dl.openListing'),
                onclick: () => openListingOf(item),
            }),
            el('span', { class: `badge${warn ? ' badge--warning' : ''}`, text: item.problem === 'aucun_pair' ? t('dl.state.attente') : isSearching(item) ? t('dl.state.metadonnees') : stateLabel(item) }),
            details.mainButton(item),
            item.seed && seedButton(item, refresh),
            el('span', { class: 'download__actions' },
                item.main_file && button('gauge', t('dl.details'), () => toggle(item)),
                !item.seed && seedButton(item, refresh),
                details.mainCastButton(item),
                !['metadonnees', 'erreur', 'disque'].includes(item.state)
                    && (paused
                        ? button('play', t('dl.resume'), () => act(item, 'reprendre'))
                        : button('pause', t('dl.pause'), () => act(item, 'pause'))),
                item.folder && button('folder', t('dl.openFolder'), () => api.openFolder(item.folder).catch((e) => toast(errorMessage(e), 'error'))),
                button('trash', t('dl.remove'), () => askRemove(item)))),
        el('progress', { class: `progress${isSearching(item) ? ' progress--searching' : ''}`, max: '100', value: String(percent), dataset: { state: item.state }, 'aria-label': `${percent} %` }),
        el('div', { class: 'download__meta' }, el('span', { text: `${percent.toLocaleString(locale())} %` }), meta.map((m) => el('span', { text: m }))),
        el('div', { class: 'download__meta' }, availabilityLine(item)),
        seedLine(item, () => act(item, 'reprendre')),
        !['metadonnees', 'erreur'].includes(item.state) && playbackLine(item, () => details.mainButton(item)?.click(), refresh),
        searchingBox(item),
        problemBox(item, health),
        executablesBox(item.executables),
        details.panelFor(item));
}

/** Les cinq premiers téléchargements actifs, à droite ; le reste dans Téléchargements. */
function renderMini(items) {
    const active = items.filter((i) => ACTIVE.includes(i.state));
    const list = document.querySelector('[data-mini-downloads]');
    list.replaceChildren(...active.slice(0, 5).map((item) => el('li', { class: 'mini-download' },
        el('span', { class: 'mini-download__name', text: item.name, title: item.name }),
        el('progress', { class: 'progress', max: '100', value: String(Math.round(item.progress * 100)) }),
        el('span', { class: 'mini-download__meta', text: isSearching(item) ? t('dl.state.metadonnees') : item.state === 'actif' ? `${Math.round(item.progress * 100)} % · ↓ ${formatSpeed(item.download_bps)}` : stateLabel(item) }))));
    document.querySelector('[data-mini-empty]').hidden = active.length > 0;
    const more = document.querySelector('[data-mini-more]');
    more.hidden = active.length <= 5;
    more.textContent = t('panel.seeAll', { n: active.length });
    const badge = document.querySelector('[data-dl-badge]');
    badge.textContent = String(active.length);
    badge.hidden = active.length === 0;
}
