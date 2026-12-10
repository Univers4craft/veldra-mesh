/**
 * Appearance changed by plugins ("theme" permission): only
 * a few CSS variables, with checked values (#hex color,
 * length in px or rem). The same rules as the service
 * (crates/veldra-core/src/shop/plugin.rs).
 */
import { prefs } from '../ui.js';

export const THEME_VARS = [
    '--color-primary', '--color-accent', '--color-background', '--color-surface',
    '--color-surface-raised', '--color-border', '--color-text', '--color-text-muted',
    '--radius-sm', '--radius-md', '--radius-lg', '--font-size-base',
];

/** Variable → plugin that set it last. */
const owners = new Map();

export function valueOk(name, value) {
    if (typeof value !== 'string') return false;
    if (name.startsWith('--color-')) return /^#([0-9a-f]{3}|[0-9a-f]{6}|[0-9a-f]{8})$/i.test(value);
    const m = /^(\d+(?:\.\d+)?)(px|rem)$/.exec(value);
    if (!m) return false;
    const px = Number(m[1]) * (m[2] === 'rem' ? 16 : 1);
    return name === '--font-size-base' ? px >= 12 && px <= 20 : px <= 24;
}

const key = (id) => `plugin.${id}.theme`;

/** Sets a plugin's variables; `persist`: kept for the next launch. */
export function applyTheme(id, vars, persist) {
    const clean = Object.fromEntries(Object.entries(vars ?? {})
        .filter(([name, value]) => THEME_VARS.includes(name) && valueOk(name, value)));
    const root = document.documentElement;
    for (const [name, value] of Object.entries(clean)) {
        root.style.setProperty(name, value);
        owners.set(name, id);
    }
    if (persist) prefs.setJson(key(id), { ...prefs.getJson(key(id), {}), ...clean });
}

/** Removes what a plugin changed (uninstalled, or at its request). */
export function clearTheme(id, forget = true) {
    owners.forEach((owner, name) => {
        if (owner !== id) return;
        document.documentElement.style.removeProperty(name);
        owners.delete(name);
    });
    if (forget) prefs.set(key(id), '{}');
}

/** At startup: manifest theme, then the one the plugin chose. */
export function restoreTheme(plugin) {
    if (!plugin.permissions.includes('theme')) return;
    applyTheme(plugin.id, plugin.theme, false);
    applyTheme(plugin.id, prefs.getJson(key(plugin.id), {}), false);
}

/** Plugins that are no longer there: their colors go away. */
export function dropOthers(ids) {
    [...new Set(owners.values())].filter((id) => !ids.includes(id)).forEach((id) => clearTheme(id, false));
}
