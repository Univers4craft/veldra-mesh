/**
 * Appli « Statistiques » de l'accueil : envoyé et reçu sur 7 jours, 30
 * jours, un an ou depuis le début, ratio, temps passé à partager, graphique
 * par jour (par mois sur un an) et partages qui servent le plus. Le service
 * compte sur ce PC uniquement ; rien n'est envoyé à personne.
 */
import { api } from '../api.js';
import { locale, t } from '../i18n.js';
import { el, errorMessage, formatBytes, prefs } from '../ui.js';

const RANGE_KEY = 'home.stats.range';
const RANGES = [7, 30, 365, 0];

function duration(secs) {
    const d = Math.floor(secs / 86400);
    const h = Math.floor((secs % 86400) / 3600);
    const m = Math.floor((secs % 3600) / 60);
    if (d) return t('mystats.dh', { d, h });
    if (h) return t('mystats.hm', { h, m });
    return t('mystats.m', { m });
}

const dateOf = (day) => new Date(day * 86400000);

/** Sur plus de 60 jours, les barres regroupent un mois. */
function buckets(report) {
    const days = report.days.map((d, i) => ({ ...d, day: report.first_day + i }));
    if (days.length <= 60) {
        return days.map((d) => ({ ...d, label: dateOf(d.day).toLocaleDateString(locale(), { day: 'numeric', month: 'short' }) }));
    }
    const months = new Map();
    for (const d of days) {
        const date = dateOf(d.day);
        const key = `${date.getUTCFullYear()}-${date.getUTCMonth()}`;
        const m = months.get(key) ?? { up: 0, down: 0, label: date.toLocaleDateString(locale(), { month: 'short', year: '2-digit' }) };
        m.up += d.up;
        m.down += d.down;
        months.set(key, m);
    }
    return [...months.values()];
}

function chart(list) {
    const max = Math.max(1, ...list.map((b) => Math.max(b.up, b.down)));
    const bar = (kind, value, label) => {
        const node = el('span', { class: `mystats__bar mystats__bar--${kind}`, title: `${label} · ${t(`mystats.${kind}`)} ${formatBytes(value)}` });
        node.style.setProperty('--h', `${Math.max(value > 0 ? 2 : 0, Math.round((value / max) * 100))}%`);
        return node;
    };
    return el('div', { class: 'mystats__chart', role: 'img', 'aria-label': t('mystats.chartLabel') },
        el('div', { class: 'mystats__bars' }, list.map((b) => el('div', { class: 'mystats__group' }, bar('up', b.up, b.label), bar('down', b.down, b.label)))),
        el('div', { class: 'mystats__axis' },
            el('span', { text: list[0]?.label ?? '' }),
            el('span', { text: list.length > 1 ? list[list.length - 1].label : '' })));
}

function figure(label, value, kind) {
    return el('div', { class: `mystats__figure mystats__figure--${kind}` },
        el('span', { class: 'mystats__figure-label', text: label }),
        el('strong', { class: 'mystats__figure-value', text: value }));
}

export function buildMyStats(body) {
    let range = Number(prefs.get(RANGE_KEY) ?? 30);
    if (!RANGES.includes(range)) range = 30;
    const tabs = el('div', { class: 'mystats__ranges', role: 'tablist' });
    const content = el('div', { class: 'mystats__content' });
    body.classList.add('mystats');
    body.replaceChildren(tabs, content);

    function drawTabs() {
        tabs.replaceChildren(...RANGES.map((r) => el('button', {
            class: 'mystats__range', type: 'button', role: 'tab', 'aria-selected': String(r === range),
            text: t(`mystats.range.${r}`),
            onclick: () => {
                range = r;
                prefs.set(RANGE_KEY, String(r));
                drawTabs();
                refresh();
            },
        })));
    }

    async function refresh() {
        let report;
        try {
            report = await api.stats(range);
        } catch (err) {
            content.replaceChildren(el('p', { class: 'widget__hint', text: errorMessage(err) }));
            return;
        }
        const ratio = report.down > 0
            ? (report.up / report.down).toLocaleString(locale(), { maximumFractionDigits: 2 })
            : report.up > 0 ? '∞' : '—';
        const best = report.top[0]?.up ?? 1;
        content.replaceChildren(
            el('div', { class: 'mystats__figures' },
                figure(t('mystats.up'), formatBytes(report.up), 'up'),
                figure(t('mystats.down'), formatBytes(report.down), 'down'),
                figure(t('mystats.ratio'), ratio, 'ratio'),
                figure(t('mystats.seedTime'), duration(report.seed_secs), 'time')),
            el('section', { class: 'mystats__panel' },
                el('div', { class: 'mystats__panel-head' },
                    el('h3', { text: report.days.length > 60 ? t('mystats.perMonth') : t('mystats.perDay') }),
                    el('span', { class: 'mystats__legend' },
                        el('span', { class: 'mystats__key mystats__key--up', text: t('mystats.up') }),
                        el('span', { class: 'mystats__key mystats__key--down', text: t('mystats.down') }))),
                chart(buckets(report))),
            el('section', { class: 'mystats__panel' },
                el('h3', { text: t('mystats.top') }),
                report.top.length
                    ? el('ol', { class: 'mystats__top' }, report.top.map((item, i) => {
                        const fill = el('span', { class: 'mystats__fill' });
                        fill.style.setProperty('--w', `${Math.round((item.up / best) * 100)}%`);
                        return el('li', { class: 'mystats__row' },
                            el('span', { class: 'mystats__rank', text: String(i + 1) }),
                            el('span', { class: 'mystats__name', text: item.name, title: item.name }),
                            el('span', { class: 'mystats__track' }, fill),
                            el('strong', { class: 'mystats__amount', text: formatBytes(item.up) }));
                    }))
                    : el('p', { class: 'widget__hint', text: t('mystats.noTop') }),
                el('p', { class: 'widget__hint', text: report.since_day
                    ? t('mystats.private', { date: dateOf(report.since_day).toLocaleDateString(locale(), { day: 'numeric', month: 'long', year: 'numeric' }) })
                    : t('mystats.privateEmpty') })));
    }

    drawTabs();
    return refresh;
}
