/**
 * Settings > Display: "True fullscreen". With the option on, the window is
 * fullscreen (system taskbar hidden) from the opening and as soon as
 * it is checked; the Maximize button puts it back; Esc or F11 leave it.
 * Checking or unchecking saves the setting, applies the window state,
 * then reloads the whole window so it redraws at its size.
 */
import { api, onAppEvent } from './api.js';
import { t } from './i18n.js';
import { toast } from './ui.js';

const RELOAD_AFTER_MS = 600;
const RESIZE_CHECK_MS = 250;
/** Margin in pixels (window manager borders). */
const SLACK = 8;
/**
 * Title bar added by the window manager (32 px under
 * Cinnamon): the page does not see it, neither in innerHeight nor in outerHeight.
 */
const TITLE_BAR = 64;

function maximizedNotFullscreen() {
    const { availWidth, availHeight, width, height } = window.screen;
    const w = Math.max(window.innerWidth, window.outerWidth);
    const h = Math.max(window.innerHeight, window.outerHeight);
    const fillsWork = w >= availWidth - SLACK && h >= availHeight - TITLE_BAR;
    const fillsScreen = w >= width - SLACK && h >= height - SLACK;
    return fillsWork && !fillsScreen;
}

export function initDisplay(view, save) {
    const box = view.querySelector('[data-true-fullscreen]');
    let on = false;
    let saved = false;

    box.addEventListener('change', async () => {
        const wanted = box.checked;
        // The window follows right away; saving (the service is sometimes
        // busy) happens afterwards, then the window is reloaded.
        on = wanted;
        api.fullscreenMode(wanted).catch(() => {});
        box.disabled = true;
        saved = false;
        await save({ display: { true_fullscreen: wanted } });
        if (!saved) {
            // Setting refused: the window goes back to the saved state.
            on = !wanted;
            box.checked = on;
            box.disabled = false;
            api.fullscreenMode(on).catch(() => {});
            return;
        }
        setTimeout(() => location.reload(), RELOAD_AFTER_MS);
    });

    document.addEventListener('settings:changed', (event) => {
        const next = Boolean(event.detail?.display?.true_fullscreen);
        box.checked = next;
        box.disabled = false;
        saved = true;
        if (next !== on) {
            on = next;
            api.fullscreenMode(on).catch(() => {});
        }
    });

    document.addEventListener('keydown', (event) => {
        if (!on || (event.key !== 'Escape' && event.key !== 'F11')) return;
        // Esc first closes an open dialog window.
        if (event.key === 'Escape' && document.querySelector('dialog[open]')) return;
        api.fullscreenLeave().catch(() => {});
    });

    // System Maximize button: the window takes all the space except the
    // taskbar, without being fullscreen.
    let check = null;
    window.addEventListener('resize', () => {
        if (!on) return;
        clearTimeout(check);
        check = setTimeout(() => {
            if (maximizedNotFullscreen()) api.fullscreenEnter().catch(() => {});
        }, RESIZE_CHECK_MS);
    });

    onAppEvent('plein-ecran', (entered) => {
        if (entered) toast(t('set.fullscreenHint'));
    });
}
