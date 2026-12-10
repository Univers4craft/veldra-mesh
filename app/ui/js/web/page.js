/**
 * Server web page: what changes in the interface when it is
 * served by a Docker or NAS server (see backend.js).
 *  - Sign-in: username of the app's account, locked; no
 *    account creation or backup to restore.
 *  - Banner: server name, signed-in account.
 *  - What only concerns the PC (chat, messages, account, VPN, server
 *    settings) is hidden.
 */
import { t } from '../i18n.js';
import { WEB_HIDDEN_SETTINGS } from '../api.js';
import { webServer } from './backend.js';

const HIDDEN_LINKS = [
    '[data-view-link="chat"]', '[data-view-link="messages"]',
    ...WEB_HIDDEN_SETTINGS.map((id) => `[data-target="${id}"]`),
];

export function initWebPage() {
    const root = document.documentElement;
    const server = webServer();
    document.title = `Veldra Mesh · ${server.nom || t('web.server')}`;
    const style = document.createElement('style');
    style.textContent = `
        html[data-web] #auth .tabs, html[data-web] #auth .form__hint, html[data-web] #auth [data-region-tab] { display: none !important; }
        html[data-web] ${HIDDEN_LINKS.join(', html[data-web] ')} { display: none !important; }
        .web-banner { display: flex; flex-wrap: wrap; justify-content: space-between; gap: 4px 16px; padding: 6px 16px; font-size: 0.82rem; color: var(--color-text-muted); background: color-mix(in srgb, var(--color-primary) 12%, var(--color-surface)); border-bottom: 1px solid var(--color-border); }
        .web-banner strong { color: var(--color-text); }
        .web-note { margin: 0; font-size: 0.85rem; color: var(--color-text-muted); }
    `;
    document.head.append(style);

    const banner = document.createElement('div');
    banner.className = 'web-banner';
    const name = document.createElement('strong');
    name.textContent = t('web.banner', { name: server.nom || t('web.server') });
    const who = document.createElement('span');
    banner.append(name, who);
    document.body.prepend(banner);
    const showWho = () => {
        const s = webServer();
        who.textContent = s.connecte && s.compte ? t('web.who', { pseudo: s.compte.pseudo }) : t(s.acces === 'public' ? 'web.public' : 'web.local');
    };
    showWho();

    // Sign-in screen: the server and what its page allows.
    const title = document.querySelector('#auth .auth__title');
    if (title) {
        title.removeAttribute('data-i18n');
        title.textContent = t('web.title', { name: server.nom || t('web.server') });
    }
    const points = document.querySelector('#auth .auth__points');
    if (points) {
        ['#i-server', '#i-key', '#i-shield'].forEach((href, i) => points.querySelectorAll('use')[i]?.setAttribute('href', href));
        points.querySelectorAll('[data-i18n]').forEach((node, i) => {
            const key = ['web.point1', 'web.point2', 'web.point3'][i];
            if (key) {
                node.removeAttribute('data-i18n');
                node.textContent = t(key);
            }
        });
    }

    // Sign-in form: account username received from the app.
    const form = document.getElementById('form-login');
    if (form) {
        const pseudo = form.elements.pseudo;
        const account = server.compte;
        pseudo.value = account?.pseudo ?? '';
        pseudo.readOnly = true;
        pseudo.removeAttribute('list');
        const remember = form.querySelector('[data-i18n="auth.remember"]');
        if (remember) remember.textContent = t('web.remember');
        const note = document.createElement('p');
        note.className = account ? 'web-note' : 'alert alert--warning';
        note.textContent = account ? t('web.sameAccount') : t('web.noAccount');
        form.querySelector('button[type="submit"]')?.after(note);
        if (!account) form.querySelector('button[type="submit"]').disabled = true;
        form.addEventListener('submit', () => {
            const button = form.querySelector('button[type="submit"]');
            if (button) button.textContent = t('web.proving');
        }, true);
    }
    root.addEventListener('veldra:web-shown', showWho);
    window.addEventListener('veldra:web-expired', () => { location.reload(); });
}
