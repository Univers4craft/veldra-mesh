/**
 * Small pieces shared by the wall and the listing of Series tracking: air
 * dates, series status, collection progress.
 */
import { locale, t } from '../i18n.js';
import { el } from '../ui.js';

const DAY = 86_400_000;

/** Days between today and a "YYYY-MM-DD" date (negative if past). */
export function daysUntil(date) {
    const [y, m, d] = String(date).split('-').map(Number);
    if (!y || !m || !d) return Number.NaN;
    const today = new Date();
    today.setHours(0, 0, 0, 0);
    return Math.round((new Date(y, m - 1, d) - today) / DAY);
}

export function formatAirDate(date) {
    const [y, m, d] = String(date).split('-').map(Number);
    if (!y || !m || !d) return '';
    return new Intl.DateTimeFormat(locale(), { weekday: 'short', day: 'numeric', month: 'short', year: y === new Date().getFullYear() ? undefined : 'numeric' })
        .format(new Date(y, m - 1, d));
}

export function episodeCode(a) {
    return `S${String(a.season).padStart(2, '0')}E${String(a.episode).padStart(2, '0')}`;
}

/** "S04E01 · in 3 days" or "S03E07 · Fri. Oct. 5". */
export function airLabel(a) {
    const days = daysUntil(a.date);
    let when = formatAirDate(a.date);
    if (days === 0) when = t('series.today');
    else if (days === 1) when = t('series.tomorrow');
    else if (days > 1 && days <= 14) when = t('series.inDays', { n: days });
    return when ? `${episodeCode(a)} · ${when}` : episodeCode(a);
}

export function statusBadge(show) {
    if (!show?.status) return null;
    return el('span', { class: `badge sw-status sw-status--${show.status}`, text: t(`series.status.${show.status}`) });
}

/** Episodes owned out of the known total, from the seasons report. */
export function progressOf(report) {
    let have = 0; let total = 0;
    for (const s of report?.seasons ?? []) {
        have += s.have.length;
        total += s.total;
    }
    return { have, total, pct: total ? Math.round((have / total) * 100) : 0 };
}
