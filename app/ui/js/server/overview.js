/**
 * Réglages › Serveur › Vue d'ensemble : les chiffres du relais (pairs,
 * fiches, joignable, mémoire, disque), un résumé de chaque réglage
 * important (un clic ouvre son onglet) et la fin du journal.
 */
import { api } from '../api.js';
import { t } from '../i18n.js';
import { el, formatBytes, formatCount, icon } from '../ui.js';

export function relayOverview({ onTab }) {
    const tiles = el('div', { class: 'srv-tiles' });
    const summary = el('div', { class: 'srv-summary' });
    const summaryTitle = el('h3', { class: 'srv-card__title' });
    const feed = el('ol', { class: 'srv-feed' });
    const allLog = el('button', { class: 'link', type: 'button', text: t('srv.logAll'), onclick: () => onTab('journal') });
    const root = el('div', { class: 'srv-overview' },
        tiles,
        el('div', { class: 'srv-grid srv-grid--wide' },
            el('section', { class: 'srv-card' },
                el('div', { class: 'srv-card__head' }, summaryTitle),
                summary),
            el('section', { class: 'srv-card' },
                el('div', { class: 'srv-card__head' },
                    el('h3', { class: 'srv-card__title' }, icon('cat-logiciel', 'icon--sm'), el('span', { text: t('srv.activity') })),
                    allLog),
                feed)));

    let prefs = null;
    let keyInfo = null;

    const tile = (iconName, label, value, help, bar) => el('div', { class: 'srv-tile' },
        el('span', { class: 'srv-tile__label' }, icon(iconName, 'icon--sm'), el('span', { text: label })),
        el('strong', { class: 'srv-tile__value' }, ...[].concat(value)),
        help && el('span', { class: 'srv-tile__help', text: help }),
        bar !== undefined && el('span', { class: 'srv-bar' }, el('span', { style: `width:${Math.round(Math.min(1, Math.max(0, bar)) * 100)}%` })));

    const item = (iconName, tone, title, text, tab) => {
        const b = el('button', { class: 'srv-summary__item', type: 'button', onclick: () => onTab(tab) },
            el('span', { class: `srv-summary__icon srv-summary__icon--${tone}` }, icon(iconName, 'icon--sm')),
            el('span', { class: 'srv-summary__text' }, el('strong', { text: title }), el('span', { text })));
        return b;
    };

    async function loadExtras() {
        try { prefs = await api.serverAlerts(); } catch { prefs = null; }
        try { keyInfo = await api.serverKeyInfo(); } catch { keyInfo = null; }
    }

    async function loadLog() {
        try {
            const { text } = await api.serverLog();
            const lines = text.split('\n').map((l) => l.trim()).filter(Boolean).slice(-8).reverse();
            feed.replaceChildren(...(lines.length
                ? lines.map((l) => el('li', { class: /erreur|échec|error|failed/i.test(l) ? 'is-bad' : '', text: l }))
                : [el('li', { class: 'is-empty', text: t('srv.logEmpty') })]));
        } catch {
            feed.replaceChildren(el('li', { class: 'is-empty', text: t('srv.logEmpty') }));
        }
    }

    function time(secs) {
        return new Date(secs * 1000).toLocaleTimeString(document.documentElement.lang || [], { hour: '2-digit', minute: '2-digit' });
    }

    /** `state` : état du relais installé ; `conn` : connexion pilotée. */
    async function show(state, conn, { reload = false } = {}) {
        const st = state.status;
        const c = state.config ?? {};
        const memLimit = c.ressources?.memoire_mo ? c.ressources.memoire_mo * 1024 * 1024 : 0;
        const rss = st?.memory_bytes ?? 0;
        const cacheBytes = (c.cache_limit_mb ?? 0) * 1024 * 1024;
        tiles.replaceChildren(
            tile('network', t('srv.peers'), st ? formatCount(st.peers) : '—', st ? t('srv.nodesValue', { n: formatCount(st.dht_nodes) }) : t('srv.inactive')),
            tile('layers', t('srv.listings'), formatCount(state.fiches ?? 0), t('srv.listingsPeers', { n: formatCount(state.fiches_pairs ?? 0) })),
            tile('globe', t('srv.reachable'),
                st ? el('span', { class: st.firewalled ? 'is-warn' : 'is-ok', text: t(st.firewalled ? 'srv.reachNoShort' : 'srv.yes') }) : '—',
                st ? (st.firewalled ? t('srv.reachNoHelp') : t('srv.reachYesHelp', { ports: `${c.fiche_port}–${c.dht_port}` })) : ''),
            tile('gauge', t('srv.res.memoryRow'),
                [formatBytes(rss), memLimit ? el('small', { text: ` / ${formatBytes(memLimit)}` }) : ''],
                memLimit ? '' : t('srv.noLimit'), memLimit ? rss / memLimit : undefined),
            tile('folder', t('srv.disk'),
                [formatBytes(state.data_bytes ?? 0), cacheBytes ? el('small', { text: ` / ${formatBytes(cacheBytes)}` }) : ''],
                t('srv.diskFree', { free: formatBytes(state.disk_free ?? 0) }), cacheBytes ? (state.data_bytes ?? 0) / cacheBytes : undefined));

        if (reload || prefs === null) await loadExtras();
        const docker = conn?.kind === 'direct';
        const items = [];
        // Page web.
        if (state.page_web) items.push(item('globe', 'blue', t('srv.sum.webOn'), t(`srv.web.way.${state.page_web_acces || 'reseau'}`), 'acces'));
        else items.push(item('globe', 'muted', t('srv.sum.webOff'), t('srv.sum.webOffHelp'), 'acces'));
        // Mises à jour.
        const m = state.maj;
        const auto = c.maj?.auto !== false;
        if (m?.pending || (m?.serveur && m.serveur.build > m.build)) items.push(item('download', 'warn', t('srv.sum.updateReady'), t('srv.update.ready'), 'maj'));
        else items.push(item('package', auto ? 'teal' : 'muted', t(auto ? 'srv.sum.updateAuto' : 'srv.sum.updateManual'), auto ? t(c.maj?.nuit === false ? 'srv.update.asap' : 'srv.update.night') : t('srv.sum.updateManualHelp'), 'maj'));
        // Veille des disques.
        if (c.veille?.active) {
            const v = state.veille;
            items.push(item('clock', 'violet', t('srv.sum.diskSleepOn', { n: c.veille.every_hours }), v?.next_at ? t('srv.diskSleep.next', { time: time(v.next_at) }) : t('srv.diskSleep.title'), 'ressources'));
        } else items.push(item('clock', 'muted', t('srv.sum.diskSleepOff'), t('srv.sum.diskSleepOffHelp'), 'ressources'));
        // Alertes.
        const on = prefs ? ['hors_ligne', 'disque', 'maj'].filter((k) => prefs[k] !== false).length : null;
        items.push(item('bell', on ? 'orange' : 'muted', on === null ? t('srv.alert.title') : t('srv.sum.alerts', { n: on }), t('srv.sum.alertsHelp'), 'securite'));
        // Clé du serveur.
        items.push(keyInfo?.copie
            ? item('key', 'blue', t('srv.sum.keyOk'), keyInfo.fingerprint || '', 'securite')
            : item('key', 'warn', t('srv.sum.keyNo'), t('srv.sum.keyNoHelp'), 'securite'));
        // Torznab.
        const tz = state.torznab;
        if (tz) items.push(item('magnet', tz.lan_open ? 'teal' : 'muted', t(tz.lan_open ? 'srv.sum.tzOn' : 'srv.sum.tzLocal'), t(tz.lan_open ? 'srv.sum.tzOnHelp' : 'srv.sum.tzLocalHelp'), 'acces'));
        if (docker && state.folders) {
            const shared = c.shares?.length ?? 0;
            items.push(item('folder', 'teal', t('srv.shares'), t('srv.sharesValue', { n: formatCount(shared), total: formatCount(state.folders.length) }), 'partage'));
        }
        const problems = items.filter((i) => i.querySelector('.srv-summary__icon--warn')).length;
        summaryTitle.replaceChildren(icon(problems ? 'alert' : 'check-circle', 'icon--sm'), el('span', { text: t(problems ? 'srv.sum.toCheck' : 'srv.sum.allGood') }));
        summaryTitle.classList.toggle('is-warn', problems > 0);
        summary.replaceChildren(...items);
        loadLog();
    }

    return { root, show };
}
