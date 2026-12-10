/**
 * Sets up the installed plugins: their page in the left menu,
 * their app on Home, their colors. Reread at startup and when the
 * Shop emits `plugins:reload` (installation, uninstallation, trial).
 */
import { api } from '../api.js';
import { t } from '../i18n.js';
import { el, icon } from '../ui.js';
import { registerPluginApps } from '../desktop/apps.js';
import { broadcast, pluginFrame } from './host.js';
import { dropOthers, restoreTheme } from './theme.js';

const SECTIONS = { discover: 'chaines', files: 'telechargements', community: 'messages' };
let mounted = [];

export const viewName = (id) => `plugin-${id}`;

/** Installed plugins as the menu and Home show them. */
export function installedPlugins() {
    return mounted;
}

export async function initPlugins() {
    document.addEventListener('plugins:reload', () => { load().catch(() => {}); });
    document.addEventListener('view:show', (e) => showPage(e.detail));
    // Light or dark theme changed: the displayed plugins are notified.
    new MutationObserver(() => {
        broadcast('theme', { theme: document.documentElement.dataset.theme === 'light' ? 'light' : 'dark' });
    }).observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme'] });
    await load().catch(() => { /* service not ready: the Shop will retry */ });
}

async function load() {
    const list = await api.pluginsList();
    const plugins = list.map((p) => ({ ...p, permissions: p.permissions ?? [] }));
    const changed = JSON.stringify(plugins) !== JSON.stringify(mounted);
    if (!changed) return;
    unmount();
    mounted = plugins;
    plugins.forEach((p) => {
        restoreTheme(p);
        if (p.menu) mountMenu(p);
    });
    dropOthers(plugins.map((p) => p.id));
    registerPluginApps(plugins.filter((p) => p.home));
    document.dispatchEvent(new CustomEvent('plugins:changed', { detail: plugins }));
    // The displayed page was that of a removed plugin: back to Home.
    const current = location.hash.slice(1);
    if (current.startsWith('plugin-') && !plugins.some((p) => viewName(p.id) === current)) location.hash = 'accueil';
    else if (current.startsWith('plugin-')) showPage(current);
}

function unmount() {
    document.querySelectorAll('[data-plugin-link], [data-plugin-view]').forEach((n) => n.remove());
}

function mountMenu(p) {
    const name = viewName(p.id);
    const after = document.querySelector(`.sidebar__link[data-view-link="${SECTIONS[p.menu.section] ?? 'telechargements'}"]`);
    const link = el('a', { class: 'sidebar__link', href: `#${name}`, dataset: { viewLink: name, pluginLink: p.id }, title: p.menu.title },
        icon('package'), el('span', { class: 'sidebar__text', text: p.menu.title }));
    // After the other plugins of the same section.
    let anchor = after;
    while (anchor?.nextElementSibling?.dataset.pluginLink) anchor = anchor.nextElementSibling;
    anchor?.after(link);
    const view = el('section', { class: 'view view--plugin', hidden: true, dataset: { view: name, pluginView: p.id } },
        el('div', { class: 'view-head' },
            el('div', {},
                el('h1', { class: 'view-head__title', text: p.menu.title }),
                el('p', { class: 'view-head__sub', text: p.test ? t('plugins.testBadge') : t('plugins.by', { name: p.publisher_name || '?', version: p.version }) }))),
        el('div', { class: 'plugin-page', dataset: { pluginPage: '' } }));
    document.getElementById('content').append(view);
}

/** A page's iframe is only created on its first opening. */
function showPage(name) {
    if (!name?.startsWith('plugin-')) return;
    const view = document.querySelector(`[data-view="${name}"]`);
    const p = mounted.find((x) => viewName(x.id) === name);
    const holder = view?.querySelector('[data-plugin-page]');
    if (!p || !holder || holder.firstChild) return;
    holder.append(pluginFrame(p, p.menu.page ?? p.entry, 'menu'));
}
