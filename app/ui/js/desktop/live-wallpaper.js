/**
 * Animated desktop wallpapers, on the theme of peer-to-peer sharing:
 * a swarm of peers exchanging pieces, the piece map of a
 * torrent filling up, the DHT ring traversed by searches, and
 * upload and download flows.
 *
 * The colors come from the CSS variables `--wp-<name>-1` to `--wp-<name>-5`
 * (top background, bottom background, links, upload, download). The animation runs at
 * 30 frames per second at most, stops when Home is hidden and
 * freezes if the system asks for less animation.
 */
import { SCENES } from './live-scenes.js';

export const LIVE_WALLPAPERS = Object.keys(SCENES);
const FRAME_MS = 1000 / 30;
const MAX_DPR = 1.5;
const WARM_STEPS = 150;

/** Drives the animated background drawn in `canvas`. */
export function createLiveWallpaper(canvas, isVisible) {
    const g = canvas.getContext('2d');
    const reduced = matchMedia('(prefers-reduced-motion: reduce)');
    let name = null;
    let scene = null;
    let raf = 0;
    let last = 0;
    let size = { w: 0, h: 0 };

    const observer = new ResizeObserver(() => {
        if (!name) return;
        const next = fit(canvas, g);
        if (next.w === size.w && next.h === size.h) return;
        size = next;
        rebuild();
    });
    observer.observe(canvas);
    reduced.addEventListener('change', () => name && rebuild());

    function rebuild() {
        cancelAnimationFrame(raf);
        if (!size.w || !size.h) return;
        scene = SCENES[name](size.w, size.h, palette(canvas, name));
        if (reduced.matches) {
            warm(scene, g);
            return;
        }
        last = 0;
        raf = requestAnimationFrame(frame);
    }

    function frame(now) {
        raf = requestAnimationFrame(frame);
        if (!isVisible() || now - last < FRAME_MS) return;
        const dt = last ? Math.min(now - last, 100) / 1000 : 1 / 30;
        last = now;
        scene.step(dt);
        scene.draw(g);
    }

    return {
        /** `null`: no animated background (the CSS background stays alone). */
        set(next) {
            const live = LIVE_WALLPAPERS.includes(next) ? next : null;
            if (live === name) return;
            name = live;
            canvas.hidden = !live;
            cancelAnimationFrame(raf);
            if (!live) return;
            size = fit(canvas, g);
            rebuild();
        },
    };
}

/** A still frame of background `name`, for the Customize thumbnail. */
export function drawPreview(canvas, name) {
    const w = canvas.width;
    const h = canvas.height;
    warm(SCENES[name](w, h, palette(canvas, name)), canvas.getContext('2d'));
}

function warm(scene, g) {
    for (let i = 0; i < WARM_STEPS; i += 1) {
        scene.step(1 / 30);
        if (scene.trails || i === WARM_STEPS - 1) scene.draw(g);
    }
}

function fit(canvas, g) {
    const dpr = Math.min(window.devicePixelRatio || 1, MAX_DPR);
    const w = canvas.clientWidth;
    const h = canvas.clientHeight;
    canvas.width = Math.round(w * dpr);
    canvas.height = Math.round(h * dpr);
    g.setTransform(dpr, 0, 0, dpr, 0, 0);
    return { w, h };
}

function palette(canvas, name) {
    const style = getComputedStyle(canvas);
    return [1, 2, 3, 4, 5].map((i) => style.getPropertyValue(`--wp-${name}-${i}`).trim() || 'gray');
}
