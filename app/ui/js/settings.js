/**
 * Settings: one page per section (account, appearance, region and language,
 * downloads, network, keys, catalogue, sources…). The account, API
 * keys and sources have their own module. Each change is
 * saved right away by the service, which corrects any out-of-range value.
 */
import { api, WEB_HIDDEN_SETTINGS } from './api.js';
import { applyAppearance } from './appearance.js';
import { initDisplay } from './display.js';
import { initAccountSettings } from './account-settings.js';
import { renderApiKeys } from './apikeys.js';
import { t } from './i18n.js';
import { CONTINENTS, languagesOf, roomName } from './languages.js';
import { bindCacheLimit } from './cache-limit.js';
import { bindMaskedPublishers } from './masked-publishers.js';
import { bindPorts } from './settings-ports.js';
import { initVpn } from './settings-vpn.js';
import { initServer } from './server/index.js';
import { initTorznab } from './torznab.js';
import { initDestination } from './destination.js';
import { initSources } from './sources.js';
import { initRescan } from './rescan.js';
import { bindSpeedPlan } from './speed-plan.js';
import { errorMessage, formatBytes, prefs, toast } from './ui.js';

/** Last saved appearance, applied before the service answers. */
const APPEARANCE_KEY = 'veldra.appearance';

export function initSettings({ onRenamed, onDeleted }) {
    const view = document.querySelector('[data-view="reglages"]');
    const account = initAccountSettings({ onRenamed, onDeleted });
    let current = null;

    async function save(patch) {
        try {
            current = await api.saveSettings({ ...current, ...patch });
            fill(view, current);
            sources.fill(current);
            cache.fill(current);
            plan.fill(current);
            document.dispatchEvent(new CustomEvent('settings:changed', { detail: current }));
        } catch (err) {
            toast(errorMessage(err), 'error');
            fill(view, current);
            sources.fill(current);
            cache.fill(current);
            plan.fill(current);
        }
    }
    const sources = initSources(view.querySelector('#s-sources'), save);
    const rescan = initRescan(view.querySelector('[data-rescan]'));
    initVpn();
    initServer();
    initTorznab();
    initDestination(view);
    // Setting changed elsewhere (X content from the catalogue, for example).
    document.addEventListener('settings:changed', (event) => {
        if (event.detail === current) return;
        current = event.detail;
        fill(view, current);
        sources.fill(current);
        cache.fill(current);
        plan.fill(current);
    });

    // Table of contents: each section has its own page.
    const nav = view.querySelector('[data-settings-nav]');
    const pages = [...view.querySelectorAll('.settings-sections > section')];
    // On the server web page, the PC's own sections are hidden: the first
    // section left is opened instead (#206).
    const shown = pages.filter((p) => p.id && !WEB_HIDDEN_SETTINGS.includes(p.id));
    const showPage = (id) => {
        const target = shown.some((p) => p.id === id) ? id : shown[0].id;
        pages.forEach((p) => { p.hidden = (p.id || p.dataset.page) !== target; });
        nav.querySelectorAll('[data-target]').forEach((l) => l.setAttribute('aria-current', String(l.dataset.target === target)));
        prefs.set('veldra.settingsPage', target);
        document.getElementById('content').scrollTo({ top: 0 });
        if (target === 's-sources') {
            sources.refresh();
            rescan.refresh();
        }
        document.dispatchEvent(new CustomEvent('settings:shown', { detail: target }));
    };
    document.addEventListener('settings:page', (event) => showPage(event.detail));
    nav.addEventListener('click', (event) => {
        const link = event.target.closest('[data-target]');
        if (!link) return;
        event.preventDefault();
        showPage(link.dataset.target);
    });
    showPage(prefs.get('veldra.settingsPage'));

    initDisplay(view, save);

    const appearance = view.querySelector('[data-form="appearance"]');
    appearance.addEventListener('change', () => {
        const f = appearance.elements;
        const next = {
            theme: f.theme.value,
            accent: f.accent.value,
            density: f.density.value,
            text_size: f.text_size.value,
            animations: f.animations.checked,
        };
        applyAppearance(next);
        prefs.setJson(APPEARANCE_KEY, next);
        save({ appearance: next });
    });

    view.querySelector('[data-pick-folder]').addEventListener('click', async () => {
        try {
            const dir = await api.pickFolder();
            if (dir) save({ download_dir: dir });
        } catch (err) {
            toast(errorMessage(err), 'error');
        }
    });
    view.querySelector('[data-open-dir]').addEventListener('click', () => {
        api.openFolder(current.download_dir).catch((err) => toast(errorMessage(err), 'error'));
    });

    const limits = view.querySelector('[data-form="limits"]');
    limits.addEventListener('change', () => {
        const num = (name) => Math.max(0, Number.parseInt(limits.elements[name].value, 10) || 0);
        save({
            download_limit_kib: num('download_limit_kib'),
            upload_limit_kib: num('upload_limit_kib'),
            max_active_downloads: Math.min(20, Math.max(1, num('max_active_downloads'))),
            disk_reserve_gb: Math.min(50, Math.max(1, num('disk_reserve_gb'))),
        });
    });
    limits.addEventListener('submit', (event) => event.preventDefault());

    const systemNotifs = view.querySelector('[data-system-notifs]');
    systemNotifs.addEventListener('change', () => save({ system_notifications: systemNotifs.checked }));

    const pauseExe = view.querySelector('[data-pause-exe]');
    pauseExe.addEventListener('change', () => save({ pause_executables: pauseExe.checked }));

    const autostart = view.querySelector('[data-autostart]');
    autostart.addEventListener('change', async () => {
        autostart.disabled = true;
        try {
            await api.setAutostart(autostart.checked);
            await save({ start_with_pc: autostart.checked });
            toast(autostart.checked ? t('set.autostartOn') : t('set.autostartOff'));
        } catch (err) {
            autostart.checked = !autostart.checked;
            toast(errorMessage(err), 'error');
        } finally {
            autostart.disabled = false;
        }
    });

    const cache = bindCacheLimit(view, save);
    const plan = bindSpeedPlan(view, save);
    const masked = bindMaskedPublishers(view.querySelector('[data-masked-publishers]'));

    view.querySelectorAll('[data-hide-adult]').forEach((box) => box.addEventListener('change', (event) => {
        save({ hide_adult: event.target.checked });
        document.dispatchEvent(new Event('catalogue:changed'));
    }));

    view.querySelector('[data-hide-publishers]')?.addEventListener('change', (event) => {
        save({ hide_publishers: event.target.value });
        document.dispatchEvent(new Event('catalogue:changed'));
    });

    bindLanguage(view.querySelector('[data-form="language"]'));
    const ports = bindPorts(view.querySelector('[data-form="ports"]'), save, () => current);

    return {
        async open() {
            account.refresh();
            renderApiKeys(view.querySelector('[data-api-keys]'));
            try {
                current = await api.settings();
                fill(view, current);
                sources.fill(current);
                cache.fill(current);
                plan.fill(current);
                ports.fill(current, true);
                api.catalogueSources().then((r) => cache.disk(r)).catch(() => { /* unknown space: nothing displayed */ });
                masked.refresh();
                if (!view.querySelector('#s-sources').hidden) sources.refresh();
                api.torrentsHealth().then((h) => {
                    view.querySelector('[data-engine-use]').textContent = t('set.engineUse', {
                        engine: formatBytes(h.engine_bytes), partial: formatBytes(h.partial_bytes), free: formatBytes(h.free_bytes ?? 0),
                    });
                }).catch(() => { /* unknown space: nothing displayed */ });
            } catch (err) {
                toast(errorMessage(err), 'error');
            }
        },
        /**
         * Reads the settings at startup to apply the appearance. The
         * last known appearance is applied right away: the window
         * is displayed without waiting for the service to finish starting.
         */
        async load() {
            const known = prefs.getJson(APPEARANCE_KEY, null);
            if (known) applyAppearance(known);
            try {
                current = await api.settings();
                applyAppearance(current.appearance);
                prefs.setJson(APPEARANCE_KEY, current.appearance);
                document.dispatchEvent(new CustomEvent('settings:changed', { detail: current }));
            } catch {
                /* service not ready yet: default appearance */
            }
        },
    };
}

