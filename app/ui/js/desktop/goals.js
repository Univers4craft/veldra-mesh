/**
 * "Sharing goals" app: a ratio and/or a duration to reach for
 * each finished download. The service counts the upload and the sharing
 * time; once the goal is reached, it notifies and, if chosen,
 * pauses the torrent. Each torrent can have its own goal.
 */
import { api } from '../api.js';
import { locale, t } from '../i18n.js';
import { el, errorMessage, formatBytes, formatDuration, toast } from '../ui.js';

function numberInput(value, step, label) {
    const input = el('input', { class: 'input input--sm goal-num', type: 'number', min: '0', step, 'aria-label': label });
    input.value = String(value);
    return input;
}

function targetText(target) {
    const parts = [];
    if (target.ratio > 0) parts.push(t('goals.ratioOf', { n: target.ratio.toLocaleString(locale()) }));
    if (target.hours > 0) parts.push(t('goals.hoursOf', { n: target.hours }));
    return parts.length ? parts.join(` ${t('goals.or')} `) : t('goals.none');
}

export function buildGoals(body) {
    const ratio = numberInput(1, '0.1', t('goals.ratio'));
    const hours = numberInput(0, '1', t('goals.hours'));
    const action = el('select', { class: 'input input--sm', 'aria-label': t('goals.action') },
        el('option', { value: 'notifier', text: t('goals.notify') }),
        el('option', { value: 'pause', text: t('goals.pause') }));
    const list = el('div', { class: 'goals__list' });
    const form = el('form', { class: 'goals__rules' },
        el('label', { class: 'goals__field' }, el('span', { text: t('goals.ratio') }), ratio),
        el('label', { class: 'goals__field' }, el('span', { text: t('goals.hours') }), hours),
        el('label', { class: 'goals__field' }, el('span', { text: t('goals.action') }), action),
        el('button', { class: 'btn btn--primary btn--sm', type: 'submit', text: t('goals.save') }));
    let editing = null;

    form.addEventListener('submit', async (event) => {
        event.preventDefault();
        await act(() => api.goalsSet({
            target: { ratio: Number(ratio.value) || 0, hours: Math.round(Number(hours.value) || 0) },
            action: action.value,
        }), t('goals.saved'));
    });

    async function act(run, done) {
        try {
            await run();
            if (done) toast(done);
            await refresh(true);
        } catch (err) {
            toast(errorMessage(err), 'error');
        }
    }

    function ownEditor(item) {
        const r = numberInput(item.target.ratio, '0.1', t('goals.ratio'));
        const h = numberInput(item.target.hours, '1', t('goals.hours'));
        return el('form', {
            class: 'goals__own',
            onsubmit: (event) => {
                event.preventDefault();
                editing = null;
                act(() => api.goalSet(item.id, { ratio: Number(r.value) || 0, hours: Math.round(Number(h.value) || 0) }));
            },
        },
        el('label', { class: 'goals__field' }, el('span', { text: t('goals.ratio') }), r),
        el('label', { class: 'goals__field' }, el('span', { text: t('goals.hours') }), h),
        el('button', { class: 'btn btn--primary btn--sm', type: 'submit', text: t('goals.save') }),
        item.own_target && el('button', {
            class: 'btn btn--ghost btn--sm', type: 'button', text: t('goals.useGeneral'),
            onclick: () => { editing = null; act(() => api.goalSet(item.id, null)); },
        }));
    }

    function row(item) {
        const pct = Math.round(item.progress * 100);
        return el('article', { class: `goal${item.reached ? ' goal--reached' : ''}` },
            el('div', { class: 'goal__head' },
                el('strong', { class: 'goal__name', text: item.name, title: item.name }),
                item.reached
                    ? el('span', { class: 'badge badge--success', text: t('goals.reached') })
                    : el('span', { class: 'widget__meta', text: `${pct} %` })),
            el('progress', { class: 'progress', max: '100', value: String(pct), 'aria-label': `${pct} %` }),
            el('span', { class: 'widget__meta', text: t('goals.line', {
                ratio: item.ratio.toLocaleString(locale(), { maximumFractionDigits: 2 }),
                sent: formatBytes(item.uploaded_bytes),
                time: formatDuration(item.seeded_secs),
            }) }),
            el('div', { class: 'goal__foot' },
                el('span', { class: 'widget__meta', text: `${item.own_target ? t('goals.own') : t('goals.general')} : ${targetText(item.target)}` }),
                !item.seeding && !item.reached && el('span', { class: 'badge badge--muted', text: t('goals.notSeeding') }),
                el('button', {
                    class: 'btn btn--ghost btn--sm', type: 'button', text: t('goals.setOwn'),
                    onclick: () => { editing = editing === item.id ? null : item.id; refresh(false).catch(() => {}); },
                })),
            editing === item.id && ownEditor(item));
    }

    let rulesShown = false;
    async function refresh(force = true) {
        const report = await api.goals();
        // The fields do not move while they are being filled in.
        if (!rulesShown || force) {
            ratio.value = String(report.rules.target.ratio);
            hours.value = String(report.rules.target.hours);
            action.value = report.rules.action;
            rulesShown = true;
        }
        if (editing && list.querySelector('.goals__own')?.contains(document.activeElement)) return;
        list.replaceChildren(...(report.items.length
            ? report.items.map(row)
            : [el('p', { class: 'widget__hint', text: t('goals.empty') })]));
    }

    body.append(el('p', { class: 'widget__hint', text: t('goals.help') }), form, list);
    return () => refresh(false);
}
