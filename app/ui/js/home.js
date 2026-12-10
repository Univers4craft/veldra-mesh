/**
 * Operating-system-style Home: a wallpaper, icons you
 * place wherever you want, windows (move, resize, minimize,
 * maximize), a taskbar with a Start menu, network area and time.
 * The appearance is set in Customize, the behavior in Settings.
 * The whole layout stays on this PC (local preferences, desktop/state.js).
 *
 * Optional apps: the Shop emits `desktop:install-app` or
 * `desktop:remove-app` on `document` (detail: the identifier); the desktop
 * answers with `desktop:apps-changed` (detail: the installed list).
 */
import { api } from './api.js';
import { locale, t } from './i18n.js';
import { el, formatBytes, icon, prefs } from './ui.js';
import { APPS, OPTIONAL_APPS, app, buildApp } from './desktop/apps.js';
import { buildCustomize } from './desktop/customize.js';
import { createIcons } from './desktop/icons.js';
import { createNotifications, follow } from './desktop/notifications.js';
import { createLiveWallpaper } from './desktop/live-wallpaper.js';
import { createShopWallpaper, isShop, PREFIX } from './desktop/shop-wallpaper.js';
import { buildSettings } from './desktop/settings-app.js';
import { defaultState, isAvailable, loadState, saveState } from './desktop/state.js';
import { IMAGE_KEY, WALLPAPERS } from './desktop/wallpapers.js';
import { createWindowManager } from './desktop/windows.js';

const FAST = 3000;
const SLOW = 60_000;
const CLOCK_TICK = 1000;
const HOUR_CYCLE = { 24: 'h23', 12: 'h12' };

