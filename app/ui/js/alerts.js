/**
 * Demandes › Alertes : être prévenu dès qu'une fiche dont le titre contient
 * certains mots arrive au catalogue (film, jeu, livre, logiciel…), avec en
 * option une catégorie, une qualité et la confiance dans le partageur.
 * Contrairement à une demande, rien ne part sur le réseau : les alertes
 * restent sur ce PC, le service les vérifie à chaque tour de l'accueil.
 */
import { api } from './api.js';
import { CATEGORIES } from './catalogue-cards.js';
import { locale, t } from './i18n.js';
import { el, errorMessage, icon, setLoading, toast } from './ui.js';

const QUALITIES = ['2160p', '1080p', '720p', 'sd'];
const PUBLISHERS = ['tous', 'sans_douteux', 'fiables'];
const REFRESH_MS = 60_000;

const select = (name, options, value, label) => el('select', { class: 'input', name, 'aria-label': label },
    ...options.map(([v, text]) => el('option', { value: v, text, selected: v === (value ?? '') })));

function form(values, onSubmit, submitLabel) {
    const words = el('input', {
        class: 'input', name: 'words', required: true, maxlength: '120', value: values.words ?? '',
        placeholder: t('alerts.placeholder'), 'aria-label': t('alerts.words'),
    });
    const node = el('form', { class: 'alerts__form' },
        words,
        select('category', [['', t('alerts.anyCategory')], ...CATEGORIES.map((c) => [c, t(`category.${c}`)])], values.category, t('alerts.category')),
        select('quality', [['', t('alerts.anyQuality')], ...QUALITIES.map((q) => [q, t('alerts.quality', { q: q === 'sd' ? 'SD' : q })])], values.quality, t('alerts.qualityLabel')),
        select('publishers', PUBLISHERS.map((p) => [p, t(`alerts.pub.${p}`)]), values.publishers ?? 'tous', t('alerts.publishers')),
        el('button', { class: 'btn btn--primary', type: 'submit' }, icon('bell', 'icon--sm'), el('span', { text: submitLabel })));
    node.addEventListener('submit', async (event) => {
        event.preventDefault();
        const button = node.querySelector('[type="submit"]');
        const data = Object.fromEntries(new FormData(node));
        setLoading(button, true);
        try {
            await onSubmit(data);
        } catch (err) {
            toast(errorMessage(err), 'error');
        } finally {
            setLoading(button, false);
        }
    });
    return node;
}

function ago(secs) {
    const diff = Math.max(0, Date.now() / 1000 - secs);
    const rtf = new Intl.RelativeTimeFormat(locale(), { numeric: 'auto' });
    if (diff < 3600) return rtf.format(-Math.max(1, Math.round(diff / 60)), 'minute');
    if (diff < 86400) return rtf.format(-Math.round(diff / 3600), 'hour');
    return rtf.format(-Math.round(diff / 86400), 'day');
}

export function initAlerts() {
    const panel = document.querySelector('[data-alerts]');
    const count = document.querySelector('[data-alerts-count]');
    let items = [];
    let editing = null;
    let timer = null;

    const tags = (a) => [
        a.category ? t(`category.${a.category}`) : null,
        a.quality ? (a.quality === 'sd' ? 'SD' : a.quality) : null,
        a.publishers !== 'tous' ? t(`alerts.pub.${a.publishers}`) : null,
    ].filter(Boolean).join(' · ');

    function row(a) {
        if (editing === a.id) {
            return el('li', { class: 'card alerts__item alerts__item--edit' },
                form(a, async (data) => {
                    await api.alertUpdate(a.id, data);
                    editing = null;
                    await refresh();
                }, t('alerts.save')),
                el('button', { class: 'btn btn--ghost btn--sm', type: 'button', text: t('common.cancel'), onclick: () => { editing = null; render(); } }));
        }
        return el('li', { class: 'card alerts__item' },
            icon('bell', 'alerts__bell'),
            el('strong', { class: 'alerts__words', text: `« ${a.words} »` }),
            tags(a) && el('span', { class: 'badge badge--muted', text: tags(a) }),
            a.fresh > 0 && el('span', { class: 'badge alerts__fresh', text: t(a.fresh === 1 ? 'alerts.freshOne' : 'alerts.fresh', { n: a.fresh }) }),
            el('span', { class: 'alerts__when muted', text: a.last_hit ? ago(a.last_hit) : t('alerts.nothing') }),
            el('span', { class: 'alerts__actions' },
                a.fresh > 0 && el('button', {
                    class: 'btn btn--primary btn--sm', type: 'button', text: t('alerts.see'),
                    onclick: () => {
                        api.alertsSeen(a.id).catch(() => {});
                        location.hash = 'catalogue';
                        setTimeout(() => document.dispatchEvent(new CustomEvent('catalogue:search', { detail: { query: a.words, category: a.category } })));
                    },
                }),
                el('button', { class: 'btn btn--ghost btn--sm', type: 'button', text: t('alerts.edit'), onclick: () => { editing = a.id; render(); } }),
                el('button', {
                    class: 'icon-btn', type: 'button', title: t('alerts.remove'), 'aria-label': t('alerts.remove'),
                    onclick: async () => {
                        try {
                            await api.alertRemove(a.id);
                            await refresh();
                        } catch (err) {
                            toast(errorMessage(err), 'error');
                        }
                    },
                }, icon('trash'))));
    }

    function render() {
        const fresh = items.reduce((n, a) => n + (a.fresh > 0 ? 1 : 0), 0);
        count.hidden = items.length === 0;
        count.textContent = String(items.length);
        count.classList.toggle('chip__count--fresh', fresh > 0);
        panel.replaceChildren(
            el('section', { class: 'card alerts__new' },
                el('h2', { class: 'alerts__title', text: t('alerts.newTitle') }),
                el('p', { class: 'muted', text: t('alerts.intro') }),
                form({}, async (data) => {
                    await api.alertAdd(data);
                    toast(t('alerts.created', { words: data.words.trim() }));
                    await refresh();
                }, t('alerts.create'))),
            items.length
                ? el('ul', { class: 'alerts__list' }, items.map(row))
                : el('p', { class: 'alerts__empty muted', text: t('alerts.empty') }));
    }

    async function refresh() {
        clearTimeout(timer);
        try {
            items = (await api.alerts()).items ?? [];
            // Pas de redessin pendant une saisie : elle serait effacée.
            const typing = panel.contains(document.activeElement) && document.activeElement.matches('input, select');
            if (!typing && (!panel.hidden || !panel.childElementCount)) render();
            else {
                count.hidden = items.length === 0;
                count.textContent = String(items.length);
            }
        } catch {
            /* service indisponible : nouvel essai au prochain tour */
        }
        if (!panel.hidden) timer = setTimeout(refresh, REFRESH_MS);
    }

    document.addEventListener('alerts:show', () => refresh());
    refresh();
}
