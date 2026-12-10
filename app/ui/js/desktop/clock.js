/**
 * Desktop clock: world times, stopwatch with laps and timer
 * (sound alert and message at the end). Stops when the window closes.
 */
import { locale, t } from '../i18n.js';
import { el, toast } from '../ui.js';

const ZONES = ['Europe/Paris', 'Europe/London', 'America/Montreal', 'America/New_York', 'America/Los_Angeles', 'Asia/Tokyo', 'Australia/Sydney'];
const TICK = 100;

export function buildClock(body) {
    const state = { tab: 'monde', chrono: { start: 0, elapsed: 0, laps: [] }, timer: { end: 0, left: 0, total: 300_000 } };
    const root = el('div', { class: 'clock' });
    body.append(root);

    const tabs = ['monde', 'chrono', 'minuteur'];
    function tabBar() {
        return el('div', { class: 'cal-seg clock__tabs', role: 'tablist' }, ...tabs.map((id) => el('button', {
            class: `cal-seg__btn${state.tab === id ? ' cal-seg__btn--on' : ''}`, type: 'button', role: 'tab',
            'aria-selected': String(state.tab === id), text: t(`clock.${id}`),
            onclick: () => { state.tab = id; draw(); },
        })));
    }

    function world() {
        const now = new Date();
        return el('ul', { class: 'clock__world' }, ...ZONES.map((zone) => {
            const time = now.toLocaleTimeString(locale(), { timeZone: zone, hour: '2-digit', minute: '2-digit' });
            const day = now.toLocaleDateString(locale(), { timeZone: zone, weekday: 'short' });
            return el('li', { class: 'clock__city' },
                el('span', { text: zone.split('/')[1].replace('_', ' ') }),
                el('span', { class: 'clock__day', text: day }),
                el('strong', { class: 'clock__time', text: time }));
        }));
    }

    const chronoNow = () => state.chrono.elapsed + (state.chrono.start ? Date.now() - state.chrono.start : 0);
    function chrono() {
        const c = state.chrono;
        const running = Boolean(c.start);
        return el('div', { class: 'clock__panel' },
            el('strong', { class: 'clock__big', text: duration(chronoNow(), true) }),
            el('div', { class: 'clock__buttons' },
                el('button', { class: 'btn btn--primary btn--sm', type: 'button', text: t(running ? 'clock.pause' : 'clock.start'), onclick: () => {
                    if (running) { c.elapsed = chronoNow(); c.start = 0; } else c.start = Date.now();
                    draw();
                } }),
                el('button', { class: 'btn btn--ghost btn--sm', type: 'button', text: t('clock.lap'), disabled: !running, onclick: () => { c.laps.unshift(chronoNow()); draw(); } }),
                el('button', { class: 'btn btn--ghost btn--sm', type: 'button', text: t('clock.reset'), onclick: () => { state.chrono = { start: 0, elapsed: 0, laps: [] }; draw(); } })),
            el('ol', { class: 'clock__laps', reversed: true }, ...c.laps.map((lap) => el('li', { text: duration(lap, true) }))));
    }

    const timerLeft = () => (state.timer.end ? Math.max(0, state.timer.end - Date.now()) : state.timer.left || state.timer.total);
    function timer() {
        const tm = state.timer;
        const running = Boolean(tm.end);
        const minutes = el('input', { class: 'input clock__input', type: 'number', min: '0', max: '999', value: String(Math.floor(tm.total / 60_000)), 'aria-label': t('clock.minutes'), disabled: running });
        const seconds = el('input', { class: 'input clock__input', type: 'number', min: '0', max: '59', value: String(Math.floor(tm.total / 1000) % 60), 'aria-label': t('clock.seconds'), disabled: running });
        const setTotal = () => {
            tm.total = (Math.max(0, Number(minutes.value) || 0) * 60 + Math.min(59, Math.max(0, Number(seconds.value) || 0))) * 1000;
            tm.left = 0;
        };
        minutes.addEventListener('change', setTotal);
        seconds.addEventListener('change', setTotal);
        return el('div', { class: 'clock__panel' },
            el('strong', { class: 'clock__big', text: duration(timerLeft(), false) }),
            el('div', { class: 'clock__buttons' }, minutes, el('span', { text: t('clock.min') }), seconds, el('span', { text: t('clock.sec') })),
            el('div', { class: 'clock__buttons' },
                el('button', { class: 'btn btn--primary btn--sm', type: 'button', text: t(running ? 'clock.pause' : 'clock.start'), disabled: !tm.total, onclick: () => {
                    if (running) { tm.left = timerLeft(); tm.end = 0; } else tm.end = Date.now() + timerLeft();
                    draw();
                } }),
                el('button', { class: 'btn btn--ghost btn--sm', type: 'button', text: t('clock.reset'), onclick: () => { tm.end = 0; tm.left = 0; draw(); } })));
    }

    function draw() {
        const view = { monde: world, chrono, minuteur: timer }[state.tab]();
        root.replaceChildren(tabBar(), view);
    }

    // Only the time display is refreshed, so as not to disturb typing.
    const loop = setInterval(() => {
        if (!body.isConnected) {
            clearInterval(loop);
            return;
        }
        const tm = state.timer;
        if (tm.end && Date.now() >= tm.end) {
            tm.end = 0;
            tm.left = 0;
            ring();
            toast(t('clock.done'));
            if (state.tab === 'minuteur') draw();
        }
        const big = root.querySelector('.clock__big');
        if (state.tab === 'chrono' && big) big.textContent = duration(chronoNow(), true);
        else if (state.tab === 'minuteur' && big) big.textContent = duration(timerLeft(), false);
        else if (state.tab === 'monde' && new Date().getSeconds() === 0) draw();
    }, TICK);

    draw();
    return null;
}

function duration(ms, tenths) {
    const total = Math.floor(ms / 1000);
    const h = Math.floor(total / 3600);
    const m = Math.floor(total / 60) % 60;
    const s = total % 60;
    const pad = (n) => String(n).padStart(2, '0');
    const main = `${h ? `${h}:` : ''}${pad(m)}:${pad(s)}`;
    return tenths ? `${main}.${Math.floor(ms / 100) % 10}` : main;
}

/** Three short beeps. */
function ring() {
    try {
        const ctx = new AudioContext();
        [0, 0.35, 0.7].forEach((at) => {
            const osc = ctx.createOscillator();
            const gain = ctx.createGain();
            osc.frequency.value = 880;
            gain.gain.setValueAtTime(0.2, ctx.currentTime + at);
            gain.gain.exponentialRampToValueAtTime(0.001, ctx.currentTime + at + 0.25);
            osc.connect(gain).connect(ctx.destination);
            osc.start(ctx.currentTime + at);
            osc.stop(ctx.currentTime + at + 0.3);
        });
        setTimeout(() => ctx.close(), 1500);
    } catch {
        /* no sound available: the message is enough */
    }
}
