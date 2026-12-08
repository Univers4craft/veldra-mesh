/**
 * Réglages › Téléchargements › « Ranger les téléchargements terminés » :
 * chaque téléchargement fini reçoit une place lisible par Plex, Jellyfin,
 * Kodi ou Emby, par des liens physiques (aucune copie, le partage continue).
 * Le service fait le rangement ; ici, le modèle, le dossier racine, un
 * exemple et le serveur multimédia à prévenir.
 */
import { api } from './api.js';
import { t } from './i18n.js';
import { debounce, el, errorMessage, icon, setLoading, toast } from './ui.js';

const GROUP_ICONS = { films: 'cat-film', series: 'cat-serie', musique: 'cat-musique', livres: 'cat-livre', programmes: 'cat-jeu' };
const MODELS = ['plex', 'kodi', 'perso'];
const PLACEHOLDERS = '{Titre} {Année} {Série} {S} {Artiste} {Album} {Auteur}';

export function initLibrary() {
    const root = document.querySelector('[data-library]');
    if (!root) return;
    let state = null;
    let shown = 'series';

    const save = debounce(async () => {
        try {
            const saved = await api.librarySet(state.config);
            // Saisie en cours : on garde le champ (et le curseur) en place.
            const typing = root.contains(document.activeElement) && document.activeElement.matches('input:not([type="checkbox"])');
            state = { ...saved, config: typing ? state.config : saved.config };
            if (typing) drawExample();
            else render();
        } catch (err) {
            toast(errorMessage(err), 'error');
        }
    }, 500);
    const preview = debounce(async () => {
        try {
            const view = await api.libraryPreview(state.config);
            state.examples = view.examples;
            drawExample();
        } catch { /* modèle en cours de saisie */ }
    }, 250);

    function change(mutate, { now = false } = {}) {
        mutate(state.config);
        if (now) render();
        save();
    }

    const exampleBox = el('div', { class: 'library__example' });
    function drawExample() {
        const ex = state.examples.find((e) => e.group === shown) ?? state.examples[0];
        if (!ex) return exampleBox.replaceChildren();
        const rootName = String(state.root).split(/[\\/]/).filter(Boolean).pop() ?? '';
        const lines = ex.result.map((r, i) => `${i === ex.result.length - 1 ? '└' : '├'}─ ${r}`);
        exampleBox.replaceChildren(
            el('p', { class: 'muted', text: t('library.example', { name: ex.source }) }),
            el('pre', { class: 'library__tree', text: [`${rootName}/`, ...lines].join('\n') }));
    }

    function groupRow(ex) {
        const perso = state.config.model === 'perso';
        const value = el('input', {
            class: 'input input--sm library__template', value: ex.template, spellcheck: 'false',
            'aria-label': t(`library.group.${ex.group}`),
            oninput: (e) => { state.config.templates[ex.group] = e.target.value; shown = ex.group; preview(); save(); },
            onfocus: () => { shown = ex.group; drawExample(); },
        });
        return el('li', { class: `library__row${shown === ex.group ? ' is-shown' : ''}` },
            icon(GROUP_ICONS[ex.group], 'icon--sm'),
            el('span', { class: 'library__group', text: t(`library.group.${ex.group}`) }),
            perso ? value : el('code', { class: 'library__code', text: `${ex.template}/` }),
            perso
                ? null
                : el('button', {
                    class: 'btn btn--ghost btn--sm', type: 'button', text: t('library.edit'),
                    onclick: () => change((c) => {
                        // Le modèle personnalisé part des chemins affichés.
                        for (const e of state.examples) c.templates[e.group] = c.templates[e.group] || e.template;
                        c.model = 'perso';
                        shown = ex.group;
                    }, { now: true }),
                }),
            el('button', {
                class: 'icon-btn', type: 'button', title: t('library.showExample'), 'aria-label': t('library.showExample'),
                onclick: () => { shown = ex.group; render(); },
            }, icon('view-list', 'icon--sm')));
    }

    function serverBlock() {
        const s = state.config.server;
        const kind = el('select', { class: 'input input--sm', 'aria-label': t('library.serverKind'), onchange: (e) => change((c) => { c.server.kind = e.target.value; }) },
            el('option', { value: 'jellyfin', text: 'Jellyfin / Emby', selected: s.kind === 'jellyfin' }),
            el('option', { value: 'plex', text: 'Plex', selected: s.kind === 'plex' }));
        const url = el('input', {
            class: 'input input--sm', type: 'url', value: s.url, placeholder: 'http://192.168.1.20:8096', 'aria-label': t('library.serverUrl'),
            onchange: (e) => change((c) => { c.server.url = e.target.value.trim(); }),
        });
        const token = el('input', {
            class: 'input input--sm', type: 'password', autocomplete: 'off', 'aria-label': t('library.serverToken'),
            placeholder: state.has_token ? t('library.tokenSaved') : t(s.kind === 'plex' ? 'library.tokenPlex' : 'library.tokenJellyfin'),
            onchange: (e) => change((c) => { c.server.token = e.target.value.trim(); }),
        });
        const test = el('button', { class: 'btn btn--ghost btn--sm', type: 'button', text: t('library.test') });
        test.addEventListener('click', async () => {
            setLoading(test, true);
            try {
                await api.libraryTestServer();
                toast(t('library.testOk'));
            } catch (err) {
                toast(errorMessage(err), 'error');
            } finally {
                setLoading(test, false);
            }
        });
        return el('div', { class: 'library__server' },
            el('label', { class: 'setting switch' },
                el('span', { class: 'setting__label', text: t('library.serverTitle') }),
                el('span', { class: 'setting__help', text: t('library.serverHelp') }),
                el('input', { class: 'setting__control', type: 'checkbox', checked: s.enabled, onchange: (e) => change((c) => { c.server.enabled = e.target.checked; }, { now: true }) })),
            s.enabled && el('div', { class: 'library__server-form' }, kind, url, token, test));
    }

    function render() {
        const c = state.config;
        c.templates ??= {};
        const organize = el('button', { class: 'btn btn--ghost btn--sm', type: 'button' }, icon('layers', 'icon--sm'), el('span', { text: t('library.organizeAll') }));
        organize.addEventListener('click', async () => {
            setLoading(organize, true);
            try {
                const r = await api.libraryOrganizeAll();
                const o = r.outcome;
                toast(o.failed.length
                    ? t('library.organizedFailed', { n: o.failed.length, error: o.failed[0] })
                    : t('library.organized', { files: o.linked, torrents: r.torrents }), o.failed.length ? 'error' : 'success');
            } catch (err) {
                toast(errorMessage(err), 'error');
            } finally {
                setLoading(organize, false);
            }
        });
        const pick = el('button', { class: 'btn btn--ghost btn--sm', type: 'button', text: t('library.chooseRoot') });
        pick.addEventListener('click', async () => {
            const path = await api.pickFolder().catch(() => null);
            if (path) change((cfg) => { cfg.root = path; });
        });
        root.replaceChildren(
            el('label', { class: 'setting switch' },
                el('span', { class: 'setting__label', text: t('library.title') }),
                el('span', { class: 'setting__help', text: t('library.help') }),
                el('input', { class: 'setting__control', type: 'checkbox', checked: c.enabled, onchange: (e) => change((cfg) => { cfg.enabled = e.target.checked; }, { now: true }) })),
            el('div', { class: 'library__body', hidden: !c.enabled },
                el('div', { class: 'library__head' },
                    el('span', { class: 'library__label', text: t('library.model') }),
                    el('div', { class: 'library__models', role: 'tablist' }, MODELS.map((m) => el('button', {
                        class: 'library__model', type: 'button', role: 'tab', 'aria-selected': String(c.model === m), text: t(`library.model.${m}`),
                        onclick: () => change((cfg) => { cfg.model = m; }, { now: true }),
                    }))),
                    el('span', { class: 'library__root muted', title: state.root, text: t('library.root', { path: state.root }) }),
                    pick,
                    c.root && el('button', { class: 'btn btn--ghost btn--sm', type: 'button', text: t('library.defaultRoot'), onclick: () => change((cfg) => { cfg.root = ''; }) })),
                el('ul', { class: 'library__rows' }, state.examples.map(groupRow)),
                c.model === 'perso' && el('p', { class: 'field__help', text: t('library.placeholders', { list: PLACEHOLDERS }) }),
                exampleBox,
                el('p', { class: 'field__help', text: t('library.links') }),
                el('div', { class: 'row' }, organize),
                serverBlock()));
        drawExample();
    }

    async function load() {
        try {
            state = await api.library();
            render();
        } catch {
            root.replaceChildren();
        }
    }
    document.addEventListener('view:show', (event) => { if (event.detail === 'reglages') load(); });
    load();
}
