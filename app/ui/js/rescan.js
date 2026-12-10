/**
 * Settings › Catalogue sources › Rescan the whole database: restarts the
 * recognition (poster, summary, category) of all the
 * incomplete listings, with a progress bar, the speed and the remaining time.
 *
 * The service does the work in the background; this page only reads
 * the progress, every 2 seconds while it is displayed.
 */
import { api } from './api.js';
import { locale, t } from './i18n.js';
import { errorMessage, formatCount, formatDuration, toast } from './ui.js';

const POLL_MS = 2000;
/** Exact number, with thousands separator ("18,420"). */
const exact = (n) => n.toLocaleString(locale());
/** Window for computing the speed (only the latest measurements). */
const WINDOW_SECS = 90;
/** Below that, the average speed since launch is more reliable. */
const MIN_SPAN_SECS = 15;

/**
 * Speed (listings/s) and remaining time (s): over the latest measurements if
 * they cover enough time, otherwise since launch. `null` as long as
 * no listing has been processed.
 */
export function estimate(progress, now, samples) {
    const left = Math.max(0, progress.total - progress.done);
    const first = samples.find((s) => now - s.at <= WINDOW_SECS);
    let rate = 0;
    if (first && now - first.at >= MIN_SPAN_SECS && progress.done > first.done) {
        rate = (progress.done - first.done) / (now - first.at);
    } else if (progress.done > 0 && now > progress.started_at) {
        rate = progress.done / (now - progress.started_at);
    }
    if (rate <= 0) return { rate: null, eta: null };
    return { rate, eta: Math.round(left / rate) };
}

/** "42 listings/min", or per second when it goes fast. */
export function formatRate(rate) {
    if (rate >= 2) return t('rescan.perSec', { n: formatCount(Math.round(rate)) });
    const perMin = rate * 60;
    return t('rescan.perMin', { n: perMin >= 10 ? formatCount(Math.round(perMin)) : perMin.toFixed(1).replace(/\.0$/, '') });
}

export function initRescan(box) {
    const start = box.querySelector('[data-rescan-start]');
    const cancel = box.querySelector('[data-rescan-cancel]');
    const panel = box.querySelector('[data-rescan-progress]');
    const bar = box.querySelector('[data-rescan-bar]');
    const count = box.querySelector('[data-rescan-count]');
    const speed = box.querySelector('[data-rescan-speed]');
    const eta = box.querySelector('[data-rescan-eta]');
    const note = box.querySelector('[data-rescan-note]');
    let samples = [];
    let startedAt = null;
    let busy = false;

    function render(status) {
        const p = status.progress;
        const running = status.state === 'running' || status.state === 'preparing';
        start.hidden = running;
        cancel.hidden = !running;
        panel.hidden = !p && !running;
        if (status.state === 'preparing') {
            bar.removeAttribute('value');
            count.textContent = t('rescan.preparing');
            speed.textContent = '';
            eta.textContent = '';
            note.textContent = '';
            return;
        }
        if (!p) return;
        if (p.started_at !== startedAt) {
            startedAt = p.started_at;
            samples = [];
        }
        const pct = p.total ? Math.floor((p.done / p.total) * 100) : 100;
        bar.value = pct;
        bar.dataset.state = status.state === 'done' ? 'termine' : '';
        count.textContent = t('rescan.count', { done: exact(p.done), total: exact(p.total), pct });
        if (running) {
            const { rate, eta: left } = estimate(p, status.now, samples);
            samples.push({ at: status.now, done: p.done });
            samples = samples.filter((s) => status.now - s.at <= WINDOW_SECS);
            speed.textContent = rate ? formatRate(rate) : t('rescan.measuring');
            eta.textContent = left == null ? '' : left < 60 ? t('rescan.etaSoon') : t('rescan.eta', { time: formatDuration(left) });
            note.textContent = t('rescan.since', { time: formatDuration(Math.max(0, status.now - p.started_at)) });
        } else {
            speed.textContent = '';
            const took = formatDuration(Math.max(0, (p.finished_at ?? status.now) - p.started_at));
            eta.textContent = status.state === 'cancelled' ? t('rescan.cancelled') : t('rescan.done', { time: took });
            note.textContent = status.state === 'done' && p.done < p.total ? t('rescan.leftover', { n: exact(p.total - p.done) }) : '';
        }
    }

    async function refresh() {
        if (busy || !box.isConnected || box.offsetParent === null) return;
        busy = true;
        try {
            render(await api.rescanStatus());
        } catch {
            /* service busy or absent: the next read will retry */
        } finally {
            busy = false;
        }
    }

    start.addEventListener('click', async () => {
        start.disabled = true;
        try {
            render(await api.rescanStart());
        } catch (err) {
            toast(errorMessage(err), 'error');
        } finally {
            start.disabled = false;
        }
    });
    cancel.addEventListener('click', async () => {
        cancel.disabled = true;
        try {
            await api.rescanCancel();
            toast(t('rescan.cancelling'));
        } catch (err) {
            toast(errorMessage(err), 'error');
        } finally {
            cancel.disabled = false;
        }
    });

    setInterval(refresh, POLL_MS);
    return { refresh };
}
