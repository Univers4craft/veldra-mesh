/**
 * Accueil façon système d'exploitation : un fond d'écran, des icônes que
 * l'on place où l'on veut, des fenêtres (déplacer, redimensionner, réduire,
 * agrandir), une barre des tâches avec menu Démarrer, zone réseau et heure.
 * L'apparence se règle dans Personnaliser, le fonctionnement dans Réglages.
 * Tout l'agencement reste sur ce PC (préférences locales, desktop/state.js).
 *
 * Applications facultatives : la Boutique émet `desktop:install-app` ou
 * `desktop:remove-app` sur `document` (detail : l'identifiant) ; le bureau
 * répond par `desktop:apps-changed` (detail : la liste installée).
 */
import { api } from './api.js';
import { locale, t } from './i18n.js';
import { el, formatBytes, icon, prefs } from './ui.js';
import { APPS, OPTIONAL_APPS, app, buildApp } from './desktop/apps.js';
import { buildCustomize } from './desktop/customize.js';
import { createIcons } from './desktop/icons.js';
import { createNotifications, follow } from './desktop/notifications.js';
import { createLiveWallpaper } from './desktop/live-wallpaper.js';
import { createBoutiqueWallpaper, isBoutique, PREFIX } from './desktop/boutique-wallpaper.js';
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
    const shop = createBoutiqueWallpaper(root, q('live'), () => !view.hidden && !document.hidden);
    const notices = createNotifications(q('bell'), q('bell-count'), q('notifs'),
        document.querySelector('[data-home-badge]'));
    const wm = createWindowManager(q('windows'), { onChange: save, onFocus: renderTasks });
    const available = () => APPS.filter((a) => isAvailable(state, a.id));
    const icons = createIcons(q('icons'), {
        state, save, launch,
        apps: () => available().filter((a) => a.onDesktop !== false && !state.hiddenIcons.includes(a.id)),
    });

    /** Ce que Personnaliser et Réglages reçoivent pour lire et changer l'état. */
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
     * Applique et enregistre `patch` (`null` : bureau par défaut, en gardant
     * les fenêtres et les applications installées). Les fenêtres de réglages
     * ouvertes se redessinent, sauf `source`, qui vient de faire le changement.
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

    // --- Fenêtres --------------------------------------------------------

    function launch(id, saved) {
        hideMenus();
        const def = app(id);
        if (!def || !isAvailable(state, id)) return;
        if (def.view) {
            location.hash = def.view;
            return;
        }
        // Une fenêtre gardée plus petite que le minimum de l'application est agrandie.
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
                    refresh().catch(() => { /* réessayé au prochain tour */ });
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
        // Une fenêtre fermée ne se rafraîchit plus.
        [...refreshers.keys()].forEach((id) => { if (!wm.ids().includes(id)) refreshers.delete(id); });
    }

    function title(id) {
        return app(id)?.title ?? t(`home.w.${id}`);
    }

    // --- Applications facultatives (Boutique) ----------------------------

    function setInstalled(id, on) {
        if (!OPTIONAL_APPS.includes(id) || state.installedApps.includes(id) === on) return;
        state.installedApps = on ? [...state.installedApps, id] : state.installedApps.filter((a) => a !== id);
        if (!on) {
            // Les données de l'application (notes, événements…) restent en place.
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
    // Plugins de la Boutique : leurs applis arrivent ou s'en vont.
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

    // --- Apparence, horloge, zone de notification ------------------------

    /**
     * Affiche le fond `name`. Seul endroit où un fond est appliqué : une autre
     * source de fonds (Boutique, « boutique:<id> ») s'ajoute ici.
     */
    function applyWallpaper(name) {
        if (isBoutique(name)) {
            // Fond de la Boutique : image en fond CSS, vidéo ou scène devant.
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
        // Sans attribut, le bureau suit la couleur d'accent du logiciel.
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
        // Toujours : la pastille d'« Accueil » se voit depuis les autres pages.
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

    // --- Événements --------------------------------------------------------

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

    /** Dernière session, ou la liste choisie dans Réglages › Démarrage. */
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
     * Fenêtre ouverte par un clic sur une notification du système : va où
     * elle mène, ou ouvre le panneau des notifications si elle ne mène nulle part.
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
        }).catch(() => { /* ancienne version du client : rien */ });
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
        /** La vue redevient visible : tout est rafraîchi tout de suite. */
        shown() {
            tickClock();
            wm.relayout();
            icons.render();
            refresh(true);
            tickTray().catch(() => {});
        },
    };
}
