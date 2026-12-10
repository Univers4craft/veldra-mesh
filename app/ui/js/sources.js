/**
 * Réglages > Sources du catalogue : Archive.org, les autres utilisateurs de
 * Veldra Mesh et les sources personnelles (collection Archive.org ou flux
 * RSS). Les listes vivent dans les réglages ; le service les vérifie et
 * relance l'import quand elles changent.
 */
import { api } from './api.js';
import { fillCategories } from './catalogue.js';
import { initProposals } from './proposals.js';
import { locale, t } from './i18n.js';
import { el, errorMessage, icon, toast } from './ui.js';

export function initSources(section, save) {
    const list = section.querySelector('[data-source-list]');
    const form = section.querySelector('[data-form="source"]');
    const status = section.querySelector('[data-import-status]');
    let current = null;
    let counts = {};
    let errors = {};
    let timer = null;

    fillSourceCategories(form.elements.category, false);

    const saveSources = (patch) => save({ sources: { ...current.sources, ...patch } });

    section.querySelector('[data-source-archive]').addEventListener('change', (event) => {
        saveSources({ archive_org: event.target.checked });
        document.dispatchEvent(new Event('catalogue:changed'));
    });
    section.querySelector('[data-source-refresh]').addEventListener('change', (event) => {
        saveSources({ refresh: event.target.value });
    });
    section.querySelector('[data-source-peers]').addEventListener('change', (event) => {
        saveSources({ peers: event.target.checked });
        document.dispatchEvent(new Event('catalogue:changed'));
    });

    const pick = section.querySelector('[data-source-pick]');
    const showKind = () => {
        const folder = form.elements.kind.value === 'dossier';
        pick.hidden = !folder;
        section.querySelector('[data-source-folder-help]').hidden = !folder;
        section.querySelector('[data-source-share]').hidden = folder;
        if (folder) form.elements.shared.checked = false;
        // « Automatique » n'existe que pour un dossier de .torrent.
        const chosen = form.elements.category.value;
        fillSourceCategories(form.elements.category, folder, folder ? 'auto' : chosen === 'auto' ? 'film' : chosen);
    };
    form.elements.kind.addEventListener('change', showKind);
    form.addEventListener('reset', () => setTimeout(showKind));
    pick.addEventListener('click', async () => {
        try {
            const dir = await api.pickFolder();
            if (dir) form.elements.value.value = dir;
        } catch (err) {
            toast(errorMessage(err), 'error');
        }
    });

    const CHECKS = {
        rss: [/^https?:\/\/\S+$/, 'set.sourceBadUrl'],
        archive: [/^[A-Za-z0-9_.-]{2,100}$/, 'set.sourceBadId'],
        dossier: [/^(\/|[A-Za-z]:[\\/])/, 'set.sourceBadFolder'],
    };

    form.addEventListener('submit', async (event) => {
        event.preventDefault();
        const f = form.elements;
        const value = f.value.value.trim();
        const [pattern, message] = CHECKS[f.kind.value] ?? CHECKS.rss;
        if (!f.name.value.trim() || !pattern.test(value)) {
            toast(t(message), 'error');
            return;
        }
        const saved = await addSource({
            kind: f.kind.value,
            name: f.name.value.trim(),
            value,
            category: f.category.value,
            adult: !current.hide_adult && f.adult.checked,
        }, f.kind.value !== 'dossier' && f.shared.checked);
        if (saved) form.reset();
    });

    /** Ajoute une source ; `shared` la propose aux autres si l'adresse le permet. */
    async function addSource(fields, shared = false) {
        const state = await api.authState().catch(() => ({}));
        const source = {
            ...fields,
            id: nextId(current.sources.custom),
            enabled: true,
            shared,
            pseudo: state.session?.pseudo ?? '',
        };
        await saveSources({ custom: [...current.sources.custom, source] });
        const saved = current.sources.custom.find((s) => s.id === source.id);
        if (!saved) return false;
        toast(t('set.sourceAdded', { name: source.name }));
        if (shared && !saved.shared) toast(t('set.shareRefused'), 'error');
        watch();
        proposals.refresh();
        return true;
    }
    const proposals = initProposals(section, (p) => addSource({
        kind: p.kind, name: p.name, value: p.value, category: p.category, adult: Boolean(p.adult),
    }));

    // Contenu X affiché : ajout d'une source X (formulaire prérempli).
    section.querySelector('[data-source-x-add]').addEventListener('click', () => {
        form.reset();
        setTimeout(() => {
            form.elements.adult.checked = true;
            form.elements.shared.checked = false;
            form.elements.name.focus();
            form.scrollIntoView({ block: 'center', behavior: 'smooth' });
        });
    });

    section.querySelector('[data-import-now]').addEventListener('click', async () => {
        try {
            await api.catalogueImport();
            watch();
        } catch (err) {
            toast(errorMessage(err), 'error');
        }
    });

    function render() {
        if (!current) return;
        // Contenu X masqué : ses sources disparaissent (gardées pour le jour où il est réaffiché).
        const hideX = current.hide_adult !== false;
        const custom = current.sources.custom.filter((s) => !(hideX && s.adult));
        section.querySelector('[data-source-x]').hidden = hideX;
        section.querySelector('[data-source-adult]').hidden = hideX;
        if (hideX) form.elements.adult.checked = false;
        list.replaceChildren(...custom.map((s) => row(s)));
        section.querySelector('[data-source-empty]').hidden = custom.length > 0;
        section.querySelectorAll('[data-source-count]').forEach((badge) => {
            const n = counts[badge.dataset.sourceCount] ?? 0;
            badge.textContent = t('set.listingCount', { n });
        });
    }

    function row(source) {
        const toggle = el('input', { type: 'checkbox', 'aria-label': t('set.sourceEnabled') });
        toggle.checked = source.enabled;
        toggle.addEventListener('change', () => {
            const custom = current.sources.custom.map((s) => (s.id === source.id ? { ...s, enabled: toggle.checked } : s));
            saveSources({ custom });
            document.dispatchEvent(new Event('catalogue:changed'));
        });
        const remove = el('button', {
            class: 'icon-btn',
            type: 'button',
            title: t('set.removeSource'),
            'aria-label': t('set.removeSource'),
            onclick: () => {
                saveSources({ custom: current.sources.custom.filter((s) => s.id !== source.id) });
                document.dispatchEvent(new Event('catalogue:changed'));
            },
        }, icon('trash', 'icon--sm'));
        const folder = source.kind === 'dossier';
        const kind = t({ rss: 'set.kindRss', dossier: 'set.kindFolder' }[source.kind] ?? 'set.kindArchive');
        const meta = [kind, !folder && t(`category.${source.category}`), (folder && counts[source.id] == null ? t('set.counting') : t('set.listingCount', { n: counts[source.id] ?? 0 })),
            source.shared && t('set.sharedTag'), source.adult && t('set.adultTag')].filter(Boolean).join(' · ');
        // Un dossier peut changer de catégorie (ses fiches sont alors refaites).
        const category = folder && el('select', { class: 'input select source__category', 'aria-label': t('set.sourceCategory') });
        if (category) {
            fillSourceCategories(category, true, source.category);
            category.addEventListener('change', () => {
                const custom = current.sources.custom.map((s) => (s.id === source.id ? { ...s, category: category.value } : s));
                saveSources({ custom });
                watch();
            });
        }
        // Dossier de .torrent : relecture de tous ses fichiers, tout de suite.
        const rescan = folder && source.enabled && el('button', {
            class: 'btn btn--ghost btn--sm', type: 'button', title: t('set.rescanHelp'),
            onclick: async () => {
                rescan.disabled = true;
                try {
                    await api.catalogueImport(source.id);
                    toast(t('set.rescanStarted', { name: source.name }));
                    watch();
                } catch (err) {
                    toast(errorMessage(err), 'error');
                }
                rescan.disabled = false;
            },
        }, icon('refresh', 'icon--sm'), el('span', { text: t('set.rescan') }));
        return el('li', { class: 'source' },
            el('span', { class: 'source__name', text: source.name }),
            el('span', { class: 'source__meta', text: `${meta} — ${source.value}` }),
            errors[source.id] && el('span', { class: 'source__meta field__error', text: errors[source.id] }),
            el('span', { class: 'source__actions' }, rescan, category, el('label', { class: 'switch' }, toggle), remove));
    }

    /** Suit l'import en cours jusqu'à sa fin. */
    function watch() {
        clearTimeout(timer);
        timer = setTimeout(refresh, 1500);
    }

    async function refresh() {
        try {
            const r = await api.catalogueSources();
            counts = r.counts ?? {};
            errors = r.import?.source_errors ?? {};
            status.textContent = importText(r.import);
            render();
            if (r.import?.running) watch();
            else document.dispatchEvent(new Event('catalogue:changed'));
        } catch (err) {
            status.textContent = errorMessage(err);
        }
    }

    return {
        fill(settings) {
            if (!settings) return;
            current = settings;
            section.querySelector('[data-source-archive]').checked = settings.sources.archive_org;
            section.querySelector('[data-source-refresh]').value = settings.sources.refresh ?? 'semaine';
            section.querySelector('[data-source-peers]').checked = settings.sources.peers;
            render();
            watch();
            proposals.refresh();
        },
        refresh,
    };
}

function importText(s) {
    if (!s) return '';
    if (s.running) return t('set.importRunning', { n: s.imported });
    if (s.last_error) return t('set.importError', { error: s.last_error });
    if (s.finished_at) {
        const time = new Date(s.finished_at * 1000).toLocaleTimeString(locale(), { hour: '2-digit', minute: '2-digit' });
        return t('set.importDone', { time, n: s.imported });
    }
    return '';
}

/** Catégories d'une source ; `withAuto` ajoute « Automatique » en tête. */
function fillSourceCategories(select, withAuto, selected = 'film') {
    fillCategories(select, selected);
    if (withAuto) select.prepend(new Option(t('category.auto'), 'auto', selected === 'auto', selected === 'auto'));
}

function nextId(custom) {
    const used = new Set(custom.map((s) => s.id));
    let i = 1;
    while (used.has(`src${i}`)) i += 1;
    return `src${i}`;
}
