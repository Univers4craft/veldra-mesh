/**
 * Réglages › Serveur : les serveurs enregistrés (serveurs Linux par SSH,
 * conteneurs Docker et NAS en connexion directe) et le pilotage du relais
 * Veldra Mesh de celui qu'on a choisi.
 *
 * En haut, la barre des serveurs (un clic pilote ce serveur) ; puis le
 * bandeau d'état du serveur piloté et ses onglets : Vue d'ensemble, Partage
 * et sources, Ressources et veille, Accès à distance (page web, Torznab),
 * Mises à jour, Sécurité, Journal. Les réglages du relais, rangés dans
 * plusieurs onglets, partent ensemble par la barre « Appliquer au serveur ».
 * La page relit l'état toute seule tant qu'elle est affichée.
 */
import { api } from '../api.js';
import { t } from '../i18n.js';
import { el, errorMessage, icon, setLoading, toast } from '../ui.js';
import { connectionEditor } from './connexion.js';
import { connectionList } from './connexions.js';
import { relayConfigForm } from './config.js';
import { relayHero } from './relais.js';
import { relayOverview } from './apercu.js';
import { relayTorznab } from './torznab.js';
import { relayUpdates } from './maj.js';
import { relayKey } from './cle.js';
import { relayAlerts } from './alertes.js';
import { relayWebPage } from './pageweb.js';
import { connectionCard, dangerCard } from './securite.js';
import { relayFirewall } from './parefeu.js';

const PAGE = 's-serveur';
const REFRESH_MS = 30_000;
const TAB_KEY = 'veldra.serveurOnglet';
const TABS = [
    ['vue', 'gauge', 'srv.tab.vue'],
    ['partage', 'layers', 'srv.tab.partage'],
    ['ressources', 'clock', 'srv.tab.ressources'],
    ['acces', 'globe', 'srv.tab.acces'],
    ['maj', 'package', 'srv.tab.maj'],
    ['securite', 'shield', 'srv.tab.securite'],
    ['journal', 'cat-logiciel', 'srv.tab.journal'],
];
/** Onglets utiles avant l'installation du relais, ou serveur injoignable. */
const BARE_TABS = new Set(['vue', 'securite']);

function storedTab() {
    try {
        const v = localStorage.getItem(TAB_KEY);
        return TABS.some(([k]) => k === v) ? v : 'vue';
    } catch {
        return 'vue';
    }
}

/** Carte : titre (avec icône), texte d'introduction, puis le contenu. */
function card(iconName, title, lead, ...children) {
    return el('section', { class: 'srv-card' },
        el('div', { class: 'srv-card__head' },
            el('h3', { class: 'srv-card__title' }, icon(iconName, 'icon--sm'), el('span', { text: title }))),
        lead && el('p', { class: 'srv-card__lead', text: lead }),
        ...children);
}

/** Bloc existant (titre et texte déjà dedans) présenté comme une carte. */
function wrap(root) {
    return el('section', { class: 'srv-card srv-card--block' }, root);
}

