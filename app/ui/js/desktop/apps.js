/**
 * Applications du bureau : chacune remplit le corps de sa fenêtre et
 * renvoie, si besoin, une fonction de rafraîchissement.
 */
import { api } from '../api.js';
import { poster } from '../catalogue.js';
import { locale, t } from '../i18n.js';
import { buildCalculator } from './calculator.js';
import { buildCalendar } from './calendar.js';
import { buildClock } from './clock.js';
import { buildDuplicates } from './duplicates.js';
import { buildGoals } from './goals.js';
import { buildLegal } from './legal.js';
import { buildMines } from './mines.js';
import { buildSeasons } from './seasons.js';
import { buildSeries } from './series.js';
import { buildInspector, buildMaker, buildShareCalc } from './torrent-tools.js';
import { buildMyStats } from './my-stats.js';
import { buildWeather } from './weather.js';
import { pluginFrame } from '../plugins/host.js';
import { el, errorMessage, formatBytes, formatDuration, icon, prefs, toast } from '../ui.js';

const NOTES_KEY = 'home.notes';
const SPARK_POINTS = 40;

/**
 * Applications connues. `view` : simple raccourci vers une page du logiciel.
 * `fast` : rafraîchie toutes les quelques secondes. `size` : taille d'origine.
 * `system` : fenêtre du bureau lui-même, remplie par home.js.
 * `onDesktop: false` : dans le menu Démarrer seulement, sans icône.
 */
export const APPS = [
    { id: 'downloads', icon: 'download', fast: true, size: [380, 360] },
    { id: 'new', icon: 'grid', size: [560, 250] },
    { id: 'network', icon: 'network', fast: true, size: [340, 210] },
    { id: 'magnet', icon: 'plus', size: [420, 170] },
    { id: 'random', icon: 'star', size: [380, 230] },
    { id: 'stats', icon: 'grid', size: [360, 330] },
    { id: 'chat', icon: 'chat', size: [340, 250] },
    { id: 'notes', icon: 'edit', size: [320, 260] },
    { id: 'calendar', icon: 'calendar', size: [820, 560], minSize: [560, 420] },
    { id: 'calculator', icon: 'calculator', size: [300, 470], minSize: [260, 420] },
    { id: 'clock', icon: 'clock', size: [380, 400] },
    { id: 'weather', icon: 'cloud', size: [460, 400] },
    { id: 'mines', icon: 'mine', size: [420, 500], minSize: [320, 400] },
    { id: 'inspector', icon: 'magnet', size: [460, 440] },
    { id: 'maker', icon: 'package', size: [460, 480] },
    { id: 'sharecalc', icon: 'gauge', size: [400, 420] },
    { id: 'sharestats', icon: 'upload', size: [760, 640], minSize: [460, 420] },
    { id: 'series', icon: 'tv', size: [880, 640], minSize: [420, 420] },
    { id: 'seasons', icon: 'layers', size: [560, 560], minSize: [380, 320] },
    { id: 'goals', icon: 'gauge', size: [520, 540], minSize: [380, 320] },
    { id: 'duplicates', icon: 'copy', size: [540, 480], minSize: [380, 300] },
    { id: 'legal', icon: 'shield', size: [520, 520] },
    { id: 'boutique', icon: 'shop', size: [820, 600], minSize: [520, 420] },
    { id: 'settings', icon: 'settings', size: [680, 500], minSize: [420, 360], system: true },
    { id: 'customize', icon: 'palette', size: [700, 540], minSize: [420, 380], system: true, onDesktop: false },
];

/** Applications facultatives : présentes seulement une fois installées depuis la Boutique. */
export const OPTIONAL_APPS = ['calendar', 'calculator', 'mines', 'weather', 'clock', 'sharecalc', 'random'];

/**
 * Applis ajoutées par les plugins de la Boutique (permission « home ») :
 * identifiant `plugin-<id>`, titre du manifeste. Voir plugins/mount.js.
 */
export function registerPluginApps(plugins) {
    for (let i = APPS.length - 1; i >= 0; i -= 1) if (APPS[i].plugin) APPS.splice(i, 1);
    plugins.forEach((p) => APPS.push({
        id: `plugin-${p.id}`, icon: 'package', size: [p.home.width, p.home.height], plugin: p, title: p.home.title,
    }));
}

export function app(id) {
    return APPS.find((a) => a.id === id);
}

/** Remplit `body` ; renvoie la fonction de rafraîchissement (ou null). */
export function buildApp(id, body, ctx) {
    const plugin = app(id)?.plugin;
    if (plugin) {
        body.classList.add('plugin-window');
        body.append(pluginFrame(plugin, plugin.home.page ?? plugin.entry, 'home'));
        return null;
    }
    return BUILDERS[id](body, ctx);
}

