/**
 * Seedbox (onglet de Mes partages) : réglage, état des torrents, débits,
 * ratio, place libre, envoi d'un magnet ou d'une fiche du catalogue, et
 * publication au catalogue d'un torrent déjà sur la seedbox (elle le partage).
 * Le mot de passe n'est jamais relu par l'interface : le service le garde
 * dans le trousseau du système.
 */
import { api } from './api.js';
import { locale, t } from './i18n.js';
import { bindDialog, el, errorMessage, formatBytes, formatSpeed, icon, setLoading, toast } from './ui.js';

const REFRESH_MS = 5000;
const ratioText = (r) => r.toLocaleString(locale(), { minimumFractionDigits: 2, maximumFractionDigits: 2 });
const KIND_LABEL = { qbittorrent: 'qBittorrent', transmission: 'Transmission', deluge: 'Deluge', rtorrent: 'rTorrent' };
/** Torrents en cours de publication ou de retrait (la liste est redessinée toutes les 5 s). */
const busy = new Set();
const publishable = (x) => !x.published && x.progress >= 1 && x.state !== 'erreur';

/** Réglage connu, pour le bouton « Envoyer à la seedbox » des fiches. */
let config = { configured: false };
const reload = () => api.seedbox().then((c) => { config = c; }).catch(() => {});
reload();

