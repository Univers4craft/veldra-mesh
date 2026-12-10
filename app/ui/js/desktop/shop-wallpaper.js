/**
 * Shop backgrounds on the desktop (preference `wallpaper: "boutique:<id>"`):
 * an image or GIF as a CSS background, a muted looping video, or a built-in
 * animated scene with its author's palette.
 */
import { api } from '../api.js';
import { el } from '../ui.js';
import { fileUrl } from './shop-common.js';
import { parseScene, playScene } from './shop-scene.js';

export const PREFIX = 'boutique:';

export function isShop(value) {
    return typeof value === 'string' && value.startsWith(PREFIX);
}

/** The installed backgrounds (for Customize). */
export async function installedWallpapers() {
    try {
        return await api.shopInstalled();
    } catch {
        return [];
    }
}

/**
 * Drives the Shop background in `root` (the `.os` element), in front of
 * `before` (the canvas of the built-in animated backgrounds). `set(value)` returns a
 * promise resolved to `true` if the background could be displayed.
 */
export function createShopWallpaper(root, before, isVisible) {
    let current = null;
    let layer = null;
    let scene = null;

    function clear() {
        scene?.stop();
        scene = null;
        layer?.remove();
        layer = null;
        if (current) root.style.removeProperty('--os-image');
        current = null;
    }

    return {
        async set(value) {
            if (value === current) return true;
            clear();
            if (!isShop(value)) return false;
            const id = value.slice(PREFIX.length);
            const entry = (await installedWallpapers()).find((i) => i.id === id);
            if (!entry) return false;
            current = value;
            if (entry.form === 'scene') {
                const spec = entry.scene_json && parseScene(entry.scene_json);
                if (!spec) return false;
                layer = el('canvas', { class: 'os__live', 'aria-hidden': 'true' });
                before.before(layer);
                scene = playScene(layer, spec, isVisible);
                return true;
            }
            const url = fileUrl(id);
            if (!url) return false;
            if (entry.form === 'video') {
                layer = el('video', { class: 'os__live os__video', src: url, muted: true, loop: true, autoplay: true, playsinline: true, 'aria-hidden': 'true' });
                layer.muted = true;
                before.before(layer);
                return true;
            }
            root.style.setProperty('--os-image', `url("${url}")`);
            return true;
        },
    };
}
