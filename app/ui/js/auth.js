/**
 * Sign-up and sign-in screen. The checks shown here are
 * a convenience: the Rust service redoes all the validations.
 */
import { api } from './api.js';
import { t } from './i18n.js';
import { debounce, errorMessage, setLoading, toast } from './ui.js';

const MIN_PASSWORD = 10;

export function initAuth(onAuthenticated) {
    const root = document.getElementById('auth');
    const tabs = root.querySelector('.tabs');
    const forms = {
        login: document.getElementById('form-login'),
        register: document.getElementById('form-register'),
    };

    function show(name) {
        tabs.dataset.active = name;
        root.querySelectorAll('[role="tab"]').forEach((t) => t.setAttribute('aria-selected', String(t.dataset.authTab === name)));
        Object.entries(forms).forEach(([key, form]) => { form.hidden = key !== name; });
        forms[name].querySelector('input')?.focus();
    }

    root.querySelectorAll('[data-auth-tab]').forEach((el) => el.addEventListener('click', () => show(el.dataset.authTab)));

    bindLogin(forms.login, onAuthenticated);
    bindRegister(forms.register, onAuthenticated);

    return {
        open(profiles) {
            const list = root.querySelector('#known-profiles');
            list.replaceChildren(...profiles.map((p) => new Option(`${p.pseudo}·${p.fingerprint}`, p.pseudo)));
            if (profiles.length === 1) forms.login.elements.pseudo.value = profiles[0].pseudo;
            Object.values(forms).forEach((f) => { f.elements.password.value = ''; });
            root.hidden = false;
            show(profiles.length ? 'login' : 'register');
        },
        close() { root.hidden = true; },
    };
}

function showError(form, message) {
    const box = form.querySelector('[data-form-error]');
    box.textContent = message ?? '';
    box.hidden = !message;
}

function bindLogin(form, onAuthenticated) {
    form.addEventListener('submit', async (event) => {
        event.preventDefault();
        const { pseudo, password, remember } = form.elements;
        if (!pseudo.value.trim() || !password.value) {
            showError(form, t('auth.fillBoth'));
            return;
        }
        const button = form.querySelector('[type="submit"]');
        setLoading(button, true);
        showError(form, null);
        try {
            const session = await api.login(pseudo.value.trim(), password.value, remember.checked);
            if (session.remember_error) toast(t('auth.rememberFailed'), 'error');
            onAuthenticated(session);
        } catch (err) {
            showError(form, errorMessage(err));
            password.select();
        } finally {
            setLoading(button, false);
        }
    });
}

function bindRegister(form, onAuthenticated) {
    const { pseudo, password, confirm, terms } = form.elements;
    const help = (name) => form.querySelector(`[data-${name}-help]`);
    const state = { pseudoOk: false };

    const setHelp = (name, input, message, ok) => {
        const el = help(name);
        el.textContent = message;
        el.dataset.state = ok ? 'ok' : 'error';
        input.setAttribute('aria-invalid', String(!ok));
    };

    const checkPseudo = debounce(async () => {
        const value = pseudo.value.trim();
        if (!value) return;
        try {
            await api.checkPseudo(value);
            state.pseudoOk = true;
            setHelp('pseudo', pseudo, t('auth.pseudoFree'), true);
        } catch (err) {
            state.pseudoOk = false;
            setHelp('pseudo', pseudo, errorMessage(err), false);
        }
    }, 300);

    pseudo.addEventListener('input', () => { state.pseudoOk = false; checkPseudo(); });

    form.addEventListener('reset', () => {
        state.pseudoOk = false;
        ['pseudo', 'password', 'confirm'].forEach((name) => {
            const el = help(name);
            el.textContent = '';
            delete el.dataset.state;
            form.elements[name].removeAttribute('aria-invalid');
        });
        delete form.querySelector('[data-strength]').dataset.level;
        showError(form, null);
    });

    password.addEventListener('input', () => {
        const level = strength(password.value);
        const bar = form.querySelector('[data-strength]');
        bar.dataset.level = String(level);
        if (password.value.length < MIN_PASSWORD) {
            setHelp('password', password, t('auth.charsLeft', { n: MIN_PASSWORD - password.value.length }), false);
        } else {
            setHelp('password', password, t(`auth.strength${level}`), level >= 2);
        }
        if (confirm.value) confirm.dispatchEvent(new Event('input'));
    });

    confirm.addEventListener('input', () => {
        const same = confirm.value === password.value;
        setHelp('confirm', confirm, same ? t('auth.passwordsMatch') : t('auth.passwordsDiffer'), same);
    });

    form.addEventListener('submit', async (event) => {
        event.preventDefault();
        const problem =
            (!state.pseudoOk && t('auth.pickFreePseudo')) ||
            (password.value.length < MIN_PASSWORD && t('auth.passwordTooShort', { n: MIN_PASSWORD })) ||
            (confirm.value !== password.value && t('auth.passwordsDiffer')) ||
            (!terms.checked && t('auth.termsMissing'));
        if (problem) {
            showError(form, problem);
            return;
        }
        const button = form.querySelector('[type="submit"]');
        setLoading(button, true);
        showError(form, null);
        try {
            onAuthenticated(await api.register(pseudo.value.trim(), password.value, terms.checked));
            form.reset();
        } catch (err) {
            showError(form, errorMessage(err));
        } finally {
            setLoading(button, false);
        }
    });
}

/** Score from 1 to 4: length and variety of characters. */
function strength(value) {
    if (!value) return 0;
    const kinds = [/[a-z]/, /[A-Z]/, /\d/, /[^A-Za-z0-9]/].filter((r) => r.test(value)).length;
    let score = value.length >= 16 ? 2 : value.length >= MIN_PASSWORD ? 1 : 0;
    score += kinds >= 3 ? 2 : kinds >= 2 ? 1 : 0;
    return Math.max(1, Math.min(4, score));
}
