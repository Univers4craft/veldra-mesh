/**
 * Communauté › Wiki : guides pas à pas, intégrés à l'application (rien n'est
 * téléchargé). Les articles sont dans js/wiki/fr.js et js/wiki/en.js ; une
 * langue sans traduction affiche les articles anglais.
 *
 * Un article est une liste de blocs, tous écrits en texte simple :
 *   { h: 'Sous-titre' }                 { p: 'Paragraphe' }
 *   { steps: ['…', '…'] }               { list: ['…', '…'] }
 *   { tip: '…' } / { warn: '…' }       { code: 'commande', copy: true }
 *   { table: [['Tête', '…'], ['…', '…']] }
 *   { go: 'Libellé', view: 'reglages', page: 's-torznab' }
 * Dans le texte, **gras** et `code` sont mis en forme ; rien n'est lu comme
 * du HTML.
 */
import { t, uiLanguage } from './i18n.js';
import { el, icon, prefs, toast } from './ui.js';
import { articles as fr } from './wiki/fr.js';
import { articles as en } from './wiki/en.js';

const LAST = 'veldra.wikiArticle';

/** Texte avec **gras** et `code`, en nœuds DOM. */
function inline(text) {
    return String(text).split(/(\*\*[^*]+\*\*|`[^`]+`)/g).filter(Boolean).map((part) => {
        if (part.startsWith('**') && part.endsWith('**')) return el('strong', { text: part.slice(2, -2) });
        if (part.startsWith('`') && part.endsWith('`')) return el('code', { class: 'code', text: part.slice(1, -1) });
        return document.createTextNode(part);
    });
}

function copyButton(text) {
    return el('button', { class: 'btn btn--ghost btn--sm wiki-code__copy', type: 'button', onclick: async () => {
        try {
            await navigator.clipboard.writeText(text);
            toast(t('wiki.copied'));
        } catch {
            toast(t('wiki.copyFailed'), 'error');
        }
    } }, icon('copy', 'icon--sm'), el('span', { text: t('wiki.copy') }));
}

function goTo(block) {
    if (block.page) document.dispatchEvent(new CustomEvent('settings:page', { detail: block.page }));
    location.hash = `#${block.view}`;
}

function renderBlock(b) {
    if (b.h) return el('h3', { class: 'wiki-article__h' }, inline(b.h));
    if (b.p) return el('p', {}, inline(b.p));
    if (b.steps) return el('ol', { class: 'wiki-steps' }, b.steps.map((s) => el('li', {}, inline(s))));
    if (b.list) return el('ul', { class: 'wiki-list' }, b.list.map((s) => el('li', {}, inline(s))));
    if (b.tip || b.warn) {
        return el('aside', { class: `wiki-note wiki-note--${b.warn ? 'warn' : 'tip'}` },
            icon(b.warn ? 'alert' : 'info', 'icon--sm'), el('p', {}, inline(b.warn ?? b.tip)));
    }
    if (b.code) {
        return el('div', { class: 'wiki-code' },
            el('pre', {}, el('code', { text: b.code })),
            b.copy ? copyButton(b.code) : null);
    }
    if (b.table) {
        const [head, ...rows] = b.table;
        return el('div', { class: 'wiki-table' }, el('table', {},
            el('thead', {}, el('tr', {}, head.map((c) => el('th', {}, inline(c))))),
            el('tbody', {}, rows.map((r) => el('tr', {}, r.map((c) => el('td', {}, inline(c))))))));
    }
    if (b.go) {
        return el('p', {}, el('button', { class: 'btn btn--primary btn--sm', type: 'button', onclick: () => goTo(b) },
            icon('chevron', 'icon--sm wiki-go__icon'), el('span', { text: b.go })));
    }
    return null;
}

/** Tout le texte d'un article, en minuscules sans accents, pour la recherche. */
function haystack(a) {
    const parts = [a.title, a.summary, ...a.blocks.flatMap((b) => [b.h, b.p, b.tip, b.warn, b.code, b.go,
        ...(b.steps ?? []), ...(b.list ?? []), ...(b.table ?? []).flat()])];
    return fold(parts.filter(Boolean).join(' '));
}

const fold = (s) => s.normalize('NFD').replace(/[̀-ͯ]/g, '').toLowerCase();

export function initWiki() {
    const root = document.querySelector('[data-wiki]');
    if (!root) return;
    let list = [];
    let current = null;
    let query = '';

    const search = el('input', {
        class: 'input wiki__search', type: 'search',
        placeholder: t('wiki.search'), 'aria-label': t('wiki.search'),
    });
    const toc = el('nav', { class: 'wiki__toc', 'aria-label': t('wiki.contents') });
    const none = el('p', { class: 'muted wiki__none', text: t('wiki.none'), hidden: true });
    const page = el('article', { class: 'wiki-article card' });
    root.replaceChildren(
        el('div', { class: 'wiki__side' }, search, toc, none),
        page);

    function drawToc() {
        const words = fold(query).split(/\s+/).filter(Boolean);
        const shown = list.filter((a) => words.every((w) => a.text.includes(w)));
        toc.replaceChildren(...shown.map((a) => el('button', {
            class: 'wiki__entry', type: 'button', 'aria-current': String(a.id === current),
            onclick: () => show(a.id),
        }, icon(a.icon, 'icon--sm'), el('span', { class: 'wiki__entry-text' },
            el('strong', { text: a.title }), el('span', { class: 'wiki__entry-sub', text: a.summary })))));
        none.hidden = shown.length > 0;
    }

    function show(id) {
        const a = list.find((x) => x.id === id) ?? list[0];
        if (!a) return;
        current = a.id;
        prefs.set(LAST, a.id);
        page.replaceChildren(
            el('header', { class: 'wiki-article__head' },
                el('span', { class: 'wiki-article__icon' }, icon(a.icon)),
                el('div', {},
                    el('h2', { class: 'wiki-article__title', text: a.title }),
                    el('p', { class: 'muted', text: a.summary }))),
            ...a.blocks.map(renderBlock).filter(Boolean));
        drawToc();
        document.getElementById('content')?.scrollTo({ top: 0 });
    }

    function load() {
        const source = uiLanguage() === 'fr' ? fr : en;
        list = source.map((a) => ({ ...a, text: haystack(a) }));
        show(current ?? prefs.get(LAST));
    }

    search.addEventListener('input', () => {
        query = search.value;
        drawToc();
    });
    load();
}
