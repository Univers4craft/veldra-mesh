/**
 * Réglages › Serveur : ajout d'un serveur (assistant en étapes : type,
 * connexion, installation, prêt) ou modification d'une connexion
 * enregistrée. Un nom libre, un type (Linux par SSH, Docker ou NAS en
 * connexion directe), l'adresse et le secret. Après l'enregistrement, la
 * page s'y connecte et propose d'installer le relais.
 * Les secrets ne sont jamais relus par l'interface : le service les range
 * dans le trousseau du système, un jeu par connexion.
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
/** Types : « linux » passe par SSH ; « docker » et « nas » en direct. */
export const TYPES = ['linux', 'docker', 'nas'];
export const kindOf = (type) => (type === 'linux' ? 'ssh' : 'direct');

export function connectionEditor({ onSaved, onCancel, onAdopted }) {
    const title = el('h3', { class: 'section__group-title' });
    const name = el('input', { class: 'input', name: 'name', maxlength: '40', autocomplete: 'off', placeholder: t('srv.namePlaceholder') });
    const typeChoice = (value, iconName) => el('label', { class: `srv-option srv-option--big srv-option--${value}` },
        el('input', { type: 'radio', name: 'type', value }),
        el('span', { class: 'srv-option__icon' }, icon(iconName)),
        el('span', { class: 'srv-option__title', text: t(`srv.type.${value}`) }),
        el('span', { class: 'srv-option__help', text: t(`srv.type.${value}Help`) }));
    const types = el('div', { class: 'srv-options srv-options--3', role: 'radiogroup', 'aria-label': t('srv.kind') },
        typeChoice('linux', 'server'), typeChoice('docker', 'package'), typeChoice('nas', 'layers'));
    const adopted = () => { close(); onAdopted?.(); };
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
    const submit = el('button', { class: 'btn btn--primary btn--sm', type: 'submit' }, icon('check-circle', 'icon--sm'), el('span', { text: t('srv.saveConnect') }));
    const cancel = el('button', { class: 'btn btn--ghost btn--sm', type: 'button', text: t('srv.cancel') });
    const back = el('button', { class: 'btn btn--ghost btn--sm', type: 'button', text: t('srv.back') });
    const next = el('button', { class: 'btn btn--primary btn--sm', type: 'button', text: t('srv.next') });
    const userField = field(t('srv.user'), user);
    const portField = field(t('srv.port'), port);
    const methodRow = el('div', { class: 'setting' },
        el('span', { class: 'setting__label', text: t('srv.method') }),
        el('div', { class: 'setting__control' }, methods));
    const sshHelp = el('p', { class: 'field__help', text: t('srv.secretHelp') });
    const directBox = el('div', { class: 'srv-auth' },
        field(t('srv.token'), token, t('srv.tokenHelp')),
        el('p', { class: 'field__help', text: t('srv.directHelp') }));
    const STEPS = ['type', 'connexion', 'installation', 'pret'];
    const stepper = el('ol', { class: 'srv-stepper' },
        ...STEPS.map((k, i) => el('li', { dataset: { step: k } }, el('span', { class: 'srv-stepper__n', text: String(i + 1) }), el('span', { text: t(`srv.step.${k}`) }))));
    const manualTitle = el('h4', { class: 'srv-subtitle', text: t('srv.connection') });
    const stepType = el('div', { class: 'srv-wizard__step' },
        el('h4', { class: 'srv-wizard__question', text: t('srv.whereInstall') }),
        types,
        el('div', { class: 'form form--inline' },
            el('div', { class: 'form__wide' }, field(t('srv.name'), name, t('srv.nameHelp')))));
    const stepConn = el('div', { class: 'srv-wizard__step' },
        guides.docker.root, guides.nas.root,
        manualTitle,
        el('div', { class: 'form form--inline' },
            el('div', { class: 'form__wide' }, field(t('srv.host'), host)), portField, userField),
        methodRow, passwordBox, keyBox, sshHelp, directBox);
    const form = el('form', { class: 'srv-card srv-wizard form', novalidate: true, hidden: true },
        title, stepper, stepType, stepConn,
        el('div', { class: 'srv-wizard__buttons' }, cancel, back, next, submit), file);

    /** Connexion modifiée, ou null pour un ajout. */
    let editing = null;
    /** Étape de l'ajout : « type » puis « connexion ». */
    let step = 'type';

    function goTo(target) {
        step = target;
        const adding = !editing;
        stepper.hidden = !adding;
        stepType.hidden = adding && step !== 'type';
        stepConn.hidden = adding && step !== 'connexion';
        for (const li of stepper.children) {
            const i = STEPS.indexOf(li.dataset.step);
            const here = STEPS.indexOf(step);
            li.className = i < here ? 'is-done' : i === here ? 'is-current' : '';
        }
        back.hidden = !adding || step === 'type';
        next.hidden = !adding || step !== 'type';
        submit.hidden = adding && step === 'type';
        showMethod();
    }
    next.addEventListener('click', () => goTo('connexion'));
    back.addEventListener('click', () => goTo('type'));
    types.addEventListener('dblclick', () => { if (!editing) goTo('connexion'); });
    const auth = () => form.elements.auth.value || 'password';
    const type = () => form.elements.type.value || 'linux';
    const kind = () => kindOf(type());
    const showMethod = () => {
        const direct = kind() === 'direct';
        for (const g of ['docker', 'nas']) {
            // Assistant seulement à l'ajout, à l'étape « Connexion ».
            const hide = type() !== g || Boolean(editing) || step !== 'connexion';
            if (guides[g].root.hidden !== hide) {
                guides[g].root.hidden = hide;
                guides[g].shown(!hide);
            }
        }
        manualTitle.textContent = t(direct && !editing ? 'srv.manual' : 'srv.connection');
        host.placeholder = direct ? '192.168.1.30' : '192.168.1.50';
        for (const box of [userField, methodRow, sshHelp]) box.hidden = direct;
        passwordBox.hidden = direct || auth() !== 'password';
        keyBox.hidden = direct || auth() !== 'key';
        directBox.hidden = !direct;
        portField.querySelector('.field__label').textContent = t(direct ? 'srv.portDirect' : 'srv.port');
    };
    methods.addEventListener('change', showMethod);
    types.addEventListener('change', () => {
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

    cancel.addEventListener('click', () => { close(); onCancel?.(); });

    form.addEventListener('submit', async (event) => {
        event.preventDefault();
        const direct = kind() === 'direct';
        if (!host.value.trim() || (!direct && !user.value.trim())) {
            toast(t(direct ? 'srv.directHostFirst' : 'srv.hostFirst'), 'error');
            return;
        }
        const sameKind = editing && editing.kind === kind() && editing.has_secret;
        let body;
        if (direct) {
            if (!token.value.trim() && !sameKind) {
                toast(t('srv.tokenFirst'), 'error');
                return;
            }
            body = { kind: 'direct', token: token.value.trim() || null };
        } else {
            const secret = auth() === 'password' ? password.value : key.value.trim();
            if (!secret && !(sameKind && editing.auth === auth())) {
                toast(t('srv.secretFirst'), 'error');
                return;
            }
            body = {
                kind: 'ssh',
                username: user.value.trim(),
                auth: auth(),
                password: auth() === 'password' ? password.value || null : null,
                key: auth() === 'key' ? key.value.trim() || null : null,
                passphrase: auth() === 'key' && key.value.trim() ? passphrase.value : null,
            };
        }
        setLoading(submit, true);
        const before = new Set((await api.serveurConnections().catch(() => ({ connections: [] }))).connections.map((c) => c.id));
        try {
            const list = await api.serveurSave({
                ...body,
                id: editing?.id ?? null,
                name: name.value.trim() || host.value.trim(),
                type: type(),
                host: host.value.trim(),
                port: Number.parseInt(port.value, 10) || PORTS[kind()],
            });
            toast(t('srv.saved', { name: name.value.trim() || host.value.trim() }));
            const id = editing?.id ?? list.connections?.find((c) => !before.has(c.id))?.id ?? null;
            close();
            onSaved(list, id);
        } catch (err) {
            toast(errorMessage(err), 'error');
        } finally {
            setLoading(submit, false);
        }
    });

    /** Ouvre la fiche : `conn` à modifier, ou rien pour une nouvelle connexion. */
    function open(conn = null) {
        editing = conn;
        title.textContent = conn ? t('srv.editTitle', { name: conn.name }) : t('srv.addTitle');
        title.hidden = !conn;
        name.value = conn?.name ?? '';
        host.value = conn?.host ?? '';
        user.value = conn?.username ?? '';
        form.elements.type.value = conn?.type ?? 'linux';
        port.value = String(conn?.port ?? PORTS[kind()]);
        form.elements.auth.value = conn?.auth ?? 'password';
        for (const input of [token, password, key, passphrase]) input.value = '';
        const kept = (k, a) => conn?.has_secret && conn.kind === k && (!a || conn.auth === a);
        token.placeholder = kept('direct') ? t('srv.tokenKeep') : '';
        password.placeholder = kept('ssh', 'password') ? t('srv.passwordKeep') : '';
        key.placeholder = kept('ssh', 'key') ? t('srv.keyKeep') : '-----BEGIN OPENSSH PRIVATE KEY-----';
        goTo(conn ? 'connexion' : 'type');
        form.hidden = false;
        form.scrollIntoView({ behavior: 'smooth', block: 'start' });
        name.focus({ preventScroll: true });
    }

    function close() {
        editing = null;
        form.hidden = true;
        for (const g of ['docker', 'nas']) {
            if (!guides[g].root.hidden) guides[g].shown(false);
            guides[g].root.hidden = true;
        }
        for (const input of [token, password, key, passphrase]) input.value = '';
    }

    return { form, open, close, isOpen: () => !form.hidden, editingId: () => editing?.id ?? null };
}
