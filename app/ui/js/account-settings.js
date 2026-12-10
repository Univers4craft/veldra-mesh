/**
 * Settings > Account: username, password, "Remember me" and
 * deletion. The Rust service redoes all the checks.
 */
import { api } from './api.js';
import { t } from './i18n.js';
import { debounce, errorMessage, setLoading, setText, toast } from './ui.js';

const MIN_PASSWORD = 10;

export function initAccountSettings({ onRenamed, onDeleted }) {
    const section = document.getElementById('s-compte');
    bindRename(section.querySelector('[data-form="rename"]'), onRenamed);
    bindPassword(section.querySelector('[data-form="password"]'));
    bindDelete(document.querySelector('[data-form="delete"]'), onDeleted);

    const remember = section.querySelector('[data-remember]');
    remember.addEventListener('change', async () => {
        try {
            await api.setRemember(remember.checked);
            toast(remember.checked ? t('set.rememberOn') : t('set.rememberOff'));
        } catch (err) {
            remember.checked = !remember.checked;
            toast(errorMessage(err), 'error');
        }
    });

    return {
        async refresh() {
            try {
                const info = await api.accountInfo();
                setText('[data-public-key]', info.public_key);
                remember.checked = info.remembered;
            } catch {
                /* session closed in the meantime */
            }
        },
    };
}

function help(form, name, message, ok) {
    const node = form.querySelector(`[data-help="${name}"]`);
    node.textContent = message;
    node.dataset.state = ok ? 'ok' : 'error';
}

async function submit(form, action) {
    const button = form.querySelector('[type="submit"]');
    setLoading(button, true);
    try {
        await action();
    } finally {
        setLoading(button, false);
    }
}

function bindRename(form, onRenamed) {
    const { pseudo, password } = form.elements;
    const check = debounce(async () => {
        const value = pseudo.value.trim();
        if (!value) return;
        try {
            await api.checkPseudo(value);
            help(form, 'pseudo', t('auth.pseudoFree'), true);
        } catch (err) {
            help(form, 'pseudo', errorMessage(err), false);
        }
    }, 300);
    pseudo.addEventListener('input', check);

    form.addEventListener('submit', (event) => {
        event.preventDefault();
        if (!pseudo.value.trim() || !password.value) {
            help(form, 'pseudo', t('set.fillBoth'), false);
            return;
        }
        submit(form, async () => {
            try {
                const session = await api.renamePseudo(pseudo.value.trim(), password.value);
                form.reset();
                help(form, 'pseudo', t('set.renamed', { pseudo: session.pseudo }), true);
                onRenamed(session);
            } catch (err) {
                help(form, 'pseudo', errorMessage(err), false);
            }
        });
    });
}

function bindPassword(form) {
    const { current, password, confirm } = form.elements;
    form.addEventListener('submit', (event) => {
        event.preventDefault();
        const problem =
            (!current.value && t('set.currentMissing')) ||
            (password.value.length < MIN_PASSWORD && t('auth.passwordTooShort', { n: MIN_PASSWORD })) ||
            (password.value !== confirm.value && t('auth.passwordsDiffer'));
        if (problem) {
            help(form, 'password', problem, false);
            return;
        }
        submit(form, async () => {
            try {
                await api.changePassword(current.value, password.value);
                form.reset();
                help(form, 'password', t('set.passwordChanged'), true);
            } catch (err) {
                help(form, 'password', errorMessage(err), false);
            }
        });
    });
}

function bindDelete(form, onDeleted) {
    form.addEventListener('submit', (event) => {
        event.preventDefault();
        const { password, confirm } = form.elements;
        if (!password.value || !confirm.checked) {
            toast(t('set.deleteMissing'), 'error');
            return;
        }
        submit(form, async () => {
            try {
                await api.deleteAccount(password.value);
                form.reset();
                toast(t('set.deleted'));
                onDeleted();
            } catch (err) {
                toast(errorMessage(err), 'error');
            }
        });
    });
}
