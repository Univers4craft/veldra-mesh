/**
 * Send to TV: window that looks for TVs on the local network
 * (DLNA), wakes the one on standby if it accepts, starts the video there and
 * gives the Play / Pause / Stop controls. Everything stays on the local
 * network; the TV reads the video at a secret, temporary address.
 */
import { api } from './api.js';
import { soundLang } from './compat.js';
import { t } from './i18n.js';
import { el, errorMessage, icon, setLoading, toast } from './ui.js';

let dialog = null;
let target = null;
let playingOn = null;

function build() {
    const list = el('ul', { class: 'tv-list', 'data-tv-list': '' });
    dialog = el('dialog', { class: 'modal tv-dialog', 'aria-labelledby': 'tv-title' },
        el('div', { class: 'modal__head' },
            el('h2', { class: 'modal__title', id: 'tv-title', text: t('tv.title') }),
            el('button', {
                class: 'icon-btn', type: 'button', title: t('viewer.close'), 'aria-label': t('viewer.close'),
                onclick: () => dialog.close(),
            }, icon('close'))),
        el('div', { class: 'modal__body' },
            el('p', { class: 'tv-dialog__file', 'data-tv-file': '' }),
            el('div', { class: 'row tv-dialog__search' },
                el('span', { class: 'muted', 'data-tv-status': '' }),
                el('button', { class: 'btn btn--ghost btn--sm', type: 'button', 'data-tv-search': '', onclick: search },
                    icon('refresh', 'icon--sm'), el('span', { text: t('tv.search') }))),
            list,
            el('div', { class: 'tv-remote', 'data-tv-remote': '', hidden: true }),
            el('p', { class: 'field__help', text: t('tv.help') })));
    document.body.append(dialog);
}

/** Opens the window for a video or audio file of a download. */
export function openCast(torrentId, index, title) {
    if (!dialog) build();
    target = { torrentId, index };
    dialog.querySelector('[data-tv-file]').textContent = title;
    if (!dialog.open) dialog.showModal();
    api.tvList().then(({ tvs }) => render(tvs)).catch(() => render([]));
    search();
}

async function search() {
    const button = dialog.querySelector('[data-tv-search]');
    const status = dialog.querySelector('[data-tv-status]');
    status.textContent = t('tv.searching');
    setLoading(button, true);
    try {
        const { tvs } = await api.tvSearch();
        render(tvs);
        status.textContent = tvs.some((tv) => tv.online) ? '' : t('tv.noneOnline');
    } catch (err) {
        status.textContent = errorMessage(err);
    } finally {
        setLoading(button, false);
    }
}

function stateOf(tv) {
    if (tv.online) return t('tv.online');
    return tv.mac ? t('tv.sleeping') : t('tv.off');
}

function render(tvs) {
    const list = dialog.querySelector('[data-tv-list]');
    list.replaceChildren(...tvs.map((tv) => el('li', { class: 'tv-item' },
        icon('cast', 'tv-item__icon'),
        el('span', { class: 'tv-item__text' },
            el('strong', { text: tv.name }),
            el('span', { class: 'muted', text: [tv.model, stateOf(tv)].filter(Boolean).join(' · ') })),
        el('button', {
            class: 'btn btn--primary btn--sm', type: 'button',
            disabled: !tv.online && !tv.mac,
            text: tv.online ? t('tv.send') : t('tv.wakeSend'),
            onclick: (event) => send(tv, event.currentTarget),
        }))));
}

async function send(tv, button) {
    const status = dialog.querySelector('[data-tv-status]');
    status.textContent = tv.online ? t('tv.sending', { name: tv.name }) : t('tv.waking', { name: tv.name });
    setLoading(button, true);
    try {
        const { tv: name } = await api.tvSend(tv.id, target.torrentId, target.index);
        playingOn = tv;
        status.textContent = t('tv.playing', { name });
        toast(t('tv.playing', { name }));
        remote();
        api.tvList().then(({ tvs }) => render(tvs)).catch(() => {});
    } catch (err) {
        status.textContent = errorMessage(err);
    } finally {
        setLoading(button, false);
    }
}

/** Controls of the TV the video is playing on. */
function remote() {
    const box = dialog.querySelector('[data-tv-remote]');
    const command = (action, name, label) => el('button', {
        class: 'btn btn--ghost btn--sm', type: 'button',
        onclick: () => api.tvControl(playingOn.id, action).catch((e) => toast(errorMessage(e), 'error')),
    }, icon(name, 'icon--sm'), el('span', { text: label }));
    box.replaceChildren(
        el('span', { class: 'tv-remote__name', text: playingOn.name }),
        command('lecture', 'play', t('tv.play')),
        command('pause', 'pause', t('tv.pause')),
        command('stop', 'close', t('tv.stop')),
        el('button', { class: 'link tv-remote__compat', type: 'button', text: t('tv.sendCompat'), onclick: sendCompat }));
    box.hidden = false;
}

/** The TV does not play the file: we send it the playable copy (MP4). */
async function sendCompat() {
    const status = dialog.querySelector('[data-tv-status]');
    const lang = soundLang();
    const tv = playingOn;
    try {
        let s = await api.compatStatus(target.torrentId, target.index, lang, true);
        while (dialog.open && !['pret', 'direct'].includes(s.state)) {
            if (s.state === 'sans_ffmpeg') { status.textContent = t('tv.needFfmpeg'); return; }
            if (s.state === 'erreur') { status.textContent = t('compat.failed', { error: s.error ?? '' }); return; }
            status.textContent = t('tv.preparing', { percent: Math.round((s.progress ?? 0) * 100) });
            await new Promise((r) => { setTimeout(r, 1000); });
            s = await api.compatStatus(target.torrentId, target.index, lang);
        }
        if (!dialog.open) return;
        if (s.state === 'direct') { status.textContent = t('tv.alreadyCompat'); return; }
        const { tv: name } = await api.tvSend(tv.id, target.torrentId, target.index, lang);
        status.textContent = t('tv.playing', { name });
    } catch (err) {
        status.textContent = errorMessage(err);
    }
}
