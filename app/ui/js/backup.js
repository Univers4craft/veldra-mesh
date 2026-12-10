/**
 * Settings > Account > Profile backup: encrypted export and restore
 * (also from the login screen, "Switching PCs?"). The
 * encryption and all the checks are done on the Rust side.
 */
import { api } from './api.js';
import { t } from './i18n.js';
import { bindDialog, errorMessage, prefs, setLoading, toast } from './ui.js';

const MIN_PASSWORD = 10;
/** Same prefixes as `veldra_core::backup`: interface preferences. */
const DISPLAY_PREFIXES = ['veldra.', 'home.', 'boutique.'];

export function initBackup() {
    bindExport(document.querySelector('[data-form="backup-export"]'));
    const dialog = document.getElementById('backup-dialog');
    const open = bindRestore(dialog);
    document.querySelectorAll('[data-backup-open]').forEach((b) => b.addEventListener('click', open));
}

/** Display preferences kept by the embedded browser. */
function displayPrefs() {
    const out = {};
    try {
        for (let i = 0; i < localStorage.length; i += 1) {
            const key = localStorage.key(i);
            if (DISPLAY_PREFIXES.some((p) => key.startsWith(p))) out[key] = localStorage.getItem(key);
        }
    } catch { /* storage unavailable: export the rest */ }
    return out;
}

function help(form, message, ok) {
    const node = form.querySelector('[data-help="backup"]');
    node.textContent = message;
    node.dataset.state = ok ? 'ok' : 'error';
}

function bindExport(form) {
    const { current, password, confirm } = form.elements;
    form.addEventListener('submit', async (event) => {
        event.preventDefault();
        const problem =
            (!current.value && t('set.currentMissing')) ||
            (password.value.length < MIN_PASSWORD && t('auth.passwordTooShort', { n: MIN_PASSWORD })) ||
            (password.value !== confirm.value && t('auth.passwordsDiffer'));
        if (problem) {
            help(form, problem, false);
            return;
        }
        const button = form.querySelector('[type="submit"]');
        setLoading(button, true);
        try {
            const path = await api.backupExport(current.value, password.value, displayPrefs());
            if (!path) return;
            form.reset();
            help(form, t('backup.exported', { path }), true);
            toast(t('backup.exportedShort'));
        } catch (err) {
            help(form, errorMessage(err), false);
        } finally {
            setLoading(button, false);
        }
    });
}

function bindRestore(dialog) {
    bindDialog(dialog);
    const form = dialog.querySelector('form');
    const fileLabel = dialog.querySelector('[data-backup-file]');
    const errorBox = form.querySelector('[data-form-error]');
    let path = null;

    const showError = (message) => {
        errorBox.textContent = message ?? '';
        errorBox.hidden = !message;
    };

    dialog.querySelector('[data-backup-pick]').addEventListener('click', async () => {
        try {
            const picked = await api.backupPick();
            if (picked) {
                path = picked;
                fileLabel.textContent = picked;
                fileLabel.hidden = false;
                showError(null);
            }
        } catch (err) {
            showError(errorMessage(err));
        }
    });

    form.addEventListener('submit', async (event) => {
        event.preventDefault();
        const els = form.elements;
        const parts = {
            account: els.account.checked,
            settings: els.settings.checked,
            secrets: els.secrets.checked,
            display: els.display.checked,
        };
        const problem =
            (!path && t('backup.noFile')) ||
            (!els.password.value && t('backup.noPassword')) ||
            (!Object.values(parts).some(Boolean) && t('backup.nothing'));
        if (problem) {
            showError(problem);
            return;
        }
        const button = form.querySelector('[type="submit"]');
        setLoading(button, true);
        showError(null);
        try {
            const done = await api.backupRestore(path, els.password.value, parts);
            Object.entries(done.display ?? {}).forEach(([key, value]) => prefs.set(key, value));
            dialog.close();
            toast(done.pseudo ? t('backup.restoredAccount', { pseudo: done.pseudo }) : t('backup.restored'));
            // Everything is reread on reload: account, settings, display.
            setTimeout(() => window.location.reload(), 1500);
        } catch (err) {
            showError(errorMessage(err));
        } finally {
            setLoading(button, false);
        }
    });

    return () => {
        form.reset();
        path = null;
        fileLabel.textContent = '';
        fileLabel.hidden = true;
        showError(null);
        dialog.showModal();
    };
}
