/**
 * Fonds de la Boutique sur le bureau (préférence `wallpaper: "boutique:<id>"`) :
 * une image ou un GIF en fond CSS, une vidéo muette en boucle, ou une scène
 * animée intégrée avec la palette de son auteur.
 */
import { api } from '../api.js';
import { el } from '../ui.js';
import { fileUrl } from './shop-common.js';
import { parseScene, playScene } from './shop-scene.js';

export const PREFIX = 'boutique:';

export function isShop(value) {
    return typeof value === 'string' && value.startsWith(PREFIX);
}

/** Les fonds installés (pour Personnaliser). */
export async function installedWallpapers() {
    try {
        return await api.shopInstalled();
    } catch {
        return [];
    }
}

/**
 * Pilote le fond de la Boutique dans `root` (l'élément `.os`), devant
 * `before` (le canvas des fonds animés intégrés). `set(value)` renvoie une
 * promesse résolue à `true` si le fond a pu être affiché.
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
