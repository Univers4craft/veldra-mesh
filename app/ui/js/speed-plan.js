/**
 * Réglages › Téléchargements : planning de vitesse. Une grille de 7 jours ×
 * 24 heures (lundi 0 h en premier) ; chaque case garde les limites
 * habituelles (« 0 ») ou prend celles du planning (« 1 »). Le service
 * applique la limite en vigueur chaque minute, à l'heure locale du PC.
 */
import { t } from './i18n.js';

const DAYS = 7;
const HOURS = 24;
const SLOTS = DAYS * HOURS;

/** Jour de la semaine (0 = lundi) et heure locale. */
export function nowSlot(date = new Date()) {
    return { day: (date.getDay() + 6) % 7, hour: date.getHours() };
}

/** Limites en vigueur à ce moment, comme le calcule le service. */
export function activeLimits(settings, date = new Date()) {
    const plan = settings.speed_schedule;
    const { day, hour } = nowSlot(date);
    if (plan?.enabled && plan.hours?.[day * HOURS + hour] === '1') {
        return { down: plan.download_limit_kib, up: plan.upload_limit_kib, scheduled: true };
    }
    return { down: settings.download_limit_kib, up: settings.upload_limit_kib, scheduled: false };
}

export function bindSpeedPlan(view, save) {
    const root = view.querySelector('[data-speed-plan]');
    const enabled = root.querySelector('[data-plan-enabled]');
    const body = root.querySelector('[data-plan-body]');
    const form = root.querySelector('[data-form="plan-limits"]');
    const grid = root.querySelector('[data-plan-grid]');
    const now = root.querySelector('[data-plan-now]');
    let settings = null;
    let hours = '0'.repeat(SLOTS).split('');

    const plan = () => ({
        ...settings.speed_schedule,
        enabled: enabled.checked,
        hours: hours.join(''),
        download_limit_kib: Math.max(0, Number.parseInt(form.elements.download_limit_kib.value, 10) || 0),
        upload_limit_kib: Math.max(0, Number.parseInt(form.elements.upload_limit_kib.value, 10) || 0),
    });
    const commit = () => { if (settings) save({ speed_schedule: plan() }); };

    // Grille : en-tête des heures, puis une ligne par jour.
    const days = t('set.planDays').split(',');
    const cells = [];
    const head = (text, label, onClick) => {
        const b = document.createElement('button');
        b.type = 'button';
        b.className = 'speed-plan__head';
        b.textContent = text;
        b.setAttribute('aria-label', label);
        b.addEventListener('click', onClick);
        return b;
    };
    grid.append(document.createElement('span'));
    for (let h = 0; h < HOURS; h += 1) {
        // Une heure sur trois écrite : la grille reste lisible même étroite.
        grid.append(head(h % 3 === 0 ? String(h) : '', t('set.planHour', { h }), () => toggleMany((d) => d * HOURS + h)));
    }
    for (let d = 0; d < DAYS; d += 1) {
        const day = head(days[d] ?? String(d + 1), days[d] ?? '', () => toggleMany((i) => d * HOURS + i, HOURS));
        day.classList.add('speed-plan__head--day');
        grid.append(day);
        for (let h = 0; h < HOURS; h += 1) {
            const cell = document.createElement('button');
            cell.type = 'button';
            cell.className = 'speed-plan__cell';
            cell.dataset.slot = String(d * HOURS + h);
            cell.setAttribute('aria-label', `${days[d] ?? ''} ${t('set.planHour', { h })}`);
            cells.push(cell);
            grid.append(cell);
        }
    }

    function toggleMany(index, count = DAYS) {
        const slots = Array.from({ length: count }, (_, i) => index(i));
        const value = slots.every((i) => hours[i] === '1') ? '0' : '1';
        slots.forEach((i) => { hours[i] = value; });
        paint();
        commit();
    }

    // Clic ou glisser : la première case donne la valeur appliquée aux suivantes.
    let drag = null;
    const slotAt = (event) => document.elementFromPoint(event.clientX, event.clientY)?.closest?.('.speed-plan__cell');
    grid.addEventListener('pointerdown', (event) => {
        const cell = event.target.closest('.speed-plan__cell');
        if (!cell || event.button !== 0) return;
        event.preventDefault();
        drag = hours[cell.dataset.slot] === '1' ? '0' : '1';
        hours[cell.dataset.slot] = drag;
        paint();
    });
    grid.addEventListener('pointermove', (event) => {
        if (drag === null) return;
        const cell = slotAt(event);
        if (cell && grid.contains(cell) && hours[cell.dataset.slot] !== drag) {
            hours[cell.dataset.slot] = drag;
            paint();
        }
    });
    const stop = () => {
        if (drag === null) return;
        drag = null;
        commit();
    };
    document.addEventListener('pointerup', stop);
    document.addEventListener('pointercancel', stop);
    // Clavier (Entrée, Espace) : le clic sans pointeur change une case.
    grid.addEventListener('click', (event) => {
        const cell = event.target.closest('.speed-plan__cell');
        if (!cell || event.detail !== 0) return;
        hours[cell.dataset.slot] = hours[cell.dataset.slot] === '1' ? '0' : '1';
        paint();
        commit();
    });

    enabled.addEventListener('change', commit);
    form.addEventListener('change', commit);
    form.addEventListener('submit', (event) => event.preventDefault());

    const speed = (kib) => (kib > 0 ? t('set.planKib', { n: kib }) : t('set.planUnlimited'));

    function paint() {
        const { day, hour } = nowSlot();
        const current = day * HOURS + hour;
        cells.forEach((cell, i) => {
            const limited = hours[i] === '1';
            cell.classList.toggle('is-limited', limited);
            cell.classList.toggle('is-now', i === current);
            cell.setAttribute('aria-pressed', String(limited));
        });
        if (!settings) return;
        const active = activeLimits({ ...settings, speed_schedule: plan() });
        now.textContent = t(active.scheduled ? 'set.planNowLimited' : 'set.planNowNormal', {
            down: speed(active.down), up: speed(active.up),
        });
        now.classList.toggle('is-limited', active.scheduled);
    }

    // L'heure avance : la case « maintenant » et la limite affichée suivent.
    setInterval(() => { if (settings && !root.closest('[hidden]')) paint(); }, 60 * 1000);

    return {
        fill(s) {
            if (!s || drag !== null) return;
            settings = s;
            const p = s.speed_schedule ?? {};
            enabled.checked = Boolean(p.enabled);
            body.hidden = !p.enabled;
            const raw = String(p.hours ?? '');
            hours = Array.from({ length: SLOTS }, (_, i) => (raw[i] === '1' ? '1' : '0'));
            form.elements.download_limit_kib.value = p.download_limit_kib ?? 0;
            form.elements.upload_limit_kib.value = p.upload_limit_kib ?? 0;
            paint();
        },
    };
}