const BUILDERS = {
    boutique(body) {
        // Chargée à l'ouverture : la Boutique lit elle-même la liste des applications.
        import('./shop.js').then((m) => m.buildShop(body));
        return null;
    },

    magnet(body) {
        const input = el('input', { class: 'input', type: 'text', spellcheck: 'false', placeholder: t('home.magnetPlaceholder'), 'aria-label': t('home.w.magnet') });
        const go = el('button', { class: 'btn btn--primary', type: 'submit' }, icon('download', 'icon--sm'), t('home.magnetGo'));
        const form = el('form', { class: 'widget__row' }, input, go);
        form.addEventListener('submit', async (event) => {
            event.preventDefault();
            const magnet = input.value.trim();
            if (!magnet) return;
            try {
                await api.torrentAdd(magnet);
                input.value = '';
                toast(t('home.magnetAdded'));
            } catch (err) {
                toast(errorMessage(err), 'error');
            }
        });
        body.append(el('p', { class: 'widget__hint', text: t('home.magnetHelp') }), form);
        return null;
    },

    downloads(body, { speeds }) {
        return async () => {
            const items = await api.torrents();
            const active = items.filter((i) => ['actif', 'metadonnees', 'attente', 'verification'].includes(i.state));
            const down = items.reduce((s, i) => s + (i.download_bps || 0), 0);
            const up = items.reduce((s, i) => s + (i.upload_bps || 0), 0);
            speeds.push(down);
            if (speeds.length > SPARK_POINTS) speeds.shift();
            const rows = active.slice(0, 4).map((item) => el('li', { class: 'widget-dl' },
                el('button', {
                    class: 'widget-dl__name', type: 'button', text: item.name, title: t('dl.openListing'),
                    onclick: () => openListingOf(item.id),
                }),
                el('progress', { class: 'progress', max: '100', value: String(Math.round(item.progress * 100)) }),
                el('span', { class: 'widget__meta', text: `${Math.round(item.progress * 100)} % · ↓ ${speed(item.download_bps)}${item.eta_secs ? ` · ${formatDuration(item.eta_secs)}` : ''}` })));
            body.replaceChildren(
                el('div', { class: 'widget__figures' },
                    figure(String(active.length), t('home.active')),
                    figure(speed(down), '↓'),
                    figure(speed(up), '↑')),
                sparkline(speeds),
                rows.length ? el('ul', { class: 'widget__list' }, ...rows) : el('p', { class: 'widget__hint', text: t('home.noDownload') }),
                el('a', { class: 'widget__link', href: '#telechargements', text: t('home.allDownloads') }));
        };
    },

    network(body) {
        return async () => {
            const n = await api.networkStatus();
            const online = n.state === 'connecte';
            body.replaceChildren(...[
                el('div', { class: 'widget-net' },
                    el('span', { class: `widget-net__pulse${online ? ' widget-net__pulse--on' : ''}`, 'aria-hidden': 'true' }),
                    el('strong', { text: t(online ? 'home.online' : 'home.offline') })),
                el('div', { class: 'widget__figures' },
                    figure(formatCountShort(n.dht_nodes), t('home.dhtNodes')),
                    figure(String((n.online ?? 0) + (online ? 1 : 0)), t('home.veldraOnline')),
                    figure(formatDuration(n.uptime_secs ?? 0), t('home.uptime'))),
                n.firewalled ? el('p', { class: 'widget__hint', text: t('home.firewalled') }) : null,
            ].filter(Boolean));
        };
    },

    new(body) {
        return async () => {
            const result = await api.catalogueSearch(query({ sort: 'recent', limit: 10 }));
            body.replaceChildren(el('div', { class: 'widget-strip' }, ...result.items.map(posterButton)));
        };
    },

    random(body) {
        const show = async () => {
            const first = await api.catalogueSearch(query({ limit: 1 }));
            if (!first.total) {
                body.replaceChildren(el('p', { class: 'widget__hint', text: t('home.emptyCatalogue') }));
                return;
            }
            const offset = Math.floor(Math.random() * first.total);
            const result = await api.catalogueSearch(query({ offset, limit: 1 }));
            const item = result.items[0];
            if (!item) return;
            body.replaceChildren(
                el('div', { class: 'widget-random' },
                    posterButton(item),
                    el('div', { class: 'widget-random__text' },
                        el('strong', { text: item.title }),
                        el('span', { class: 'widget__meta', text: [t(`category.${item.category}`), item.year].filter(Boolean).join(' · ') }),
                        el('button', { class: 'btn btn--ghost btn--sm', type: 'button', text: t('home.another'), onclick: () => show().catch(() => {}) }))));
        };
        return show;
    },

    stats(body) {
        return async () => {
            const result = await api.catalogueSearch(query({ limit: 1 }));
            const counts = [...result.counts].sort((a, b) => b[1] - a[1]);
            const max = Math.max(1, ...counts.map(([, n]) => n));
            body.replaceChildren(
                el('p', { class: 'widget__big', text: t('home.listingCount', { n: result.total.toLocaleString(locale()) }) }),
                el('ul', { class: 'widget-bars' }, ...counts.map(([cat, n]) => el('li', { class: 'widget-bars__row' },
                    el('span', { class: 'widget-bars__label', text: t(`category.${cat}`) }),
                    el('span', { class: 'widget-bars__track' }, el('span', { class: 'widget-bars__fill', dataset: { category: cat, width: String(Math.round((n / max) * 100)) } })),
                    el('span', { class: 'widget__meta', text: n.toLocaleString(locale()) })))));
            body.querySelectorAll('.widget-bars__fill').forEach((bar) => bar.style.setProperty('--fill', `${bar.dataset.width}%`));
        };
    },

    chat(body) {
        return async () => {
            const reply = await api.chatMessages();
            const last = (reply.messages ?? []).slice(-3);
            body.replaceChildren(
                last.length
                    ? el('ul', { class: 'widget__list' }, ...last.map((m) => el('li', { class: 'widget-chat' },
                        el('strong', { text: m.pseudo }),
                        el('span', { class: 'widget-chat__text', text: m.text || '📎' }))))
                    : el('p', { class: 'widget__hint', text: t('home.chatEmpty') }),
                el('a', { class: 'widget__link', href: '#chat', text: t('home.openChat') }));
        };
    },

    notes(body) {
        const area = el('textarea', { class: 'input widget-notes', rows: '5', placeholder: t('home.notesPlaceholder'), 'aria-label': t('home.w.notes') });
        area.value = prefs.get(NOTES_KEY) ?? '';
        area.addEventListener('input', () => prefs.set(NOTES_KEY, area.value));
        body.append(area);
        return null;
    },

    calendar: buildCalendar,
    calculator: buildCalculator,
    clock: buildClock,
    weather: buildWeather,
    mines: buildMines,
    inspector: buildInspector,
    maker: buildMaker,
    sharecalc: buildShareCalc,
    sharestats: buildMyStats,
    series: buildSeries,
    seasons: buildSeasons,
    goals: buildGoals,
    duplicates: buildDuplicates,
    legal: buildLegal,
};

