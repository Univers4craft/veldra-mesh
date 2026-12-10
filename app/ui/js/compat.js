/**
 * Videos made playable: before playing a fully received video, we
 * ask the service whether the embedded player can play it. If not, it
 * prepares an MP4 copy (H.264 + AAC) with FFmpeg: we show the
 * progress, then play the copy. FFmpeg missing: one-click
 * installation. The downloaded file is never modified.
 */
import { api } from './api.js';
import { locale, t } from './i18n.js';
import { el, errorMessage, formatBytes, icon } from './ui.js';

const POLL_MS = 1000;
const wait = (ms) => new Promise((r) => { setTimeout(r, ms); });

/** Preferred sound language: that of the interface. */
export const soundLang = () => (locale() || 'fr').slice(0, 2).toLowerCase();

/**
 * Address to play for this file: the original if it is playable, otherwise the
 * prepared copy. Shows progress in `box`; `alive()` becomes false
 * if the viewer is closed. Returns `null` if abandoned.
 */
export async function playableUrl(torrentId, file, box, alive) {
    const lang = soundLang();
    let s;
    try {
        s = await api.compatStatus(torrentId, file.index, lang);
    } catch {
        return api.mediaUrl(torrentId, file.index); // old service or unreadable file: we try
    }
    while (alive()) {
        if (['direct', 'pas_fini'].includes(s.state)) return api.mediaUrl(torrentId, file.index);
        if (s.state === 'pret') return api.mediaUrl(torrentId, file.index, lang);
        if (s.state === 'sans_ffmpeg') {
            const installed = await offerFfmpeg(box, alive);
            if (!installed) return null;
        } else if (s.state === 'erreur') {
            return failed(box, s.error, () => api.mediaUrl(torrentId, file.index));
        } else {
            showProgress(box, s);
        }
        await wait(POLL_MS);
        if (!alive()) return null;
        try {
            s = await api.compatStatus(torrentId, file.index, lang, s.state === 'a_faire' || s.state === 'sans_ffmpeg');
        } catch (err) {
            return failed(box, errorMessage(err), () => api.mediaUrl(torrentId, file.index));
        }
    }
    return null;
}

function showProgress(box, s) {
    const percent = Math.round((s.progress ?? 0) * 100);
    box.replaceChildren(el('div', { class: 'compat card' },
        el('strong', { text: t(`compat.plan.${s.plan ?? 'remux'}`) }),
        el('p', { class: 'muted', text: t('compat.why') }),
        el('progress', { class: 'progress', max: '100', value: String(percent) }),
        el('span', { class: 'muted', text: s.state === 'en_cours' ? `${percent} %` : t('compat.starting') })));
}

/** Offers to install FFmpeg; returns true once installed. */
function offerFfmpeg(box, alive) {
    return new Promise((resolve) => {
        const status = el('span', { class: 'muted' });
        const bar = el('progress', { class: 'progress', max: '100', value: '0', hidden: true });
        const button = el('button', {
            class: 'btn btn--primary', type: 'button',
            onclick: async () => {
                button.disabled = true;
                bar.hidden = false;
                try {
                    let st = await api.ffmpegStatus(true);
                    while (alive()) {
                        const i = st.install;
                        if (st.found && !i.running) { resolve(true); return; }
                        if (i.error) throw i.error;
                        bar.value = String(i.total ? Math.round((i.received / i.total) * 100) : 0);
                        status.textContent = i.total ? `${formatBytes(i.received)} / ${formatBytes(i.total)}` : t('compat.downloading');
                        await wait(POLL_MS);
                        st = await api.ffmpegStatus();
                    }
                    resolve(false);
                } catch (err) {
                    status.textContent = t('compat.installFailed', { error: errorMessage(err) });
                    button.disabled = false;
                }
            },
        }, icon('download', 'icon--sm'), el('span', { text: t('compat.install') }));
        box.replaceChildren(el('div', { class: 'compat card' },
            el('strong', { text: t('compat.needFfmpeg') }),
            el('p', { class: 'muted', text: t('compat.ffmpegText') }),
            el('div', { class: 'row' }, button, status),
            bar));
        const stop = setInterval(() => { if (!alive()) { clearInterval(stop); resolve(false); } }, 500);
    });
}

function failed(box, error, original) {
    return new Promise((resolve) => {
        box.replaceChildren(el('div', { class: 'alert alert--warning compat', role: 'status' },
            el('p', { text: t('compat.failed', { error: error ?? '' }) }),
            el('button', { class: 'btn btn--ghost btn--sm', type: 'button', text: t('compat.tryOriginal'), onclick: async () => resolve(await original()) })));
    });
}
