/**
 * Fenêtre « Personnaliser » : l'apparence du bureau seulement (fond d'écran,
 * couleur d'accent, transparence et effet verre, taille et style des icônes,
 * horloge). Le fonctionnement du bureau est dans Réglages (settings-app.js).
 * Tout reste sur ce PC.
 */
import { locale, t } from '../i18n.js';
import { el, icon, prefs, toast } from '../ui.js';
import { app } from './apps.js';
import { card, createPanes, group, row, segment, switchRow } from './form.js';
import { LIVE_WALLPAPERS, drawPreview } from './live-wallpaper.js';
import { CHOICES, TRANSPARENCY_MAX } from './state.js';
import { IMAGE_KEY, STILL_WALLPAPERS, WALLPAPERS } from './wallpapers.js';
import { previewUrl } from './shop-common.js';
import { PREFIX, installedWallpapers } from './shop-wallpaper.js';

const MAX_SIDE = 1920;
const TRANSPARENCY_STEP = 5;
const SAMPLE_APPS = ['downloads', 'chat', 'notes'];

/**
 * Remplit `body`. `desk` : { state, change(patch, source), watch(body, redraw) }
 * (voir home.js).
 */
export function buildCustomize(body, desk) {
    const { state } = desk;
    let redraw = () => {};
    // Choix qui changent l'affichage de la fenêtre : on la redessine.
    const set = (patch) => { desk.change(patch, redraw); redraw(); };
    // Interrupteurs et curseurs : le contrôle montre déjà la valeur.
    const quiet = (patch) => desk.change(patch, redraw);

    redraw = createPanes(body, [
        { id: 'wallpaper', icon: 'view-large', label: t('home.c.wallpaper'), build: wallpaperPane },
        { id: 'colors', icon: 'palette', label: t('home.c.colors'), build: colorsPane },
        { id: 'icons', icon: 'grid', label: t('home.c.iconsLook'), build: iconsPane },
        { id: 'clock', icon: 'clock', label: t('home.c.clockPane'), build: clockPane },
    ], t('home.customize'));
    desk.watch(body, redraw);

    function wallpaperPane() {
        const pick = (wp) => set({ wallpaper: wp });
        return [
            group(t('home.c.still'), el('div', { class: 'os-swatches' },
                ...STILL_WALLPAPERS.map((wp) => swatch(wp, state.wallpaper === wp, () => pick(wp))),
                imageSwatch())),
            group(t('home.c.live'), el('div', { class: 'os-swatches' },
                ...LIVE_WALLPAPERS.map((wp) => liveSwatch(wp, state.wallpaper === wp, () => pick(wp))))),
            group(t('home.c.shop'), shopSwatches(pick)),
        ];
    }

    /** Fonds installés depuis la Boutique, et un raccourci vers elle. */
    function shopSwatches(pick) {
        const more = el('button', { class: 'os-swatch os-swatch--more', type: 'button', onclick: () => document.dispatchEvent(new CustomEvent('desktop:open', { detail: 'boutique' })) },
            el('span', { class: 'os-swatch__img os-swatch__img--image' }, icon('shop')),
            el('span', { class: 'os-swatch__label', text: t('home.c.shopMore') }));
        const box = el('div', { class: 'os-swatches' }, more);
        installedWallpapers().then((list) => box.prepend(...list.map((wp) => {
            const value = `${PREFIX}${wp.id}`;
            const img = el('span', { class: 'os-swatch__img os-swatch__img--image' });
            previewUrl(wp.id).then((url) => { if (url) img.style.setProperty('--swatch-image', `url("${url}")`); });
            return el('button', {
                class: `os-swatch${state.wallpaper === value ? ' os-swatch--on' : ''}`, type: 'button', title: wp.name, onclick: () => pick(value),
            }, img, el('span', { class: 'os-swatch__label', text: wp.name }));
        })));
        return box;
    }

    function imageSwatch() {
        const active = state.wallpaper === 'image';
        const saved = prefs.get(IMAGE_KEY);
        const input = el('input', { class: 'os-file', type: 'file', accept: 'image/*' });
        input.addEventListener('change', async () => {
            const file = input.files?.[0];
            if (!file) return;
            try {
                prefs.set(IMAGE_KEY, await shrink(file));
                set({ wallpaper: 'image' });
            } catch {
                toast(t('home.c.imageError'), 'error');
            }
        });
        const preview = el('span', { class: 'os-swatch__img os-swatch__img--image' }, saved ? null : icon('plus'));
        if (saved) preview.style.setProperty('--swatch-image', `url("${saved}")`);
        const label = el('label', {
            class: `os-swatch${active ? ' os-swatch--on' : ''}`,
            title: t(saved && active ? 'home.c.imageChange' : 'home.c.image'),
        }, preview, el('span', { class: 'os-swatch__label', text: t(saved ? 'home.c.image' : 'home.c.imageChoose') }), input);
        // Une image déjà choisie s'applique d'un clic ; un second clic en propose une autre.
        if (saved && !active) label.addEventListener('click', (e) => { if (e.target !== input) { e.preventDefault(); set({ wallpaper: 'image' }); } });
        return label;
    }

    function colorsPane() {
        return [
            group(t('home.c.accent'), el('div', { class: 'os-accents' }, ...CHOICES.accent.map((name) => el('button', {
                class: 'os-accent', type: 'button', 'aria-pressed': String(state.accent === name),
                onclick: () => set({ accent: name }),
            }, el('span', { class: 'os-accent__dot', dataset: { dot: name } }), el('span', { class: 'os-accent__label', text: accentLabel(name) }))))),
            group(t('home.c.windows'), card(transparencyRow(),
                switchRow(t('home.c.glass'), state.glass, (on) => quiet({ glass: on }), t('home.c.glassHint')))),
        ];
    }

    function transparencyRow() {
        const percent = new Intl.NumberFormat(locale(), { style: 'percent' });
        const value = el('output', { class: 'range-value', text: percent.format(state.transparency / 100) });
        const range = el('input', {
            class: 'range', type: 'range', min: '0', max: String(TRANSPARENCY_MAX), step: String(TRANSPARENCY_STEP),
            value: String(state.transparency), 'aria-label': t('home.c.transparency'),
        });
        range.addEventListener('input', () => {
            value.textContent = percent.format(Number(range.value) / 100);
            quiet({ transparency: Number(range.value) });
        });
        return row(t('home.c.transparency'), el('div', { class: 'os-range' }, range, value), t('home.c.transparencyHint'));
    }

    function iconsPane() {
        const backdrop = WALLPAPERS.includes(state.wallpaper) ? state.wallpaper : 'aurore';
        return [
            el('div', { class: `os-icon-preview os-wp--${backdrop}`, dataset: { size: state.iconSize }, 'aria-hidden': 'true' },
                ...SAMPLE_APPS.map((id) => el('span', { class: 'os-icon os-icon--sample' },
                    el('span', { class: 'os-icon__tile', dataset: { app: id } }, icon(app(id).icon)),
                    el('span', { class: 'os-icon__label', text: t(`home.w.${id}`) })))),
            card(
                row(t('home.c.iconSize'), segment([
                    ['sm', t('home.c.size.sm')], ['md', t('home.c.size.md')], ['lg', t('home.c.size.lg')],
                ], state.iconSize, (v) => set({ iconSize: v }), t('home.c.iconSize'))),
                row(t('home.c.iconShape'), segment([
                    ['rounded', t('home.c.shape.rounded')], ['square', t('home.c.shape.square')], ['round', t('home.c.shape.round')],
                ], state.iconShape, (v) => set({ iconShape: v }), t('home.c.iconShape'))),
                row(t('home.c.iconLabels'), segment([
                    ['shadow', t('home.c.labels.shadow')], ['pill', t('home.c.labels.pill')],
                ], state.iconLabels, (v) => set({ iconLabels: v }), t('home.c.iconLabels')))),
        ];
    }

    function clockPane() {
        return [card(
            switchRow(t('home.c.clock'), state.clock, (on) => quiet({ clock: on }), t('home.c.clockHint')),
            switchRow(t('home.c.clockDate'), state.clockDate, (on) => quiet({ clockDate: on })),
            switchRow(t('home.c.clockSeconds'), state.clockSeconds, (on) => quiet({ clockSeconds: on })),
            row(t('home.c.clockFormat'), segment([
                ['auto', t('home.c.format.auto')], ['24', t('home.c.format.24')], ['12', t('home.c.format.12')],
            ], state.clockFormat, (v) => set({ clockFormat: v }), t('home.c.clockFormat')), t('home.c.clockFormatHint')))];
    }
}

