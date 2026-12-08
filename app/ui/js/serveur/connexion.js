/**
 * Réglages › Serveur : formulaire de connexion, au choix SSH (adresse, port,
 * identifiant, mot de passe ou clé) ou conteneur Docker d'un NAS (adresse
 * locale, port et jeton du conteneur). Les secrets ne sont jamais relus par
 * l'interface : le service les range dans le trousseau du système.
 */
import { api } from '../api.js';
import { t } from '../i18n.js';
import { el, errorMessage, icon, setLoading, toast } from '../ui.js';
import { dockerGuide } from './docker-guide.js';

/** Un champ : libellé au-dessus, aide en dessous. */
export function field(label, input, help) {
    return el('label', { class: 'field' },
        el('span', { class: 'field__label', text: label }), input,
        help && el('span', { class: 'field__help', text: help }));
}

/** Ports par défaut : SSH, et connexion directe d'un conteneur. */
const PORTS = { ssh: 22, direct: 47820 };
/**
 * Onglets : « linux » installe le relais par SSH ; « docker » et « nas »
 * expliquent comment lancer le conteneur, puis s'y connectent en direct.
 */
const TABS = ['linux', 'docker', 'nas'];
const TAB_KEY = 'veldra.serveurOnglet';
const kindOf = (tab) => (tab === 'linux' ? 'ssh' : 'direct');

function lastTab() {
    try {
        return localStorage.getItem(TAB_KEY);
    } catch {
        return null;
    }
}