export function initSeedbox(view) {
    const pane = view.querySelector('[data-shares-pane="seedbox"]');
    const empty = pane.querySelector('[data-seedbox-empty]');
    const body = pane.querySelector('[data-seedbox-body]');
    const stats = pane.querySelector('[data-seedbox-stats]');
    const error = pane.querySelector('[data-seedbox-error]');
    const list = pane.querySelector('[data-seedbox-list]');
    const none = pane.querySelector('[data-seedbox-none]');
    const search = pane.querySelector('[data-seedbox-search]');
    const sendForm = pane.querySelector('[data-seedbox-send]');
    const publishAll = pane.querySelector('[data-seedbox-publish-all]');
    const dialog = document.getElementById('seedbox-dialog');
    const form = dialog.querySelector('[data-form="seedbox"]');
    bindDialog(dialog);

    let visible = false;
    let timer = null;
    let last = null;

    pane.querySelectorAll('[data-seedbox-setup]').forEach((b) => b.addEventListener('click', openDialog));
    pane.querySelector('[data-seedbox-refresh]').addEventListener('click', () => poll());
    search.addEventListener('input', () => renderList());
    publishAll.addEventListener('click', async () => {
        const todo = (last?.torrents ?? []).filter((x) => publishable(x) && !busy.has(x.hash));
        if (!todo.length) {
            toast(t('seedbox.publishNone'));
            return;
        }
        setLoading(publishAll, true);
        const pseudo = await myPseudo();
        let done = 0;
        let refused = 0;
        for (const x of todo) {
            busy.add(x.hash);
            renderList();
            try {
                await api.seedboxPublish(x.hash, pseudo);
                x.published = true;
                done += 1;
            } catch {
                refused += 1;
            } finally {
                busy.delete(x.hash);
            }
        }
        setLoading(publishAll, false);
        toast(t('seedbox.publishedAll', { done, refused }), refused && !done ? 'error' : undefined);
        poll();
    });
    sendForm.addEventListener('submit', async (event) => {
        event.preventDefault();
        const magnet = sendForm.elements.magnet.value.trim();
        if (await sendMagnet(magnet, null)) {
            sendForm.reset();
            poll();
        }
    });

    form.elements.kind.addEventListener('change', updateForm);
    form.elements.url.addEventListener('input', updateForm);
    dialog.querySelector('[data-seedbox-forget]').addEventListener('click', async () => {
        try {
            config = await api.seedboxForget();
            dialog.close();
            toast(t('seedbox.forgotten'));
            show();
        } catch (err) {
            toast(errorMessage(err), 'error');
        }
    });
    form.addEventListener('submit', async (event) => {
        event.preventDefault();
        const f = form.elements;
        if (!f.url.value.trim()) {
            toast(t('seedbox.urlFirst'), 'error');
            return;
        }
        const submit = form.querySelector('[type="submit"]');
        setLoading(submit, true);
        try {
            config = await api.seedboxSave({
                kind: f.kind.value, url: f.url.value.trim(), username: f.username.value.trim(), password: f.password.value || null,
            });
            await api.seedboxStatus();
            dialog.close();
            toast(t('seedbox.connected'));
            show();
        } catch (err) {
            toast(t('seedbox.testFailed', { error: errorMessage(err) }), 'error');
            show();
        } finally {
            setLoading(submit, false);
        }
    });

    function openDialog() {
        form.reset();
        const f = form.elements;
        f.kind.value = config.kind ?? 'qbittorrent';
        f.url.value = config.url ?? '';
        f.username.value = config.username ?? '';
        f.password.placeholder = config.has_password ? t('seedbox.passwordKept') : '';
        dialog.querySelector('[data-seedbox-forget]').hidden = !config.configured;
        updateForm();
        dialog.showModal();
    }

    /** Deluge n'a pas d'identifiant ; avertit d'une adresse en clair. */
    function updateForm() {
        const f = form.elements;
        dialog.querySelector('[data-seedbox-user]').hidden = f.kind.value === 'deluge';
        dialog.querySelector('[data-seedbox-url-help]').textContent = t(`seedbox.urlHelp.${f.kind.value}`);
        const url = f.url.value.trim().toLowerCase();
        dialog.querySelector('[data-seedbox-http]').hidden = !(url.startsWith('http://') && !isLocal(url));
    }

    function show() {
        empty.hidden = config.configured;
        body.hidden = !config.configured;
        if (!config.configured) {
            clearTimeout(timer);
            return;
        }
        const host = (() => { try { return new URL(config.url).host; } catch { return config.url; } })();
        pane.querySelector('[data-seedbox-name]').textContent = `${KIND_LABEL[config.kind] ?? config.kind} · ${host}`;
        if (visible) poll();
    }

    async function poll() {
        clearTimeout(timer);
        if (!visible || !config.configured) return;
        try {
            last = await api.seedboxStatus();
            error.hidden = true;
        } catch (err) {
            error.textContent = errorMessage(err);
            error.hidden = false;
        }
        renderStats();
        renderList();
        if (visible) timer = setTimeout(poll, REFRESH_MS);
    }

    function renderStats() {
        const s = last;
        const cell = (label, value) => [el('dt', { text: label }), el('dd', { text: value })];
        stats.replaceChildren(...(s ? [
            ...cell(t('seedbox.down'), formatSpeed(s.down_bps)),
            ...cell(t('seedbox.up'), formatSpeed(s.up_bps)),
            ...cell(t('seedbox.ratio'), s.ratio === null || s.ratio === undefined ? '—' : ratioText(s.ratio)),
            ...cell(t('seedbox.free'), s.free_bytes === null || s.free_bytes === undefined ? '—' : formatBytes(s.free_bytes)),
            ...cell(t('seedbox.count'), String(s.torrents.length)),
        ] : []));
    }

    function renderList() {
        const text = search.value.trim().toLowerCase();
        const items = (last?.torrents ?? []).filter((x) => !text || x.name.toLowerCase().includes(text));
        none.hidden = !last || items.length > 0;
        none.textContent = t(last?.torrents.length ? 'shares.noMatch' : 'seedbox.none');
        list.replaceChildren(...items.map((x) => row(x, { publish, unpublish })));
        publishAll.hidden = !(last?.torrents ?? []).some(publishable);
    }

    async function publish(x) {
        busy.add(x.hash);
        renderList();
        try {
            const r = await api.seedboxPublish(x.hash, await myPseudo());
            x.published = true;
            toast(t('seedbox.published', { name: r.title ?? x.name }));
        } catch (err) {
            toast(errorMessage(err), 'error');
        } finally {
            busy.delete(x.hash);
            renderList();
        }
    }

    async function unpublish(x) {
        busy.add(x.hash);
        renderList();
        try {
            await api.seedboxUnpublish(x.hash);
            x.published = false;
            toast(t('seedbox.unpublished', { name: x.name }));
        } catch (err) {
            toast(errorMessage(err), 'error');
        } finally {
            busy.delete(x.hash);
            renderList();
        }
    }

    return {
        setVisible(on) {
            visible = on;
            if (on) reload().then(show);
            else clearTimeout(timer);
        },
    };
}

