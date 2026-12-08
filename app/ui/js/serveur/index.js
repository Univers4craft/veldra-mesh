/**
 * Réglages › Serveur : page complète pour installer et piloter un relais
 * Veldra Mesh sur le serveur de l'utilisateur (Debian, Ubuntu…), par SSH,
 * ou pour piloter le conteneur Docker d'un NAS (connexion directe).
 * Un conteneur a aussi sa page web (même interface, même compte) ; le
 * relais se pilote depuis cette page, qui se reconnecte et relit son état
 * toute seule tant qu'elle est affichée.
 */
import { api } from '../api.js';
import { t } from '../i18n.js';
import { el, errorMessage, setLoading, toast } from '../ui.js';
import { connectionForm } from './connexion.js';
import { relayConfigForm } from './config.js';
import { relayPanel } from './relais.js';
import { relayTorznab } from './torznab.js';
import { relayUpdates } from './maj.js';
import { relayKey } from './cle.js';
import { relayAlerts } from './alertes.js';
import { relayWebPage } from './pageweb.js';

const PAGE = 's-serveur';
const REFRESH_MS = 30_000;

export function initServeur() {
    const section = document.getElementById(PAGE);
    if (!section) return;
    let config = { configured: false };
    let timer = null;
    let visible = false;

    const systemInfo = el('dl', { class: 'kv' });
    const trust = el('button', { class: 'btn btn--ghost btn--sm', type: 'button', text: t('srv.trust'), hidden: true });
    const systemBox = el('div', { class: 'section__group', hidden: true }, systemInfo, el('div', { class: 'row' }, trust));
    const connection = connectionForm({
        onConnected: (test, error) => {
            showSystem(test, error);
            if (test) refresh();
        },
        onForgotten: () => { config = { configured: false }; draw(null); },
    });
    const relay = relayPanel({ onChanged: () => refresh() });
    const updates = relayUpdates({ onChanged: () => refresh() });
    const key = relayKey({ onChanged: () => refresh() });
    const alerts = relayAlerts();
    const webPage = relayWebPage({ onChanged: () => setTimeout(refresh, 5000) });
    const settings = relayConfigForm({ onApplied: () => setTimeout(refresh, 4000) });
    const torznab = relayTorznab();
    const journalText = el('pre', { class: 'srv-journal' });
    const journalButton = el('button', { class: 'btn btn--ghost btn--sm', type: 'button', text: t('srv.refresh') });
    const journal = el('details', { class: 'section__group srv-journal-box' },
        el('summary', { class: 'section__group-title', text: t('srv.journal') }),
        el('div', { class: 'row' }, journalButton), journalText);

    section.replaceChildren(
        el('div', { class: 'section__head' },
            el('h2', { class: 'section__title', text: t('srv.title') }),
            el('p', { class: 'section__text', text: t('srv.text') })),
        connection.form, systemBox, relay.root, updates.root, webPage.root, alerts.root, key.root, settings.form, journal, torznab.root);

    trust.addEventListener('click', async () => {
        setLoading(trust, true);
        try {
            showSystem(await api.serveurTrust());
            toast(t('srv.trusted'));
            refresh();
        } catch (err) {
            toast(errorMessage(err), 'error');
        } finally {
            setLoading(trust, false);
        }
    });
    journal.addEventListener('toggle', () => { if (journal.open) loadJournal(); });
    journalButton.addEventListener('click', loadJournal);

    async function loadJournal() {
        setLoading(journalButton, true);
        try {
            const { text } = await api.serveurJournal();
            journalText.textContent = text.trim() || t('srv.journalEmpty');
            journalText.scrollTop = journalText.scrollHeight;
        } catch (err) {
            journalText.textContent = errorMessage(err);
        } finally {
            setLoading(journalButton, false);
        }
    }

    function showSystem(test, error) {
        systemBox.hidden = !test && !error;
        trust.hidden = !(error && /clé du serveur a changé|server key changed/i.test(error));
        if (!test) {
            systemInfo.replaceChildren();
            return;
        }
        systemInfo.replaceChildren(
            el('dt', { text: t('srv.system') }), el('dd', { text: [test.system, test.machine, test.user].filter(Boolean).join(' · ') }),
            ...(test.fingerprint ? [el('dt', { text: t('srv.fingerprint') }), el('dd', { class: 'break', text: test.fingerprint })] : []));
    }

    function draw(state, error) {
        const known = config.configured;
        relay.root.hidden = !known;
        settings.form.hidden = !state?.installed;
        journal.hidden = !state?.installed;
        if (known) relay.show(state ? { ...state, user: config.username } : null, error);
        if (state?.installed) settings.fill(state);
        updates.show(known && state?.installed ? state : null);
        key.show(known ? state : null);
        alerts.show(known ? state : null);
        webPage.show(known ? state : null, config);
        torznab.show(known ? state : null, config);
    }

    async function refresh() {
        clearTimeout(timer);
        try {
            config = await api.serveur();
            connection.fill(config);
        } catch (err) {
            toast(errorMessage(err), 'error');
            return;
        }
        if (!config.configured) {
            draw(null);
            return;
        }
        try {
            draw(await api.serveurState());
        } catch (err) {
            draw(null, errorMessage(err));
            if (/clé du serveur a changé/i.test(errorMessage(err))) showSystem(null, errorMessage(err));
        }
        if (visible) timer = setTimeout(refresh, REFRESH_MS);
    }

    draw(null);
    document.addEventListener('settings:shown', (event) => {
        visible = event.detail === PAGE;
        if (visible) {
            refresh();
            relay.resumeJob();
        } else {
            clearTimeout(timer);
            relay.hide();
        }
    });
}