export function initHome() {
    const view = document.querySelector('[data-view="accueil"]');
    const q = (name) => view.querySelector(`[data-os-${name}]`);
    const root = view.querySelector('[data-os]');
    const desktop = q('desktop');
    const startMenu = q('start');
    const menu = q('menu');
    const state = loadState();
    const refreshers = new Map();
    const panels = new Map();
    const ctx = { speeds: [] };
    let timers = [];

    const live = createLiveWallpaper(q('live'), () => !view.hidden && !document.hidden);
    const shop = createShopWallpaper(root, q('live'), () => !view.hidden && !document.hidden);
    const notices = createNotifications(q('bell'), q('bell-count'), q('notifs'),
        document.querySelector('[data-home-badge]'));
    const wm = createWindowManager(q('windows'), { onChange: save, onFocus: renderTasks });
    const available = () => APPS.filter((a) => isAvailable(state, a.id));
    const icons = createIcons(q('icons'), {
        state, save, launch,
        apps: () => available().filter((a) => a.onDesktop !== false && !state.hiddenIcons.includes(a.id)),
    });

    /** What Customize and Settings receive to read and change the state. */
    const desk = {
        state,
        change,
        arrange: () => icons.arrange(),
        watch: (body, redraw) => panels.set(body, redraw),
    };
    const SYSTEM = {
        customize: (body) => buildCustomize(body, desk),
        settings: (body) => buildSettings(body, desk),
    };

    function save() {
        state.windows = wm.snapshot();
        saveState(state);
        renderTasks();
    }

    /**
     * Applies and saves `patch` (`null`: default desktop, keeping
     * the windows and installed apps). The open settings windows
     * redraw, except `source`, which just made the change.
     */
    function change(patch, source) {
        if (patch === null) Object.assign(state, defaultState(), { windows: wm.snapshot(), installedApps: state.installedApps });
        else Object.assign(state, patch);
        save();
        applyLook();
        icons.render();
        panels.forEach((redraw, body) => {
            if (!body.isConnected) panels.delete(body);
            else if (redraw !== source) redraw();
        });
    }

    // --- Windows ------------------------------------------------------

    function launch(id, saved) {
        hideMenus();
        const def = app(id);
        if (!def || !isAvailable(state, id)) return;
        if (def.view) {
            location.hash = def.view;
            return;
        }
        // A window kept smaller than the app's minimum is enlarged.
        const min = def.minSize ?? [0, 0];
        const placed = saved ? { ...saved, w: Math.max(saved.w, min[0]), h: Math.max(saved.h, min[1]) } : saved;
        wm.open(id, {
            title: title(id), iconName: def.icon, state: placed, size: def.size,
            fill: (body) => {
                if (def.system) {
                    SYSTEM[id](body);
                    return;
                }
                const refresh = buildApp(id, body, ctx);
                if (refresh) {
                    refreshers.set(id, refresh);
                    refresh().catch(() => { /* retried on the next tick */ });
                }
            },
        });
    }

    function refresh(all) {
        if (view.hidden) return;
        for (const id of wm.ids()) {
            if (!refreshers.has(id) || !wm.visible(id)) continue;
            if (all || app(id)?.fast) refreshers.get(id)().catch(() => {});
        }
    }

    function renderTasks() {
        q('tasks').replaceChildren(...wm.ids().map((id) => el('button', {
            class: `os-task${wm.isActive(id) ? ' os-task--active' : ''}`, type: 'button',
            title: title(id), 'aria-label': title(id), onclick: () => wm.toggle(id),
        }, icon(app(id).icon, 'icon--sm'), el('span', { class: 'os-task__label', text: title(id) }))));
        // A closed window is no longer refreshed.
        [...refreshers.keys()].forEach((id) => { if (!wm.ids().includes(id)) refreshers.delete(id); });
    }

    function title(id) {
        return app(id)?.title ?? t(`home.w.${id}`);
    }

    // --- Optional apps (Shop) ----------------------------

    function setInstalled(id, on) {
        if (!OPTIONAL_APPS.includes(id) || state.installedApps.includes(id) === on) return;
        state.installedApps = on ? [...state.installedApps, id] : state.installedApps.filter((a) => a !== id);
        if (!on) {
            // The app's data (notes, events…) stays in place.
            wm.close(id);
            delete state.icons[id];
            state.startupApps = state.startupApps.filter((a) => a !== id);
        }
        change({});
        if (!startMenu.hidden) renderStart(q('start-search').value);
        document.dispatchEvent(new CustomEvent('desktop:apps-changed', { detail: [...state.installedApps] }));
    }

    document.addEventListener('desktop:install-app', (e) => setInstalled(e.detail, true));
    document.addEventListener('boutique:apply', (e) => change({ wallpaper: `${PREFIX}${e.detail}` }));
    document.addEventListener('desktop:open', (e) => launch(e.detail));
    document.addEventListener('desktop:remove-app', (e) => setInstalled(e.detail, false));
    // Shop plugins: their apps arrive or go away.
    document.addEventListener('plugins:changed', () => {
        wm.ids().filter((id) => id.startsWith('plugin-') && !app(id)).forEach((id) => wm.close(id));
        icons.render();
        save();
    });

    // --- Menus -----------------------------------------------------------

    function renderStart(filter = '') {
        const words = filter.trim().toLowerCase();
        const entries = available().map((a) => [a.id, a.icon, title(a.id)])
            .filter(([, , label]) => !words || label.toLowerCase().includes(words));
        q('start-apps').replaceChildren(...entries.map(([id, iconName, label]) => el('button', {
            class: 'os-start__app', type: 'button', onclick: () => launch(id),
        }, el('span', { class: 'os-icon__tile', dataset: { app: id } }, icon(iconName)), el('span', { text: label }))));
    }

    function toggleStart() {
        const opening = startMenu.hidden;
        hideMenus();
        if (!opening) return;
        startMenu.hidden = false;
        const search = q('start-search');
        search.value = '';
        renderStart();
        search.focus();
    }

    function contextMenu(event) {
        if (event.target.closest('.os-win, .os-icon')) return;
        event.preventDefault();
        hideMenus();
        const box = desktop.getBoundingClientRect();
        const item = (label, action) => el('button', { class: 'os-menu__item', type: 'button', role: 'menuitem', text: label, onclick: () => { hideMenus(); action(); } });
        const next = WALLPAPERS[(WALLPAPERS.indexOf(state.wallpaper) + 1) % WALLPAPERS.length];
        menu.replaceChildren(
            item(t('home.customize'), () => launch('customize')),
            item(t('home.w.settings'), () => launch('settings')),
            item(t('home.nextWallpaper'), () => change({ wallpaper: next })),
            item(t('home.arrange'), () => icons.arrange()),
            item(t('home.closeAll'), () => { wm.closeAll(); save(); }));
        menu.style.setProperty('--menu-x', `${event.clientX - box.left}px`);
        menu.style.setProperty('--menu-y', `${event.clientY - box.top}px`);
        menu.hidden = false;
    }

    function hideMenus() {
        startMenu.hidden = true;
        menu.hidden = true;
        if (!q('notifs').hidden) notices.close();
    }

    // --- Appearance, clock, notification area ------------------------

    /**
     * Displays background `name`. The only place where a background is applied: another
     * background source (Shop, "boutique:<id>") is added here.
     */
    function applyWallpaper(name) {
        if (isShop(name)) {
            // Shop background: image as CSS background, video or scene in front.
            root.dataset.wallpaper = 'image';
            live.set(null);
            shop.set(name).then((ok) => { if (!ok && state.wallpaper === name) root.dataset.wallpaper = defaultState().wallpaper; });
            return;
        }
        shop.set(null);
        root.dataset.wallpaper = name;
        live.set(name);
        const image = name === 'image' ? prefs.get(IMAGE_KEY) : null;
        if (image) root.style.setProperty('--os-image', `url("${image}")`);
        else root.style.removeProperty('--os-image');
    }

    function applyLook() {
        applyWallpaper(state.wallpaper);
        // Without an attribute, the desktop follows the software's accent color.
        if (state.accent === 'auto') delete root.dataset.accent;
        else root.dataset.accent = state.accent;
        root.dataset.iconShape = state.iconShape;
        root.dataset.iconLabels = state.iconLabels;
        root.dataset.taskbar = state.taskbarPosition;
        root.classList.toggle('os--glass', state.glass);
        root.classList.toggle('os--autohide', state.taskbarAutoHide);
        root.classList.toggle('os--task-icons', !state.taskbarLabels);
        root.style.setProperty('--os-win-alpha', `${100 - state.transparency}%`);
        q('clock').hidden = !state.clock;
        q('date').hidden = !state.clockDate;
        q('speed').hidden = !state.traySpeed;
        tickClock();
    }

    function tickClock() {
        const now = new Date();
        const hourCycle = HOUR_CYCLE[state.clockFormat];
        const time = (seconds) => now.toLocaleTimeString(locale(), { hour: '2-digit', minute: '2-digit', second: seconds ? '2-digit' : undefined, hourCycle });
        q('time').textContent = time(state.clockSeconds);
        q('date').textContent = now.toLocaleDateString(locale(), { weekday: 'long', day: 'numeric', month: 'long' });
    }

    async function tickTray() {
        // Always: the "Home" badge is visible from the other pages.
        if (view.hidden) return notices.refresh();
        const [net, torrents] = await Promise.all([api.networkStatus(), api.torrents()]);
        const online = net.state === 'connecte';
        q('net').classList.toggle('os-tray__net--on', online);
        q('net').title = t(online ? 'home.online' : 'home.offline');
        const down = torrents.reduce((s, i) => s + (i.download_bps || 0), 0);
        const up = torrents.reduce((s, i) => s + (i.upload_bps || 0), 0);
        q('speed').textContent = `↓ ${formatBytes(down)}/s · ↑ ${formatBytes(up)}/s`;
        await notices.refresh();
    }

    // --- Events --------------------------------------------------------

    q('start-button').addEventListener('click', toggleStart);
    q('start-search').addEventListener('input', (e) => renderStart(e.target.value));
    q('start-search').addEventListener('keydown', (e) => {
        if (e.key === 'Enter') q('start-apps').querySelector('button')?.click();
    });
    q('customize').addEventListener('click', () => launch('customize'));
    desktop.addEventListener('contextmenu', contextMenu);
    desktop.addEventListener('pointerdown', (e) => {
        if (!e.target.closest('.os-menu')) menu.hidden = true;
        if (!e.target.closest('.os-icon')) icons.select(null);
        startMenu.hidden = true;
        if (!q('notifs').hidden) notices.close();
    });
    view.addEventListener('keydown', (e) => { if (e.key === 'Escape') hideMenus(); });
    new ResizeObserver(() => { wm.relayout(); icons.render(); }).observe(desktop);

    /** Last session, or the list chosen in Settings › Startup. */
    function openAtStartup() {
        if (state.startup === 'list') {
            APPS.filter((a) => state.startupApps.includes(a.id))
                .forEach((a) => launch(a.id, state.windows[a.id] && { ...state.windows[a.id], min: false, max: false }));
            return;
        }
        const saved = Object.entries(state.windows).sort((a, b) => (a[1].z ?? 0) - (b[1].z ?? 0));
        saved.forEach(([id, s]) => launch(id, { ...s, min: false }));
        saved.filter(([, s]) => s.min).forEach(([id]) => wm.minimize(id));
    }

    /**
     * Window opened by a click on a system notification: goes where
     * it leads, or opens the notifications panel if it leads nowhere.
     */
    function openFromSystemNotice() {
        api.notifLinkTake().then((link) => {
            if (link === null || link === undefined) return;
            if (link) {
                follow(link);
            } else {
                location.hash = 'accueil';
                notices.refresh().catch(() => {}).then(() => notices.open());
            }
        }).catch(() => { /* old client version: nothing */ });
    }

    let started = false;
    return {
        start() {
            applyLook();
            if (!started) {
                openAtStartup();
                openFromSystemNotice();
                started = true;
            }
            icons.render();
            tickTray().catch(() => {});
            timers = [
                setInterval(tickClock, CLOCK_TICK),
                setInterval(() => { refresh(false); tickTray().catch(() => {}); }, FAST),
                setInterval(() => refresh(true), SLOW),
            ];
        },
        stop() {
            timers.forEach(clearInterval);
            timers = [];
        },
        /** The view becomes visible again: everything is refreshed right away. */
        shown() {
            tickClock();
            wm.relayout();
            icons.render();
            refresh(true);
            tickTray().catch(() => {});
        },
    };
}