export function initServeur() {
    const section = document.getElementById(PAGE);
    if (!section) return;
    let current = null;
    let state = null;
    let stateError = null;
    let timer = null;
    let visible = false;
    let tab = storedTab();
    /** La liste des serveurs a été lue au moins une fois. */
    let loaded = false;

    const editor = connectionEditor({
        onSaved: async (list, id) => {
            connections.setAdding(false);
            connections.show(list);
            if (id && id !== list.active) await connections.connectTo(list.connections.find((c) => c.id === id));
            else refresh();
        },
        onCancel: () => { connections.setAdding(false); draw(); },
        onAdopted: () => { connections.setAdding(false); refresh(); },
    });
    const connections = connectionList({
        onAdd: () => {
            connections.setAdding(true);
            editor.open(null);
            draw();
        },
        onConnected: (c, test, error) => {
            editor.close();
            connections.setAdding(false);
            current = c;
            state = null;
            stateError = error ?? null;
            draw();
        },
        onChanged: () => refresh(),
    });

    const hero = relayHero({ onChanged: () => refresh(), onEdit: (c) => openEditor(c) });
    const overview = relayOverview({ onTab: (k) => selectTab(k) });
    const settings = relayConfigForm({ onApplied: () => setTimeout(refresh, 4000), onDirty: (n) => showDirty(n) });
    const updates = relayUpdates({ onChanged: () => refresh() });
    const key = relayKey({ onChanged: () => refresh() });
    const alerts = relayAlerts();
    const webPage = relayWebPage({ onChanged: () => setTimeout(refresh, 5000) });
    const torznab = relayTorznab();
    const firewall = relayFirewall();
    const connCard = connectionCard({
        onEdit: (c) => openEditor(c),
        onDisconnected: () => { current = null; state = null; refresh(); },
        onTrusted: () => refresh(),
    });
    const danger = dangerCard({
        uninstall: hero.uninstall,
        onForgotten: (list) => { current = null; state = null; connections.show(list); refresh(); },
    });

    // Installation pas encore faite, ou serveur injoignable : un mot dans la vue d'ensemble.
    const bareNote = el('p', { class: 'srv-card__lead' });
    const bare = el('section', { class: 'srv-card srv-card--note', hidden: true }, bareNote);

    const journalText = el('pre', { class: 'srv-journal' });
    const journalButton = el('button', { class: 'btn btn--ghost btn--sm', type: 'button' }, icon('refresh', 'icon--sm'), el('span', { text: t('srv.refresh') }));
    journalButton.addEventListener('click', loadJournal);

    const panels = {
        vue: el('div', { class: 'srv-panel' }, bare, overview.root),
        partage: el('div', { class: 'srv-panel srv-grid' },
            card('layers', t('srv.keepTitle'), t('srv.keepLead'), settings.parts.garde),
            card('cat-document', t('srv.sources'), t('srv.sourcesLead'), settings.parts.sources),
            el('section', { class: 'srv-card srv-card--wide', hidden: true, dataset: { shares: '' } },
                settings.parts.dossiers),
            el('section', { class: 'srv-card srv-card--wide' },
                el('div', { class: 'srv-card__head' },
                    el('h3', { class: 'srv-card__title' }, icon('network', 'icon--sm'), el('span', { text: t('srv.ports') }))),
                el('p', { class: 'srv-card__lead', text: t('srv.portsLead') }),
                el('div', { class: 'srv-ports' }, settings.parts.ports, firewall.root))),
        ressources: el('div', { class: 'srv-panel srv-grid srv-grid--stack' },
            card('gauge', t('srv.res.title'), '', settings.parts.ressources),
            el('section', { class: 'srv-card' }, settings.parts.veille)),
        acces: el('div', { class: 'srv-panel srv-grid' }, wrap(webPage.root), wrap(torznab.root)),
        maj: el('div', { class: 'srv-panel srv-grid srv-grid--wide' },
            wrap(updates.root),
            card('settings', t('srv.maj.how'), '', settings.parts.maj)),
        securite: el('div', { class: 'srv-panel srv-grid' }, connCard.root, wrap(alerts.root), wrap(key.root), danger.root),
        journal: el('div', { class: 'srv-panel' },
            el('section', { class: 'srv-card' },
                el('div', { class: 'srv-card__head' },
                    el('h3', { class: 'srv-card__title' }, icon('cat-logiciel', 'icon--sm'), el('span', { text: t('srv.journal') })),
                    journalButton),
                journalText)),
    };
    const sharesCard = panels.partage.querySelector('[data-shares]');

    const tabButtons = Object.fromEntries(TABS.map(([k, iconName, label]) => [k, el('button', {
        class: 'srv-tab', type: 'button', role: 'tab', dataset: { tab: k },
    }, icon(iconName, 'icon--sm'), el('span', { text: t(label) }))]));
    const tabBar = el('div', { class: 'srv-tabbar', role: 'tablist' }, ...Object.values(tabButtons));
    for (const [k, b] of Object.entries(tabButtons)) b.addEventListener('click', () => selectTab(k));

    // Barre des modifications pas encore envoyées au serveur.
    const dirtyText = el('strong');
    const dirtyCancel = el('button', { class: 'btn btn--ghost btn--sm', type: 'button', text: t('srv.cancel') });
    const dirtyApply = el('button', { class: 'btn btn--primary btn--sm', type: 'button', text: t('srv.applyServer') });
    const dirtyBar = el('div', { class: 'srv-applybar', hidden: true, role: 'status' },
        el('span', { class: 'srv-dot srv-dot--busy' }), dirtyText,
        el('span', { class: 'srv-applybar__help', text: t('srv.applyHelp') }),
        el('span', { class: 'srv-applybar__space' }), dirtyCancel, dirtyApply);
    dirtyCancel.addEventListener('click', () => settings.reset());
    dirtyApply.addEventListener('click', () => settings.apply(dirtyApply));

    const empty = el('section', { class: 'srv-card srv-card--note', hidden: true },
        el('p', { class: 'srv-card__lead', text: t('srv.pick') }));
    const pilot = el('div', { class: 'srv-pilot', hidden: true }, tabBar, ...Object.values(panels));

    section.classList.add('srv-page');
    section.replaceChildren(
        el('div', { class: 'section__head' },
            el('h2', { class: 'section__title', text: t('srv.title') }),
            el('p', { class: 'section__text', text: t('srv.text') })),
        connections.root, editor.form, empty, hero.root, pilot, dirtyBar);

    function showDirty(n) {
        dirtyBar.hidden = n === 0 || !state?.installed;
        dirtyText.textContent = t(n > 1 ? 'srv.changedMany' : 'srv.changedOne', { n });
    }

    function selectTab(k) {
        tab = k;
        try { localStorage.setItem(TAB_KEY, k); } catch { /* sans stockage */ }
        drawTabs();
        if (k === 'journal') loadJournal();
        section.scrollIntoView({ block: 'start' });
    }

    function drawTabs() {
        const installed = Boolean(state?.installed) && !stateError;
        for (const [k, b] of Object.entries(tabButtons)) {
            b.hidden = !installed && !BARE_TABS.has(k);
        }
        if (tabButtons[tab].hidden) tab = 'vue';
        for (const [k, b] of Object.entries(tabButtons)) {
            b.setAttribute('aria-selected', String(k === tab));
            panels[k].hidden = k !== tab;
        }
    }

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

    function openEditor(c) {
        editor.open(c);
        draw();
    }

    function draw() {
        const editing = editor.isOpen();
        const none = connections.all().length === 0;
        if (none && loaded && !editing) {
            connections.setAdding(true);
            editor.open(null);
            return draw();
        }
        empty.hidden = editing || Boolean(current) || none;
        hero.root.hidden = true;
        pilot.hidden = editing || !current;
        if (editing || !current) {
            dirtyBar.hidden = true;
            return undefined;
        }
        hero.show(current, state, stateError);
        const installed = Boolean(state?.installed) && !stateError;
        connections.setLive(stateError ? 'erreur' : !state ? null : !state.installed ? 'absent' : state.service === 'active' ? 'ok' : 'arret');
        bare.hidden = installed || !state && !stateError;
        bareNote.textContent = stateError ? t('srv.bareError') : t('srv.bareInstall');
        overview.root.hidden = !installed;
        if (installed) {
            overview.show(state, current);
            settings.fill(state);
            sharesCard.hidden = !state.folders;
        }
        firewall.show(current, state);
        updates.show(installed ? state : null);
        key.show(installed ? state : null);
        alerts.show(installed ? state : null);
        webPage.show(installed ? state : null, current);
        torznab.show(installed ? state : null, current);
        connCard.show(current, state, stateError);
        danger.show(current);
        drawTabs();
        showDirty(settings.changes());
        return undefined;
    }

    async function refresh() {
        clearTimeout(timer);
        let list;
        try {
            list = await api.serveurConnections();
        } catch (err) {
            toast(errorMessage(err), 'error');
            return;
        }
        loaded = true;
        connections.show(list);
        const active = connections.active();
        if (active?.id !== current?.id) {
            state = null;
            stateError = null;
        }
        current = active;
        if (!current) {
            draw();
            return;
        }
        draw();
        try {
            state = await api.serveurState();
            stateError = null;
        } catch (err) {
            state = null;
            stateError = errorMessage(err);
        }
        draw();
        if (visible) timer = setTimeout(refresh, REFRESH_MS);
    }

    draw();
    document.addEventListener('settings:shown', (event) => {
        visible = event.detail === PAGE;
        if (visible) {
            refresh();
            hero.resumeJob();
        } else {
            clearTimeout(timer);
            hero.hide();
        }
    });
}