function fill(view, s) {
    if (!s) return;
    const a = view.querySelector('[data-form="appearance"]').elements;
    a.theme.value = s.appearance.theme;
    a.accent.value = s.appearance.accent;
    a.density.value = s.appearance.density;
    a.text_size.value = s.appearance.text_size;
    a.animations.checked = s.appearance.animations;
    view.querySelector('[data-download-dir]').value = s.download_dir;
    const limits = view.querySelector('[data-form="limits"]').elements;
    limits.download_limit_kib.value = s.download_limit_kib;
    limits.upload_limit_kib.value = s.upload_limit_kib;
    limits.max_active_downloads.value = s.max_active_downloads;
    limits.disk_reserve_gb.value = s.disk_reserve_gb;
    view.querySelector('[data-autostart]').checked = s.start_with_pc;
    view.querySelector('[data-pause-exe]').checked = s.pause_executables !== false;
    view.querySelector('[data-system-notifs]').checked = s.system_notifications !== false;
    view.querySelectorAll('[data-hide-adult]').forEach((box) => { box.checked = s.hide_adult; });
    const pubs = view.querySelector('[data-hide-publishers]');
    if (pubs) pubs.value = s.hide_publishers || 'pieges';
}

/** Region and language: applying reloads the interface in the new language. */
function bindLanguage(form) {
    const { continent, locale } = form.elements;
    const room = document.querySelector('[data-chat-room]');

    const fillLocales = (selected) => {
        locale.replaceChildren(...languagesOf(continent.value).map((l) => new Option(l.native, l.code, false, l.code === selected)));
        showRoom();
    };
    const showRoom = () => { room.textContent = roomName(locale.value); };

    continent.replaceChildren(...CONTINENTS.map((c) => new Option(t(`continent.${c}`), c)));
    continent.addEventListener('change', () => fillLocales(null));
    locale.addEventListener('change', showRoom);

    api.interfacePrefs().then((prefs) => {
        continent.value = prefs.continent ?? 'europe';
        fillLocales(prefs.locale);
    }).catch(() => fillLocales(null));

    form.addEventListener('submit', async (event) => {
        event.preventDefault();
        try {
            await api.saveInterfacePrefs({ continent: continent.value, locale: locale.value });
            location.reload();
        } catch (err) {
            toast(errorMessage(err), 'error');
        }
    });
}
