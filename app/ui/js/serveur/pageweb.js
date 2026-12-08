/**
 * Réglages › Serveur : page web du serveur. Un interrupteur l'allume ou la
 * coupe à distance (SSH, Docker, NAS), avec son accès :
 * - « public » (par défaut) : joignable depuis Internet, en HTTPS (certificat
 *   du serveur, empreinte affichée pour le reconnaître) ;
 * - « reseau » : réseau local et Tailscale seulement (HTTP) ;
 * - « tunnel » (SSH seulement) : rien d'ouvert, l'application ouvre un
 *   tunnel SSH chiffré et la page s'ouvre sur ce PC (http://localhost:…).
 * Le compte (celui de l'application) est envoyé tout seul ; un bouton
 * l'envoie pour qui s'est connecté sans retaper son mot de passe.
 */
import { api } from '../api.js';
import { t } from '../i18n.js';
import { el, errorMessage, formatDate, icon, setLoading, toast } from '../ui.js';

const WAYS = ['public', 'reseau', 'tunnel'];

export function relayWebPage({ onChanged } = {}) {
    const active = el('input', { type: 'checkbox' });
    const switchRow = el('label', { class: 'setting switch' },
        el('span', { class: 'setting__label', text: t('srv.web.switch') }),
        el('span', { class: 'setting__help', text: t('srv.web.switchHelp') }),
        el('span', { class: 'setting__control' }, active));
    const radios = {};
    const ways = el('div', { class: 'segmented srv-web__ways', role: 'radiogroup', 'aria-label': t('srv.web.access') },
        ...WAYS.map((w) => el('label', { 'data-way': w },
            radios[w] = el('input', { type: 'radio', name: 'srv-web-way', value: w }),
            el('span', { text: t(`srv.web.way.${w}`) }))));
    const wayHelp = el('p', { class: 'field__help' });
    const warning = el('p', { class: 'alert alert--warning' }, icon('alert', 'icon--sm'), el('span'));
    const apply = el('button', { class: 'btn btn--primary btn--sm', type: 'button', text: t('srv.web.apply'), hidden: true });
    const oldRelay = el('p', { class: 'alert alert--info', hidden: true, text: t('srv.web.old') });

    const open = el('button', { class: 'btn btn--primary btn--sm', type: 'button' }, icon('globe', 'icon--sm'), el('span', { text: t('srv.web.open') }));
    const address = el('dd', { class: 'break' });
    const certificate = el('dd', { class: 'break mono' });
    const certRow = [el('dt', { text: t('srv.web.cert') }), certificate];
    const account = el('dd');
    const password = el('input', { class: 'input', type: 'password', autocomplete: 'current-password', placeholder: t('srv.cle.password') });
    const send = el('button', { class: 'btn btn--ghost btn--sm', type: 'button' }, icon('key', 'icon--sm'), el('span', { text: t('srv.web.send') }));
    const details = el('div', { class: 'srv-web__details', hidden: true },
        el('div', { class: 'row' }, open),
        el('dl', { class: 'kv' },
            el('dt', { text: t('srv.web.address') }), address,
            ...certRow,
            el('dt', { text: t('srv.web.account') }), account),
        el('label', { class: 'field' }, el('span', { class: 'field__label', text: t('srv.cle.passwordLabel') }), password,
            el('span', { class: 'field__help', text: t('srv.web.help') })),
        el('div', { class: 'row' }, send));
    const choice = el('div', { class: 'field' }, el('p', { class: 'field__label', text: t('srv.web.access') }), ways, wayHelp, warning, el('div', { class: 'row' }, apply));
    const root = el('div', { class: 'section__group', hidden: true },
        el('h3', { class: 'section__group-title', text: t('srv.web.title') }),
        el('p', { class: 'section__text', text: t('srv.web.intro') }),
        oldRelay, switchRow, choice, details);

    let state = null;
    let config = null;
    let way = 'public';

    const ssh = () => config?.kind !== 'direct';
    const current = () => (state?.page_web ? state.page_web_acces || 'reseau' : null);

    function drawChoice() {
        for (const w of WAYS) radios[w].checked = w === way;
        radios.tunnel.closest('label').hidden = !ssh();
        wayHelp.textContent = t(`srv.web.wayHelp.${way}`);
        warning.hidden = way !== 'public';
        warning.lastChild.textContent = t('srv.web.publicWarning');
        // Page allumée avec un autre accès : bouton pour l'appliquer.
        apply.hidden = !(active.checked && current() && current() !== way);
        choice.hidden = !active.checked;
    }

    for (const w of WAYS) {
        radios[w].addEventListener('change', () => {
            way = w;
            drawChoice();
        });
    }

    async function save(on) {
        const busy = on && current() ? apply : null;
        if (busy) setLoading(busy, true);
        active.disabled = true;
        try {
            await api.serveurWebPage(on, way);
            toast(t(on ? 'srv.web.on' : 'srv.web.off'));
            onChanged?.();
        } catch (err) {
            toast(errorMessage(err), 'error');
            active.checked = Boolean(current());
            drawChoice();
        } finally {
            active.disabled = false;
            if (busy) setLoading(busy, false);
        }
    }

    active.addEventListener('change', () => {
        drawChoice();
        save(active.checked);
    });
    apply.addEventListener('click', () => save(true));

    open.addEventListener('click', async () => {
        setLoading(open, true);
        try {
            const { url } = await api.serveurWebOpen();
            address.textContent = url;
        } catch (err) {
            toast(errorMessage(err), 'error');
        } finally {
            setLoading(open, false);
        }
    });

    send.addEventListener('click', async () => {
        if (!password.value) { toast(t('srv.cle.noPassword'), 'error'); password.focus(); return; }
        setLoading(send, true);
        try {
            await api.serveurWebAccount(password.value);
            password.value = '';
            toast(t('srv.web.sent'));
        } catch (err) {
            toast(errorMessage(err), 'error');
        } finally {
            setLoading(send, false);
        }
    });

    function addressOf() {
        const host = (config?.host ?? '').includes(':') ? `[${config.host}]` : config?.host ?? '';
        switch (current()) {
        case 'public': return `https://${host}:${state.page_web}`;
        case 'tunnel': return state.tunnel_port ? `http://localhost:${state.tunnel_port}` : t('srv.web.tunnelAddress');
        default: return `http://${host}:${state.page_web}`;
        }
    }

    /** `s` : état du relais ; `c` : connexion enregistrée. */
    function show(s, c) {
        state = s;
        config = c;
        root.hidden = !s?.installed;
        if (root.hidden) return;
        const settable = Boolean(s.page_web_reglable);
        oldRelay.hidden = settable;
        switchRow.hidden = !settable;
        if (!active.disabled) {
            active.checked = Boolean(s.page_web);
            if (current()) way = current();
            else if (!ssh() && way === 'tunnel') way = 'public';
        }
        drawChoice();
        if (!settable) choice.hidden = true;
        details.hidden = !s.page_web;
        if (details.hidden) return;
        address.textContent = addressOf();
        const fp = s.page_web_empreinte;
        for (const n of certRow) n.hidden = !fp;
        certificate.textContent = fp ?? '';
        const acc = s.compte_web;
        account.textContent = acc ? t('srv.web.accountOk', { pseudo: acc.pseudo, date: formatDate(acc.set_at) }) : t('srv.web.noAccount');
    }

    return { root, show };
}
