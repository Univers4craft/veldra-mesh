/**
 * Page web du serveur : ce qui change dans l'interface quand elle est
 * servie par un serveur Docker ou NAS (voir backend.js).
 *  - Connexion : pseudo du compte de l'application, verrouillé ; pas de
 *    création de compte ni de sauvegarde à restaurer.
 *  - Bandeau : nom du serveur, compte connecté.
 *  - Ce qui ne concerne que le PC (chat, messages, compte, VPN, réglages
 *    du serveur) est caché.
 */
import { t } from '../i18n.js';
import { webServer } from './backend.js';

const HIDDEN_LINKS = [
    '[data-view-link="chat"]', '[data-view-link="messages"]',
    '[data-target="s-compte"]', '[data-target="s-serveur"]', '[data-target="s-vpn"]', '[data-target="s-cles"]',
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

    // Écran de connexion : le serveur et ce que sa page permet.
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

    // Formulaire de connexion : pseudo du compte reçu de l'application.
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
