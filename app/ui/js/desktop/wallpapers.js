/**
 * Desktop wallpapers: themes drawn in CSS, animated backgrounds (canvas) and
 * user image ("image" value, kept under IMAGE_KEY).
 */
import { LIVE_WALLPAPERS } from './live-wallpaper.js';

export const STILL_WALLPAPERS = ['aurore', 'ocean', 'crepuscule', 'foret', 'nuit', 'grille'];
export const WALLPAPERS = [...STILL_WALLPAPERS, ...LIVE_WALLPAPERS];
export const IMAGE_KEY = 'home.wallpaper';

/**
 * Background value accepted when reading the state. A new source of
 * backgrounds (Shop: "boutique:<id>") is declared here and in
 * `applyWallpaper` (home.js).
 */
export function isWallpaper(name) {
    return WALLPAPERS.includes(name) || name === 'image' || /^boutique:[0-9a-f]{32}$/.test(name ?? '');
}
