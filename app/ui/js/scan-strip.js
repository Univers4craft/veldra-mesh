/**
 * Catalogue banner: each info source (import, TMDB, TVmaze,
 * MusicBrainz, Open Library, IGDB) live, with what it examined and
 * completed. Only the sources at work are shown; when everything is
 * done, the banner disappears. A click opens the detail in Settings › Scan.
 * The cross hides it for the chosen duration (1 h, 3 h…), kept on this PC:
 * it does not come back before.
 */
import { api } from './api.js';
import { locale, t } from './i18n.js';
import { el, prefs } from './ui.js';
import { SOURCES, scanState } from './scan.js';

const EVERY = 4000;
const SNOOZE_KEY = 'veldra.scanStrip.until';
const SNOOZE_HOURS = [1, 3, 5, 12, 24];

const snoozed = () => Number(prefs.get(SNOOZE_KEY) ?? 0) > Date.now();

export function initScanStrip() {
    const view = document.querySelector('[data-view="catalogue"]');
    const strip = view.querySelector('[data-scan-strip]');
    const wrap = view.querySelector('[data-scan-wrap]');
    const close = view.querySelector('[data-scan-close]');
    const menu = view.querySelector('[data-scan-snooze]');
    let timer = null;
    let next = { at: 0, peers: 0 };

    function showMenu(open) {
        menu.hidden = !open;
        close.setAttribute('aria-expanded', String(open));
        if (!open) return;
        menu.replaceChildren(
            el('span', { class: 'scan-snooze__title', text: t('scan.strip.snoozeTitle') }),
            ...SNOOZE_HOURS.map((h) => el('button', {
                class: 'scan-snooze__item', type: 'button', role: 'menuitem', text: t('scan.strip.hours', { n: h }),
                onclick: () => {
                    prefs.set(SNOOZE_KEY, String(Date.now() + h * 3_600_000));
                    showMenu(false);
                    wrap.hidden = true;
                },
            })));
        menu.querySelector('button')?.focus();
    }
    close.addEventListener('click', () => showMenu(menu.hidden));
    menu.addEventListener('keydown', (e) => { if (e.key === 'Escape') showMenu(false); });
    document.addEventListener('pointerdown', (e) => {
        if (!menu.hidden && !wrap.contains(e.target)) showMenu(false);
    });

    strip.addEventListener('click', () => {
        location.hash = 'reglages';
        document.dispatchEvent(new CustomEvent('settings:page', { detail: 's-scan' }));
    });

    async function refresh() {
        if (view.hidden) return;
        try {
            render(await api.scanStatus());
        } catch {
            /* service unavailable: retry on the next tick */
        }
    }

    function render(data) {
        const at = data.sync?.next ?? 0;
        // A check just finished: the list reloads on its own.
        if (next.at && at > next.at && next.peers) document.dispatchEvent(new CustomEvent('catalogue:synced'));
        next = { at, peers: data.sync?.peers ?? 0 };
        const byId = Object.fromEntries((data.scanners ?? []).map((s) => [s.id, s]));
        const imp = data.import ?? {};
        const pills = [
            imp.running && pill('import', 'running', t('scan.src.import'), t('scan.strip.importing')),
            ...SOURCES.filter((def) => scanState(byId[def.id]) === 'running').map((def) => {
                const s = byId[def.id];
                const figures = t('scan.strip.figures', { seen: num(s.seen), updated: num(s.updated) });
                return pill(def.id, 'running', t(`scan.src.${def.id}`), `${t('scan.state.running')} · ${figures}`, s.current);
            }),
        ].filter(Boolean);
        // Hidden by the cross: nothing is displayed before the chosen delay ends.
        wrap.hidden = pills.length === 0 || snoozed();
        if (wrap.hidden) {
            showMenu(false);
            return;
        }
        strip.replaceChildren(...pills, el('span', { class: 'scan-strip__more', text: t('scan.strip.details') }));
    }

    document.addEventListener('view:show', (e) => {
        clearInterval(timer);
        if (e.detail !== 'catalogue') return;
        refresh();
        timer = setInterval(refresh, EVERY);
    });
}

function pill(id, state, name, text, title) {
    return el('span', { class: `scan-pill scan-card--${state}`, title: title || null, dataset: { source: id } },
        el('span', { class: 'scan-card__dot', 'aria-hidden': 'true' }),
        el('strong', { text: name }),
        el('span', { class: 'scan-pill__text', text }));
}

function num(value) {
    return Number(value ?? 0).toLocaleString(locale());
}