export function connectionForm({ onConnected, onForgotten }) {
    const kindChoice = (value, label) => el('label', {},
        el('input', { type: 'radio', name: 'kind', value }), el('span', { text: label }));
    const kinds = el('div', { class: 'segmented srv-tabs', role: 'radiogroup', 'aria-label': t('srv.kind') },
        kindChoice('linux', t('srv.tabLinux')), kindChoice('docker', t('srv.tabDocker')), kindChoice('nas', t('srv.tabNas')));
    const adopted = async () => {
        try {
            fill(await api.serveur());
            onConnected(await api.serveurTest());
        } catch (err) {
            onConnected(null, errorMessage(err));
        }
    };
    const guides = { docker: dockerGuide('docker', { onAdopted: adopted }), nas: dockerGuide('nas', { onAdopted: adopted }) };
    guides.docker.root.hidden = true;
    guides.nas.root.hidden = true;
    const token = el('input', { class: 'input', name: 'token', type: 'password', autocomplete: 'new-password', spellcheck: 'false' });
    const host = el('input', { class: 'input', name: 'host', autocomplete: 'off', spellcheck: 'false', placeholder: '192.168.1.50' });
    const port = el('input', { class: 'input', name: 'port', type: 'number', min: '1', max: '65535', value: '22', inputmode: 'numeric' });
    const user = el('input', { class: 'input', name: 'username', autocomplete: 'off', spellcheck: 'false' });
    const password = el('input', { class: 'input', name: 'password', type: 'password', autocomplete: 'new-password' });
    const key = el('textarea', { class: 'input srv-key', name: 'key', rows: '4', spellcheck: 'false', placeholder: '-----BEGIN OPENSSH PRIVATE KEY-----' });
    const passphrase = el('input', { class: 'input', name: 'passphrase', type: 'password', autocomplete: 'new-password' });
    const file = el('input', { type: 'file', class: 'srv-file', 'aria-hidden': 'true', tabindex: '-1' });
    const method = (value, label) => el('label', {},
        el('input', { type: 'radio', name: 'auth', value }), el('span', { text: label }));
    const methods = el('div', { class: 'segmented' }, method('password', t('srv.password')), method('key', t('srv.key')));
    const passwordBox = el('div', { class: 'srv-auth' }, field(t('srv.password'), password));
    const keyBox = el('div', { class: 'srv-auth' },
        field(t('srv.keyLabel'), key),
        el('div', { class: 'row' },
            el('button', { class: 'btn btn--ghost btn--sm', type: 'button', onclick: () => file.click() }, icon('key', 'icon--sm'), el('span', { text: t('srv.keyFile') }))),
        field(t('srv.passphrase'), passphrase));
    const submit = el('button', { class: 'btn btn--primary btn--sm', type: 'submit' }, el('span', { text: t('srv.connect') }));
    const forget = el('button', { class: 'btn btn--ghost btn--sm', type: 'button', hidden: true, text: t('srv.forget') });
    const userField = field(t('srv.user'), user);
    const portField = field(t('srv.port'), port);
    const methodRow = el('div', { class: 'setting' },
        el('span', { class: 'setting__label', text: t('srv.method') }),
        el('div', { class: 'setting__control' }, methods));
    const sshHelp = el('p', { class: 'field__help', text: t('srv.secretHelp') });
    const directBox = el('div', { class: 'srv-auth' },
        field(t('srv.token'), token, t('srv.tokenHelp')),
        el('p', { class: 'field__help', text: t('srv.directHelp') }));
    const form = el('form', { class: 'section__group form', novalidate: true },
        el('h3', { class: 'section__group-title', text: t('srv.kind') }),
        kinds,
        guides.docker.root, guides.nas.root,
        el('h4', { class: 'srv-subtitle', text: t('srv.connection') }),
        el('div', { class: 'form form--inline' },
            el('div', { class: 'form__wide' }, field(t('srv.host'), host)), portField, userField),
        methodRow, passwordBox, keyBox, sshHelp, directBox,
        el('div', { class: 'row' }, submit, forget), file);

    let saved = { configured: false };
    const auth = () => form.elements.auth.value || 'password';
    const tab = () => form.elements.kind.value || 'linux';
    const kind = () => kindOf(tab());
    const showMethod = () => {
        const direct = kind() === 'direct';
        for (const name of ['docker', 'nas']) {
            const hide = tab() !== name || (saved.configured && saved.kind === 'direct');
            if (guides[name].root.hidden !== hide) {
                guides[name].root.hidden = hide;
                guides[name].shown(!hide);
            }
        }
        host.placeholder = direct ? '192.168.1.30' : '192.168.1.50';
        for (const box of [userField, methodRow, sshHelp]) box.hidden = direct;
        passwordBox.hidden = direct || auth() !== 'password';
        keyBox.hidden = direct || auth() !== 'key';
        directBox.hidden = !direct;
        portField.querySelector('.field__label').textContent = t(direct ? 'srv.portDirect' : 'srv.port');
    };
    methods.addEventListener('change', showMethod);
    kinds.addEventListener('change', () => {
        try {
            localStorage.setItem(TAB_KEY, tab());
        } catch { /* stockage indisponible : l'onglet n'est pas retenu */ }
        // Port par défaut de l'autre mode : on le remplace.
        const other = kind() === 'direct' ? PORTS.ssh : PORTS.direct;
        if (Number.parseInt(port.value, 10) === other || !port.value) port.value = String(PORTS[kind()]);
        showMethod();
    });

    file.addEventListener('change', async () => {
        const chosen = file.files?.[0];
        if (!chosen || chosen.size > 16 * 1024) return;
        key.value = await chosen.text();
        file.value = '';
    });

    form.addEventListener('submit', async (event) => {
        event.preventDefault();
        if (kind() === 'direct') {
            await saveDirect();
            return;
        }
        if (!host.value.trim() || !user.value.trim()) {
            toast(t('srv.hostFirst'), 'error');
            return;
        }
        const secret = auth() === 'password' ? password.value : key.value.trim();
        const sameAuth = saved.configured && saved.auth === auth() && saved.has_secret;
        if (!secret && !sameAuth) {
            toast(t('srv.secretFirst'), 'error');
            return;
        }
        setLoading(submit, true);
        try {
            saved = await api.serveurSave({
                kind: 'ssh',
                host: host.value.trim(),
                port: Number.parseInt(port.value, 10) || 22,
                username: user.value.trim(),
                auth: auth(),
                password: auth() === 'password' ? password.value || null : null,
                key: auth() === 'key' ? key.value.trim() || null : null,
                passphrase: auth() === 'key' && key.value.trim() ? passphrase.value : null,
            });
            password.value = '';
            key.value = '';
            passphrase.value = '';
            fill(saved);
            const test = await api.serveurTest();
            toast(t('srv.connected', { host: saved.host }));
            onConnected(test);
        } catch (err) {
            toast(errorMessage(err), 'error');
            onConnected(null, errorMessage(err));
        } finally {
            setLoading(submit, false);
        }
    });

    async function saveDirect() {
        if (!host.value.trim()) {
            toast(t('srv.directHostFirst'), 'error');
            return;
        }
        const sameKind = saved.configured && saved.kind === 'direct' && saved.has_secret;
        if (!token.value.trim() && !sameKind) {
            toast(t('srv.tokenFirst'), 'error');
            return;
        }
        setLoading(submit, true);
        try {
            saved = await api.serveurSave({
                kind: 'direct',
                host: host.value.trim(),
                port: Number.parseInt(port.value, 10) || PORTS.direct,
                token: token.value.trim() || null,
            });
            token.value = '';
            fill(saved);
            const test = await api.serveurTest();
            toast(t('srv.connected', { host: saved.host }));
            onConnected(test);
        } catch (err) {
            toast(errorMessage(err), 'error');
            onConnected(null, errorMessage(err));
        } finally {
            setLoading(submit, false);
        }
    }

    forget.addEventListener('click', async () => {
        try {
            saved = await api.serveurForget();
            fill(saved);
            toast(t('srv.forgotten'));
            onForgotten();
        } catch (err) {
            toast(errorMessage(err), 'error');
        }
    });

    function fill(config) {
        saved = config;
        if (config.configured) {
            host.value = config.host;
            port.value = String(config.port);
            user.value = config.username;
        }
        form.elements.kind.value = chosenTab(config);
        if (!config.configured && [String(PORTS.ssh), String(PORTS.direct), ''].includes(port.value)) port.value = String(PORTS[kind()]);
        form.elements.auth.value = config.configured ? config.auth : 'password';
        token.placeholder = config.configured && config.has_secret && config.kind === 'direct' ? t('srv.tokenKeep') : '';
        password.placeholder = config.configured && config.has_secret && config.auth === 'password' ? t('srv.passwordKeep') : '';
        key.placeholder = config.configured && config.has_secret && config.auth === 'key' ? t('srv.keyKeep') : '-----BEGIN OPENSSH PRIVATE KEY-----';
        forget.hidden = !config.configured;
        showMethod();
    }

    /** Onglet à montrer : celui du serveur enregistré, sinon le dernier choisi (Docker par défaut). */
    function chosenTab(config) {
        const remembered = lastTab();
        if (config.configured) {
            if ((config.kind || 'ssh') === 'ssh') return 'linux';
            return remembered === 'docker' || remembered === 'nas' ? remembered : 'nas';
        }
        if (form.elements.kind.value) return form.elements.kind.value;
        return TABS.includes(remembered) ? remembered : 'docker';
    }

    fill(saved);
    return { form, fill };
}
