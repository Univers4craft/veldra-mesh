/**
 * La Boutique du bureau : des fonds d'écran (fixes ou animés), des plugins
 * et une vitrine de logiciels, publiés par les autres utilisateurs et
 * signés par leur auteur. Un fond est une image, une vidéo ou les réglages
 * d'une scène intégrée ; un logiciel est seulement téléchargé, jamais
 * lancé. Un plugin tourne isolé (iframe sans accès au reste), avec les
 * permissions que l'utilisateur a acceptées (voir plugins/host.js).
 */
import { api } from '../api.js';
import { t } from '../i18n.js';
import { el, errorMessage, icon, prefs, toast } from '../ui.js';
import { SOFTWARE_OK_KEY, formBadge, isAnimated, softwareAccepted, stateLabel, thumb } from './shop-common.js';
import { buildDetail } from './shop-detail.js';
import { buildPublish } from './shop-publish.js';
import { pluginsNote } from './shop-plugins.js';
import { buildPluginGuide } from './plugin-guide.js';
import { APPS, OPTIONAL_APPS } from './apps.js';
import { installedApps } from './installed-apps.js';

const TABS = ['applis', 'fonds', 'plugins', 'logiciels', 'miens'];
const FILTERS = ['tous', 'fixes', 'animes'];
const POLL_MS = 2000;

