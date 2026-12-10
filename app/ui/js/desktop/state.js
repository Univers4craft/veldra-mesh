/**
 * État du bureau gardé sur ce PC (préférence « home.desktop ») : apparence,
 * fonctionnement, applications installées, place des icônes et des
 * fenêtres. Un état enregistré par une version plus ancienne est complété
 * par les valeurs par défaut ; une valeur inconnue reprend la sienne.
 */
import { prefs } from '../ui.js';
import { APPS, OPTIONAL_APPS } from './apps.js';
import { isWallpaper } from './wallpapers.js';

export const STATE_KEY = 'home.desktop';
export const TRANSPARENCY_MAX = 60;

/** Valeurs permises des réglages à choix. */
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
        // Apparence (Personnaliser)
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
        // Fonctionnement (Réglages)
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
        // Applications facultatives installées depuis la Boutique
        installedApps: [],
        icons: {},
        windows: {
            downloads: { x: 240, y: 40, w: 380, h: 340, z: 1 },
            new: { x: 420, y: 260, w: 560, h: 250, z: 2 },
        },
    };
}

/** L'application est-elle sur ce bureau (de base, ou facultative et installée) ? */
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
    // Les applis des plugins arrivent après le chargement : leur place est gardée.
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
