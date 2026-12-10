/**
 * Desktop state kept on this PC ("home.desktop" preference): appearance,
 * behavior, installed apps, icon and window
 * positions. A state saved by an older version is completed
 * with the default values; an unknown value falls back to its own default.
 */
import { prefs } from '../ui.js';
import { APPS, OPTIONAL_APPS } from './apps.js';
import { isWallpaper } from './wallpapers.js';

export const STATE_KEY = 'home.desktop';
export const TRANSPARENCY_MAX = 60;

/** Allowed values of the choice settings. */
export const CHOICES = {
    accent: ['auto', 'bleu', 'turquoise', 'violet', 'rose', 'orange', 'vert'],
    iconSize: ['sm', 'md', 'lg'],
    iconShape: ['rounded', 'square', 'round'],
    iconLabels: ['shadow', 'pill'],
    clockFormat: ['auto', '24', '12'],
    grid: ['tight', 'normal', 'wide'],
    arrangeFlow: ['columns', 'rows'],
    openWith: ['double', 'single'],
    taskbarPosition: ['bottom', 'top'],
    startup: ['restore', 'list'],
};

export function defaultState() {
    return {
        // Appearance (Customize)
        wallpaper: 'aurore',
        accent: 'auto',
        transparency: 5,
        glass: true,
        iconSize: 'md',
        iconShape: 'rounded',
        iconLabels: 'shadow',
        clock: true,
        clockDate: true,
        clockSeconds: false,
        clockFormat: 'auto',
        // Behavior (Settings)
        grid: 'normal',
        arrangeFlow: 'columns',
        autoArrange: false,
        openWith: 'double',
        taskbarPosition: 'bottom',
        taskbarAutoHide: false,
        taskbarLabels: true,
        traySpeed: true,
        startup: 'restore',
        startupApps: ['downloads', 'new'],
        shopAuto: true,
        hiddenIcons: [],
        // Optional apps installed from the Shop
        installedApps: [],
        icons: {},
        windows: {
            downloads: { x: 240, y: 40, w: 380, h: 340, z: 1 },
            new: { x: 420, y: 260, w: 560, h: 250, z: 2 },
        },
    };
}

/** Is the app on this desktop (built-in, or optional and installed)? */
export function isAvailable(state, id) {
    return APPS.some((a) => a.id === id) && (!OPTIONAL_APPS.includes(id) || state.installedApps.includes(id));
}

export function loadState() {
    const base = defaultState();
    const saved = prefs.getJson(STATE_KEY, null);
    if (!saved || typeof saved !== 'object') return base;
    const state = { ...base };
    for (const [key, fallback] of Object.entries(base)) {
        const value = saved[key];
        if (value === undefined || value === null || typeof value !== typeof fallback) continue;
        if (Array.isArray(value) !== Array.isArray(fallback)) continue;
        if (CHOICES[key] && !CHOICES[key].includes(value)) continue;
        state[key] = value;
    }
    state.installedApps = state.installedApps.filter((id) => OPTIONAL_APPS.includes(id));
    // Plugin apps arrive after loading: their place is kept.
    const ok = (id) => isAvailable(state, id) || id.startsWith('plugin-');
    state.windows = Object.fromEntries(Object.entries(state.windows).filter(([id]) => ok(id)));
    state.icons = Object.fromEntries(Object.entries(state.icons).filter(([id]) => ok(id)));
    state.hiddenIcons = state.hiddenIcons.filter(ok);
    state.startupApps = state.startupApps.filter((id) => APPS.some((a) => a.id === id));
    if (!isWallpaper(state.wallpaper)) state.wallpaper = base.wallpaper;
    state.transparency = Math.max(0, Math.min(TRANSPARENCY_MAX, Math.round(state.transparency) || 0));
    return state;
}

export function saveState(state) {
    prefs.setJson(STATE_KEY, state);
}