/** Remplit la fenêtre `body` de la Boutique. */
export function buildShop(body) {
    const st = { tab: 'applis', filter: 'tous', q: '', items: [], loading: false };
    let poll = 0;
    let searchTimer = 0;
    const content = el('div', { class: 'shop__content' });
    const tabs = el('div', { class: 'os-segment shop__tabs', role: 'tablist' });
    const search = el('input', {
        class: 'input shop__search', type: 'search',
        placeholder: t('shop.search'), 'aria-label': t('shop.search'),
    });
    search.addEventListener('input', () => {
        clearTimeout(searchTimer);
        searchTimer = setTimeout(() => { st.q = search.value.trim(); load(); }, 300);
    });
    const publish = el('button', { class: 'btn btn--primary btn--sm', type: 'button', onclick: () => openPublish() },
        icon('plus', 'icon--sm'), t('shop.publish'));
    const guide = el('button', { class: 'btn btn--ghost btn--sm', type: 'button', onclick: () => openGuide() },
        icon('info', 'icon--sm'), t('plugins.guide.button'));

    body.classList.add('boutique');
    body.replaceChildren(el('header', { class: 'shop__bar' }, tabs, search, publish, guide), content);
    drawTabs();
    load();
    const onApps = () => {
        if (!body.isConnected) document.removeEventListener('desktop:apps-changed', onApps);
        else if (st.tab === 'applis') load();
    };
    document.addEventListener('desktop:apps-changed', onApps);

    function drawTabs() {
        tabs.replaceChildren(...TABS.map((tab) => el('button', {
            class: 'os-segment__btn', type: 'button', role: 'tab',
            'aria-selected': String(st.tab === tab), 'aria-pressed': String(st.tab === tab), text: t(`shop.tab.${tab}`),
            onclick: () => { st.tab = tab; st.filter = 'tous'; drawTabs(); load(); },
        })));
        search.hidden = st.tab === 'miens' || st.tab === 'applis';
    }

    async function load() {
        clearTimeout(poll);
        if (st.tab === 'applis') {
            content.replaceChildren(appsList());
            return;
        }
        if (st.tab === 'logiciels' && !softwareAccepted()) {
            content.replaceChildren(softwareGate());
            return;
        }
        if (!st.items.length) content.replaceChildren(el('p', { class: 'shop__empty', text: t('shop.loading') }));
        try {
            st.items = await fetchItems();
        } catch (err) {
            content.replaceChildren(el('p', { class: 'shop__empty', text: errorMessage(err) }));
            return;
        }
        drawList();
        // Un téléchargement en cours : la liste se met à jour tant que la fenêtre est ouverte.
        if (st.items.some((i) => i.etat === 'telechargement') && body.isConnected) poll = setTimeout(load, POLL_MS);
    }

    async function fetchItems() {
        const q = st.q || null;
        if (st.tab === 'fonds') return (await api.shopList(null, q)).filter((i) => !i.hidden);
        if (st.tab === 'logiciels') return (await api.shopList('logiciel', q)).filter((i) => !i.hidden);
        if (st.tab === 'plugins') {
            const list = await api.shopList('plugin', q);
            // Un plugin installé ou retiré : le menu et l'accueil suivent.
            document.dispatchEvent(new CustomEvent('plugins:reload'));
            return list.filter((i) => !i.hidden);
        }
        const [fonds, soft, plugins] = await Promise.all([
            api.shopList(null, null), api.shopList('logiciel', null), api.shopList('plugin', null)]);
        return [...fonds, ...soft, ...plugins].filter((i) => i.mine);
    }

    function drawList() {
        const shown = st.items.filter((i) => st.tab !== 'fonds' || st.filter === 'tous'
            || (st.filter === 'animes') === isAnimated(i.form));
        const head = st.tab === 'fonds' ? filters() : st.tab === 'logiciels' ? softwareNote() : st.tab === 'plugins' ? pluginsNote() : null;
        const empty = el('p', { class: 'shop__empty', text: t(st.tab === 'miens' ? 'shop.emptyMine' : 'shop.empty') });
        content.replaceChildren(...[head,
            shown.length ? el('div', { class: `shop__grid${st.tab === 'logiciels' ? ' shop__grid--soft' : ''}` }, shown.map(card)) : empty]
            .filter(Boolean));
    }

    function filters() {
        return el('div', { class: 'shop__filters' }, FILTERS.map((f) => el('button', {
            class: 'chip chip--sm', type: 'button', 'aria-pressed': String(st.filter === f), text: t(`shop.filter.${f}`),
            onclick: () => { st.filter = f; drawList(); },
        })));
    }

    function softwareNote() {
        return el('p', { class: 'shop__warn shop__warn--small' }, icon('shield', 'icon--sm'), t('shop.soft.reminder'));
    }

    function card(item) {
        const label = stateLabel(item);
        return el('button', { class: 'shop-card', type: 'button', onclick: () => openDetail(item) },
            el('span', { class: 'shop-card__art' }, thumb(item), formBadge(item.form)),
            el('span', { class: 'shop-card__text' },
                el('strong', { class: 'shop-card__name', text: item.name }),
                el('span', { class: 'shop-card__by', text: t('shop.by', { name: item.publisher_name }) }),
                label && el('span', { class: `shop-card__state shop-card__state--${item.etat}`, text: label })));
    }

    /** Applis de Veldra Mesh à mettre sur le bureau : rien n'est téléchargé. */
    function appsList() {
        const have = installedApps();
        return el('div', { class: 'shop__apps' }, OPTIONAL_APPS.map((id) => {
            const def = APPS.find((a) => a.id === id);
            const on = have.includes(id);
            return el('div', { class: 'shop-app' },
                el('span', { class: 'shop-app__icon' }, icon(def?.icon ?? 'grid')),
                el('span', { class: 'shop-card__text' },
                    el('strong', { class: 'shop-card__name', text: t(`home.w.${id}`) }),
                    el('span', { class: 'shop-card__by', text: t(`shop.app.${id}`) })),
                el('button', {
                    class: `btn btn--sm ${on ? 'btn--ghost' : 'btn--primary'}`, type: 'button', text: t(on ? 'shop.removeApp' : 'shop.install'),
                    onclick: () => document.dispatchEvent(new CustomEvent(on ? 'desktop:remove-app' : 'desktop:install-app', { detail: id })),
                }));
        }));
    }

    function softwareGate() {
        const check = el('input', { type: 'checkbox' });
        const go = el('button', { class: 'btn btn--primary', type: 'button', disabled: true, text: t('shop.soft.enter'), onclick: () => {
            prefs.set(SOFTWARE_OK_KEY, '1');
            load();
        } });
        check.addEventListener('change', () => { go.disabled = !check.checked; });
        return el('section', { class: 'shop__gate' },
            icon('shield', 'shop__gate-icon'),
            el('h3', { text: t('shop.soft.title') }),
            el('p', { class: 'shop__warn', text: t('shop.soft.warning') }),
            el('ul', { class: 'shop__gate-list' },
                ['shown', 'never', 'yours'].map((k) => el('li', { text: t(`shop.soft.point.${k}`) }))),
            el('label', { class: 'shop__gate-check' }, check, el('span', { text: t('shop.soft.accept') })),
            go);
    }

    function openDetail(item) {
        clearTimeout(poll);
        buildDetail(content, item, { back: () => load(), changed: () => load() });
    }

    function openGuide() {
        clearTimeout(poll);
        buildPluginGuide(content, { back: () => load() });
    }

    function openPublish() {
        clearTimeout(poll);
        buildPublish(content, {
            software: softwareAccepted(),
            mine: st.items.filter((i) => i.mine),
            done: (item) => {
                toast(t('shop.published', { name: item.name }));
                st.tab = 'miens';
                drawTabs();
                load();
            },
            cancel: () => load(),
        }).catch((err) => toast(errorMessage(err), 'error'));
    }
}
