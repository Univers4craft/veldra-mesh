/**
 * Scènes animées de la Boutique : une scène intégrée (voir `live-scenes.js`)
 * avec la palette et la vitesse choisies par son auteur. Le paquet n'est
 * qu'un petit JSON ; rien de ce qu'il contient ne s'exécute.
 */
import { SCENES } from './live-scenes.js';

export const SCENE_NAMES = Object.keys(SCENES);
export const SPEED_MIN = 0.25;
export const SPEED_MAX = 3;
const HEX = /^#[0-9a-f]{6}$/i;
const FRAME_MS = 1000 / 30;
const MAX_DPR = 1.5;

/** Le JSON d'une scène, validé ; `null` s'il est invalide. */
export function parseScene(text) {
    try {
        const s = JSON.parse(text);
        const ok = SCENE_NAMES.includes(s.scene)
            && Array.isArray(s.colors) && s.colors.length === 5 && s.colors.every((c) => HEX.test(c))
            && typeof s.speed === 'number' && s.speed >= SPEED_MIN && s.speed <= SPEED_MAX;
        return ok ? { scene: s.scene, colors: s.colors, speed: s.speed } : null;
    } catch {
        return null;
    }
}

/** Palette de départ d'une scène : celle du thème actuel. */
export function themeColors(name, probe) {
    const style = getComputedStyle(probe);
    return [1, 2, 3, 4, 5].map((i) => toHex(style.getPropertyValue(`--wp-${name}-${i}`).trim()));
}

function toHex(color) {
    if (HEX.test(color)) return color.toLowerCase();
    const g = document.createElement('canvas').getContext('2d');
    g.fillStyle = color || '#808080';
    return HEX.test(g.fillStyle) ? g.fillStyle : '#808080';
}

/**
 * Anime `spec` ({ scene, colors, speed }) dans `canvas` tant que
 * `isVisible()` ; `update(spec)` change la scène, `stop()` l'arrête.
 */
export function playScene(canvas, spec, isVisible = () => true) {
    const g = canvas.getContext('2d');
    const reduced = matchMedia('(prefers-reduced-motion: reduce)');
    let current = spec;
    let scene = null;
    let raf = 0;
    let last = 0;
    let stopped = false;

    const observer = new ResizeObserver(() => rebuild());
    observer.observe(canvas);

    function rebuild() {
        cancelAnimationFrame(raf);
        const dpr = Math.min(window.devicePixelRatio || 1, MAX_DPR);
        const w = canvas.clientWidth;
        const h = canvas.clientHeight;
        if (!w || !h || stopped) return;
        canvas.width = Math.round(w * dpr);
        canvas.height = Math.round(h * dpr);
        g.setTransform(dpr, 0, 0, dpr, 0, 0);
        scene = SCENES[current.scene](w, h, current.colors);
        for (let i = 0; i < 90; i += 1) scene.step(1 / 30);
        scene.draw(g);
        if (reduced.matches) return;
        last = 0;
        raf = requestAnimationFrame(frame);
    }

    function frame(now) {
        raf = requestAnimationFrame(frame);
        if (!isVisible() || now - last < FRAME_MS) return;
        const dt = last ? Math.min(now - last, 100) / 1000 : 1 / 30;
        last = now;
        scene.step(dt * current.speed);
        scene.draw(g);
    }

    return {
        update(next) {
            current = next;
            rebuild();
        },
        stop() {
            stopped = true;
            cancelAnimationFrame(raf);
            observer.disconnect();
        },
    };
}
