/**
 * Réglages › Sources du catalogue › Rescanner toute la base : relance la
 * reconnaissance (affiche, résumé, catégorie) de toutes les fiches
 * incomplètes, avec une barre d'avancement, la vitesse et le temps restant.
 *
 * Le service fait le travail en arrière-plan ; cette page ne fait que lire
 * l'avancement, toutes les 2 secondes tant qu'elle est affichée.
 */
import { api } from './api.js';
import { locale, t } from './i18n.js';
import { errorMessage, formatCount, formatDuration, toast } from './ui.js';

const POLL_MS = 2000;
/** Nombre exact, avec séparateur de milliers (« 18 420 »). */
const exact = (n) => n.toLocaleString(locale());
/** Fenêtre de calcul de la vitesse (les dernières mesures seulement). */
const WINDOW_SECS = 90;
/** En dessous, la vitesse moyenne depuis le lancement est plus fiable. */
const MIN_SPAN_SECS = 15;

/**
 * Vitesse (fiches/s) et temps restant (s) : sur les dernières mesures si
 * elles couvrent assez de temps, sinon depuis le lancement. `null` tant
 * qu'aucune fiche n'est reprise.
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

/** « 42 fiches/min », ou par seconde quand ça va vite. */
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
            /* service occupé ou absent : la prochaine lecture réessaiera */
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