function accentLabel(name) {
    return {
        auto: t('home.c.accent.auto'), bleu: t('home.c.accent.bleu'), turquoise: t('home.c.accent.turquoise'),
        violet: t('home.c.accent.violet'), rose: t('home.c.accent.rose'), orange: t('home.c.accent.orange'), vert: t('home.c.accent.vert'),
    }[name];
}

function swatch(name, active, select) {
    return el('button', {
        class: `os-swatch${active ? ' os-swatch--on' : ''}`, type: 'button', 'aria-pressed': String(active), onclick: select,
    }, el('span', { class: `os-swatch__img os-wp--${name}` }), el('span', { class: 'os-swatch__label', text: t(`home.wp.${name}`) }));
}

/** Vignette d'un fond animé : une image figée de l'animation. */
function liveSwatch(name, active, select) {
    const button = swatch(name, active, select);
    const preview = el('canvas', { class: 'os-swatch__preview', width: 240, height: 150, 'aria-hidden': 'true' });
    button.firstChild.append(preview, el('span', { class: 'os-swatch__badge', text: t('home.c.animated') }));
    requestAnimationFrame(() => drawPreview(preview, name));
    return button;
}

/** Image réduite (JPEG, 1920 px au plus) pour tenir dans les préférences. */
async function shrink(file) {
    const bitmap = await createImageBitmap(file);
    const ratio = Math.min(1, MAX_SIDE / Math.max(bitmap.width, bitmap.height));
    const canvas = document.createElement('canvas');
    canvas.width = Math.round(bitmap.width * ratio);
    canvas.height = Math.round(bitmap.height * ratio);
    canvas.getContext('2d').drawImage(bitmap, 0, 0, canvas.width, canvas.height);
    return canvas.toDataURL('image/jpeg', 0.85);
}
