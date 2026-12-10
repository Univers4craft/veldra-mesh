/**
 * Application « Réglages » du bureau : son fonctionnement (grille et
 * rangement des icônes, ouverture au clic simple ou double, barre des
 * tâches, applications ouvertes au démarrage, icônes affichées, mises à
 * jour des fonds de la Boutique, remise à zéro). L'apparence est dans
 * Personnaliser (customize.js).
 */
import { t } from '../i18n.js';
import { el, toast } from '../ui.js';
import { APPS } from './apps.js';
import { card, checks, createPanes, group, hint, row, rowText, segment, switchRow, toggleIn } from './form.js';
import { isAvailable } from './state.js';

/**
 * Remplit `body`. `desk` : { state, change(patch, source), watch(body, redraw),
 * arrange() } (voir home.js).
 */
export function buildSettings(body, desk) {
    const { state } = desk;
    let redraw = () => {};
    let confirming = false;
    const set = (patch) => { desk.change(patch, redraw); redraw(); };
    const quiet = (patch) => desk.change(patch, redraw);
    const appItems = (list) => list.map((a) => [a.id, t(`home.w.${a.id}`)]);

    redraw = createPanes(body, [
        { id: 'desktop', icon: 'grid', label: t('home.s.desktop'), build: desktopPane },
        { id: 'taskbar', icon: 'view-list', label: t('home.s.taskbar'), build: taskbarPane },
        { id: 'startup', icon: 'play', label: t('home.s.startup'), build: startupPane },
        { id: 'icons', icon: 'view-wall', label: t('home.s.icons'), build: iconsPane },
        { id: 'boutique', icon: 'package', label: t('home.s.shop'), build: shopPane },
        { id: 'reset', icon: 'refresh', label: t('home.s.reset'), build: resetPane },
    ], t('home.w.settings'));
    desk.watch(body, redraw);

    function desktopPane() {
        return [
            group(t('home.s.grid'), card(
                row(t('home.s.spacing'), segment([
                    ['tight', t('home.s.spacing.tight')], ['normal', t('home.s.spacing.normal')], ['wide', t('home.s.spacing.wide')],
                ], state.grid, (v) => set({ grid: v }), t('home.s.spacing'))),
                row(t('home.s.flow'), segment([
                    ['columns', t('home.s.flow.columns')], ['rows', t('home.s.flow.rows')],
                ], state.arrangeFlow, (v) => { set({ arrangeFlow: v }); desk.arrange(); }, t('home.s.flow')), t('home.s.flowHint')),
                switchRow(t('home.s.autoArrange'), state.autoArrange, (on) => quiet({ autoArrange: on }), t('home.s.autoArrangeHint')),
                row(t('home.s.arrangeNow'), el('button', {
                    class: 'btn btn--ghost btn--sm', type: 'button', text: t('home.arrange'), onclick: () => desk.arrange(),
                }), t('home.s.arrangeNowHint')))),
            group(t('home.s.open'), card(
                row(t('home.s.openWith'), segment([
                    ['double', t('home.s.open.double')], ['single', t('home.s.open.single')],
                ], state.openWith, (v) => set({ openWith: v }), t('home.s.openWith'))))),
        ];
    }

    function taskbarPane() {
        return [card(
            row(t('home.s.position'), segment([
                ['bottom', t('home.s.position.bottom')], ['top', t('home.s.position.top')],
            ], state.taskbarPosition, (v) => set({ taskbarPosition: v }), t('home.s.position'))),
            switchRow(t('home.s.autoHide'), state.taskbarAutoHide, (on) => quiet({ taskbarAutoHide: on }), t('home.s.autoHideHint')),
            switchRow(t('home.s.taskLabels'), state.taskbarLabels, (on) => quiet({ taskbarLabels: on }), t('home.s.taskLabelsHint')),
            switchRow(t('home.s.traySpeed'), state.traySpeed, (on) => quiet({ traySpeed: on })))];
    }

    function startupPane() {
        const list = state.startup === 'list';
        return [
            card(row(t('home.s.startupMode'), segment([
                ['restore', t('home.s.startup.restore')], ['list', t('home.s.startup.list')],
            ], state.startup, (v) => set({ startup: v }), t('home.s.startupMode')))),
            list
                ? group(t('home.s.startupApps'),
                    checks(appItems(APPS.filter((a) => isAvailable(state, a.id))), (id) => state.startupApps.includes(id),
                        (id, on) => quiet({ startupApps: toggleIn(state.startupApps, id, on) })),
                    hint(t('home.s.startupEmpty')))
                : hint(t('home.s.startupRestoreHint')),
        ];
    }

    function iconsPane() {
        const onDesktop = APPS.filter((a) => a.onDesktop !== false && isAvailable(state, a.id));
        return [
            hint(t('home.s.iconsHint')),
            checks(appItems(onDesktop), (id) => !state.hiddenIcons.includes(id),
                (id, on) => quiet({ hiddenIcons: toggleIn(state.hiddenIcons, id, !on) })),
            el('div', { class: 'os-actions' }, el('button', {
                class: 'btn btn--ghost btn--sm', type: 'button', text: t('home.s.showAll'),
                disabled: state.hiddenIcons.length === 0, onclick: () => set({ hiddenIcons: [] }),
            })),
        ];
    }

    function shopPane() {
        return [card(switchRow(t('home.s.shopAuto'), state.shopAuto, (on) => quiet({ shopAuto: on }), t('home.s.shopAutoHint')))];
    }

    function resetPane() {
        const button = (text, kind, onclick) => el('button', { class: `btn btn--${kind} btn--sm`, type: 'button', text, onclick });
        const actions = confirming
            ? el('div', { class: 'os-actions' },
                button(t('home.s.resetCancel'), 'ghost', () => { confirming = false; redraw(); }),
                button(t('home.s.resetConfirm'), 'danger', () => {
                    confirming = false;
                    desk.change(null);
                    toast(t('home.s.resetDone'));
                }))
            : button(t('home.s.resetAction'), 'ghost', () => { confirming = true; redraw(); });
        return [el('div', { class: 'os-card os-card--danger' }, el('div', { class: 'os-row' },
            rowText(t(confirming ? 'home.s.resetSure' : 'home.s.resetTitle'), t('home.s.resetHint')), actions))];
    }
}
