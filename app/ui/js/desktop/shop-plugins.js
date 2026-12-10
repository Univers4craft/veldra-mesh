/**
 * Plugins in the Shop: warning, explained permissions,
 * user approval before installation and before each update
 * (with what changes), plugin on trial, and opening an installed plugin.
 */
import { api } from '../api.js';
import { t } from '../i18n.js';
import { el, errorMessage, formatBytes, icon, toast } from '../ui.js';
import { installedPlugins, viewName } from '../plugins/mount.js';

/** Banner at the top of the Plugins tab. */
export function pluginsNote() {
    const note = el('div', { class: 'shop__plugins-head' },
        el('p', { class: 'shop__warn shop__warn--small' }, icon('shield', 'icon--sm'), t('plugins.reminder')));
    const test = installedPlugins().find((p) => p.test);
    if (test) {
        note.append(el('div', { class: 'shop-app' },
            el('span', { class: 'shop-app__icon' }, icon('package')),
            el('span', { class: 'shop-card__text' },
                el('strong', { class: 'shop-card__name', text: `${test.name} ${test.version}` }),
                el('span', { class: 'shop-card__by', text: t('plugins.testBadge') })),
            el('span', { class: 'shop-detail__actions' },
                openButton(test),
                el('button', { class: 'btn btn--ghost btn--sm', type: 'button', text: t('plugins.testRemove'), onclick: async () => {
                    await api.pluginTestRemove().catch(() => {});
                    document.dispatchEvent(new CustomEvent('plugins:reload'));
                    note.lastChild.remove();
                } }))));
    }
    return note;
}

/** List of permissions, each one explained. */
export function permissionList(permissions) {
    if (!permissions?.length) return el('p', { class: 'plugin-perms__none', text: t('plugins.perm.none') });
    return el('ul', { class: 'plugin-perms' }, permissions.map((p) => el('li', { class: `plugin-perms__item plugin-perms__item--${p}` },
        el('strong', { text: t(`plugins.perm.${p}`) }),
        el('span', { text: t(`plugins.perm.${p}.why`) }))));
}

/**
 * Asks for approval before installing (or updating) a plugin.
 * Returns `true` if the user accepts.
 */
export function confirmPlugin(item, update) {
    return new Promise((resolve) => {
        const check = el('input', { type: 'checkbox' });
        const ok = el('button', { class: 'btn btn--primary', type: 'button', disabled: true, text: t(update ? 'shop.update' : 'shop.install'), onclick: () => dialog.close('yes') });
        check.addEventListener('change', () => { ok.disabled = !check.checked; });
        const dialog = el('dialog', { class: 'modal plugin-confirm' },
            el('div', { class: 'modal__head' }, el('h2', { class: 'modal__title', text: t(update ? 'plugins.confirm.titleUpdate' : 'plugins.confirm.title', { name: item.name }) })),
            el('div', { class: 'modal__body' },
                el('p', { class: 'shop__warn' }, icon('shield', 'icon--sm'), t('plugins.confirm.warning')),
                el('p', { text: t('plugins.confirm.by', { name: item.publisher_name, version: item.software_version }) }),
                update ? changes(item) : null,
                el('h3', { class: 'plugin-confirm__sub', text: t('plugins.confirm.asks') }),
                permissionList(item.permissions),
                el('p', { class: 'plugin-confirm__never', text: t('plugins.confirm.never') }),
                el('label', { class: 'shop__gate-check' }, check, el('span', { text: t('plugins.confirm.accept') }))),
            el('div', { class: 'modal__foot' },
                el('button', { class: 'btn btn--ghost', type: 'button', text: t('shop.cancel'), onclick: () => dialog.close('no') }),
                ok));
        dialog.addEventListener('close', () => { dialog.remove(); resolve(dialog.returnValue === 'yes'); });
        document.body.append(dialog);
        dialog.showModal();
    });
}

/**
 * What an update changes: version, size, permissions gained or
 * lost. Shown before accepting, so that a new version is
 * never installed blindly.
 */
export function changes(item) {
    const before = item.installed_permissions ?? [];
    const added = (item.permissions ?? []).filter((p) => !before.includes(p));
    const removed = before.filter((p) => !(item.permissions ?? []).includes(p));
    const from = item.installed_software_version || String(item.installed_version ?? '?');
    const to = item.software_version || String(item.version);
    const rows = [
        [t('plugins.change.version'), `${from} → ${to}`],
        [t('plugins.change.size'), item.installed_size ? `${formatBytes(item.installed_size)} → ${formatBytes(item.package_size)}` : formatBytes(item.package_size)],
    ];
    return el('section', { class: 'plugin-changes' },
        el('h3', { class: 'plugin-confirm__sub', text: t('plugins.change.title') }),
        el('dl', { class: 'shop-detail__facts' }, rows.flatMap(([k, v]) => [el('dt', { text: k }), el('dd', { text: v })])),
        added.length
            ? el('div', { class: 'plugin-changes__added' },
                el('p', { class: 'shop__warn shop__warn--small' }, icon('shield', 'icon--sm'), t('plugins.change.added')),
                permissionList(added))
            : el('p', { class: 'plugin-changes__same', text: t('plugins.change.samePerms') }),
        removed.length ? el('p', { class: 'plugin-changes__removed', text: t('plugins.change.removed', { list: removed.map((p) => t(`plugins.perm.${p}`)).join(', ') }) }) : null);
}

/** "Open" button: its menu page, otherwise its Home app. */
export function openButton(plugin) {
    if (!plugin?.menu && !plugin?.home) return null;
    return el('button', { class: 'btn btn--primary btn--sm', type: 'button', onclick: () => openPlugin(plugin) },
        icon('play', 'icon--sm'), t('plugins.open'));
}

export function openPlugin(plugin) {
    if (plugin.menu) {
        location.hash = viewName(plugin.id);
        return;
    }
    location.hash = 'accueil';
    document.dispatchEvent(new CustomEvent('desktop:open', { detail: `plugin-${plugin.id}` }));
}

/** Installed plugin matching an item (once ready). */
export function mountedPlugin(id) {
    return installedPlugins().find((p) => p.id === id && !p.test) ?? null;
}

/** Loads an archive on trial, without publishing it. */
export async function tryPlugin(file) {
    try {
        const b64 = await new Promise((resolve, reject) => {
            const reader = new FileReader();
            reader.onload = () => resolve(String(reader.result).split(',')[1] ?? '');
            reader.onerror = reject;
            reader.readAsDataURL(file);
        });
        const plugin = await api.pluginTestLoad(b64);
        document.dispatchEvent(new CustomEvent('plugins:reload'));
        toast(t('plugins.testLoaded', { name: plugin.name }));
        return plugin;
    } catch (err) {
        toast(errorMessage(err), 'error');
        return null;
    }
}