function query(extra) {
    return { category: null, genre: null, query: '', year_min: null, year_max: null, sort: 'recent', offset: 0, limit: 10, ...extra };
}

/** Affiche cliquable ; l'image arrive après coup si la fiche en a une. */
function posterButton(item) {
    const art = poster(item.category, item.title, null);
    const button = el('button', {
        class: 'widget-poster', type: 'button', title: item.title,
        onclick: () => document.dispatchEvent(new CustomEvent('fiche:open', { detail: item.id })),
    }, art);
    if (item.has_image) {
        api.catalogueImage(item.id)
            .then((r) => { if (r.image_hex) art.replaceWith(poster(item.category, item.title, r.image_hex)); })
            .catch(() => { /* affiche générée gardée */ });
    }
    return button;
}

async function openListingOf(hash) {
    try {
        const { id } = await api.catalogueTorrent(hash);
        document.dispatchEvent(new CustomEvent('fiche:open', { detail: id }));
    } catch {
        toast(t('dl.noListing'));
    }
}

function figure(value, label) {
    return el('div', { class: 'widget-figure' },
        el('span', { class: 'widget-figure__value', text: value }),
        el('span', { class: 'widget-figure__label', text: label }));
}

/** Petite courbe du débit descendant (dernières minutes). */
function sparkline(values) {
    const ns = 'http://www.w3.org/2000/svg';
    const svg = document.createElementNS(ns, 'svg');
    svg.setAttribute('class', 'sparkline');
    svg.setAttribute('viewBox', `0 0 ${SPARK_POINTS} 20`);
    svg.setAttribute('preserveAspectRatio', 'none');
    const max = Math.max(1, ...values);
    const points = values.map((v, i) => `${i + SPARK_POINTS - values.length},${(20 - (v / max) * 18).toFixed(2)}`).join(' ');
    const line = document.createElementNS(ns, 'polyline');
    line.setAttribute('points', points);
    svg.append(line);
    return svg;
}

function speed(bps) {
    return `${formatBytes(bps || 0)}/s`;
}

function formatCountShort(n) {
    return (n ?? 0).toLocaleString(locale());
}