/** Pseudo de la session, affiché comme éditeur de la fiche. */
async function myPseudo() {
    const auth = await api.authState().catch(() => ({}));
    return auth.session?.pseudo ?? '';
}

function row(x, actions) {
    const pct = Math.floor(x.progress * 100);
    const meta = [
        t(`seedbox.state.${x.state}`),
        `${pct} %`,
        formatBytes(x.size),
        x.down_bps ? `↓ ${formatSpeed(x.down_bps)}` : null,
        x.up_bps ? `↑ ${formatSpeed(x.up_bps)}` : null,
        `${t('seedbox.ratio')} ${ratioText(x.ratio)}`,
    ].filter(Boolean).join(' · ');
    return el('li', { class: 'card seedbox__item', dataset: { state: x.state } },
        el('span', { class: 'seedbox__item-name', text: x.name, title: x.name }),
        publishControl(x, actions),
        el('span', { class: 'seedbox__item-meta', text: meta }),
        el('progress', { class: 'progress', max: '100', value: String(pct), 'aria-label': x.name }));
}

/** « Publier dans le catalogue », ou « Publié » avec de quoi retirer la fiche. */
function publishControl(x, { publish, unpublish }) {
    const wrap = el('span', { class: 'seedbox__item-publish' });
    if (x.published) {
        wrap.append(
            el('span', { class: 'seedbox__published', text: t('seedbox.isPublished') }),
            el('button', {
                class: 'btn btn--ghost btn--sm', type: 'button', title: t('seedbox.unpublishHelp'),
                onclick: () => unpublish(x),
            }, t('seedbox.unpublish')),
        );
    } else if (x.progress >= 1 && x.state !== 'erreur') {
        wrap.append(el('button', {
            class: 'btn btn--ghost btn--sm', type: 'button', title: t('seedbox.publishHelp'),
            onclick: () => publish(x),
        }, icon('upload', 'icon--sm'), t('seedbox.publish')));
    }
    const button = wrap.querySelector('button');
    if (button && busy.has(x.hash)) setLoading(button, true);
    return wrap;
}

function isLocal(url) {
    const host = url.replace(/^https?:\/\//, '').split(/[/:]/)[0];
    return host === 'localhost' || /^(127\.|10\.|192\.168\.|172\.(1[6-9]|2\d|3[01])\.)/.test(host) || host.endsWith('.local');
}

/** Envoie un magnet à la seedbox ; `title` sert au message de réussite. */
async function sendMagnet(magnet, title) {
    if (!magnet) {
        toast(t('seedbox.magnetFirst'), 'error');
        return false;
    }
    try {
        await api.seedboxSend(magnet);
        toast(title ? t('seedbox.sentTitle', { name: title }) : t('seedbox.sent'));
        return true;
    } catch (err) {
        toast(errorMessage(err), 'error');
        return false;
    }
}

/** Bouton « Envoyer à la seedbox » d'une fiche du catalogue (absent sans seedbox). */
export function seedboxButton(fiche) {
    if (!config.configured || !fiche.magnet) return null;
    const button = el('button', {
        class: 'btn btn--ghost btn--block', type: 'button',
        onclick: async () => {
            setLoading(button, true);
            await sendMagnet(fiche.magnet, fiche.title);
            setLoading(button, false);
        },
    }, icon('cloud', 'icon--sm'), t('seedbox.sendFiche'));
    return button;
}
