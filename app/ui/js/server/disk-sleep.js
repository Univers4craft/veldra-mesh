/**
 * Réglages › Serveur : veille des disques. Le relais regroupe son travail
 * sur le disque (nouvelles fiches, sources, enregistrements) en une courte
 * séance toutes les N heures ; entre deux, il garde tout en mémoire pour que
 * les disques du NAS puissent s'endormir.
 */
import { t } from '../i18n.js';
import { el, icon } from '../ui.js';

export const VEILLE_HOURS = [1, 2, 3, 4, 6, 12, 24];
const DEFAULT = { active: false, every_hours: 3, seed_between: true };

export function diskSleepBlock() {
    const active = el('input', { type: 'checkbox' });
    const every = el('select', { class: 'input select' },
        ...VEILLE_HOURS.map((h) => new Option(t(h === 24 ? 'srv.diskSleep.day' : 'srv.diskSleep.hours', { n: h }), String(h))));
    const seed = el('input', { type: 'checkbox' });
    const timeline = el('div', { class: 'srv-disk-sleep__timeline', 'aria-hidden': 'true' });
    const legend = el('div', { class: 'srv-disk-sleep__legend' },
        el('span', {}, el('i', { class: 'srv-disk-sleep__dot srv-disk-sleep__dot--work' }), el('span', { text: t('srv.diskSleep.legendWork') })),
        el('span', {}, el('i', { class: 'srv-disk-sleep__dot srv-disk-sleep__dot--rest' }), el('span', { text: t('srv.diskSleep.legendRest') })));
    const status = el('p', { class: 'srv-disk-sleep__status' });
    const now = el('button', { class: 'btn btn--ghost btn--sm', type: 'button' }, icon('refresh', 'icon--sm'), el('span', { text: t('srv.diskSleep.now') }));
    const switchRow = (label, input, help) => el('label', { class: 'setting switch' },
        el('span', { class: 'setting__label', text: label }),
        help && el('span', { class: 'setting__help', text: help }),
        el('span', { class: 'setting__control' }, input));
    const item = (ok, text) => el('li', { class: ok ? 'srv-disk-sleep__ok' : 'srv-disk-sleep__awake' },
        icon(ok ? 'check-circle' : 'alert', 'icon--sm'), el('span', { text }));
    const facts = el('ul', { class: 'srv-disk-sleep__facts' });
    const details = el('div', { class: 'srv-disk-sleep__body' },
        el('div', { class: 'form form--inline' },
            el('label', { class: 'field' }, el('span', { class: 'field__label', text: t('srv.diskSleep.every') }), every)),
        timeline, legend,
        switchRow(t('srv.diskSleep.seed'), seed, t('srv.diskSleep.seedHelp')),
        facts,
        el('p', { class: 'field__help' }, icon('info', 'icon--sm'), el('span', { text: t('srv.diskSleep.nasTip') })),
        el('div', { class: 'srv-disk-sleep__now' }, status, now));
    const root = el('div', { class: 'srv-veille' },
        el('h4', { class: 'srv-subtitle', text: t('srv.diskSleep.title') }),
        switchRow(t('srv.diskSleep.active'), active, t('srv.diskSleep.activeHelp')),
        details);

    function drawTimeline() {
        const h = Number(every.value) || 3;
        const cells = [];
        for (let hour = 0; hour < 24; hour += 1) {
            cells.push(el('span', { class: hour % h === 0 ? 'srv-disk-sleep__cell srv-disk-sleep__cell--work' : 'srv-disk-sleep__cell' }));
        }
        timeline.replaceChildren(...cells,
            el('span', { class: 'srv-disk-sleep__hours' }, ...['0 h', '6 h', '12 h', '18 h', '24 h'].map((x) => el('span', { text: x }))));
    }

    function drawFacts() {
        facts.replaceChildren(
            item(true, t('srv.diskSleep.factMemory')),
            item(true, t('srv.diskSleep.factBatch')),
            seed.checked ? item(false, t('srv.diskSleep.factSeedOn')) : item(true, t('srv.diskSleep.factSeedOff')),
            item(false, t('srv.diskSleep.factCache')));
    }

    const sync = () => {
        details.hidden = !active.checked;
        drawTimeline();
        drawFacts();
    };
    active.addEventListener('change', sync);
    every.addEventListener('change', sync);
    seed.addEventListener('change', sync);

    return {
        root,
        now,
        fill(veille, state) {
            const v = { ...DEFAULT, ...(veille ?? {}) };
            active.checked = v.active;
            every.value = String(VEILLE_HOURS.includes(v.every_hours) ? v.every_hours : DEFAULT.every_hours);
            seed.checked = v.seed_between;
            status.textContent = state ? statusText(state) : '';
            now.hidden = !state;
            sync();
        },
        value: () => ({ active: active.checked, every_hours: Number(every.value), seed_between: seed.checked }),
    };
}

function statusText(s) {
    const time = (secs) => new Date(secs * 1000).toLocaleTimeString(document.documentElement.lang || [], { hour: '2-digit', minute: '2-digit' });
    if (s.working) return t('srv.diskSleep.working');
    const parts = [];
    if (s.next_at) parts.push(t('srv.diskSleep.next', { time: time(s.next_at) }));
    if (s.last_at) {
        parts.push(t('srv.diskSleep.last', {
            time: time(s.last_at), minutes: Math.max(1, Math.round((s.last_secs ?? 0) / 60)), fiches: s.last_fiches ?? 0,
        }));
    }
    return parts.join(' · ');
}
