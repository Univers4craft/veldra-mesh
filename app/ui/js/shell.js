/**
 * Application une fois connecté : menu de gauche, vues, compte, et panneau
 * « Réseau et activité » rafraîchi toutes les deux secondes.
 */
import { api } from './api.js';
import { locale, t } from './i18n.js';
import { formatCount, formatDuration, formatSpeed, prefs, setText, toast } from './ui.js';

const POLL_MS = 2000;

export function initShell({ onLogout, onViewChange }) {
    const shell = document.getElementById('shell');
    let timer = null;

    restoreToggle(shell, 'sidebar');
    restoreToggle(shell, 'activity');
    // Fenêtre étroite : le panneau d'activité s'ouvre par-dessus la page, sans
    // changer la préférence gardée pour les grandes fenêtres.
    const narrow = window.matchMedia('(max-width: 1100px)');
    const activity = (open) => {
        if (narrow.matches) shell.dataset.peek = open ? 'open' : 'closed';
        else toggle(shell, 'activity');
    };
    shell.querySelectorAll('[data-toggle]').forEach((btn) => {
        btn.addEventListener('click', () => {
            if (btn.dataset.toggle === 'activity') activity(false);
            else toggle(shell, btn.dataset.toggle);
        });
    });
    shell.querySelector('[data-open-activity]').addEventListener('click', () => activity(true));
    narrow.addEventListener('change', () => { shell.dataset.peek = 'closed'; });

    window.addEventListener('hashchange', () => {
        if (!shell.hidden) onViewChange(showView(location.hash.slice(1)));
    });

    document.addEventListener('keydown', (event) => {
        if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'k' && !shell.hidden) {
            event.preventDefault();
            shell.querySelector('[data-search]').focus();
        }
    });

    shell.querySelector('[data-action="logout"]').addEventListener('click', async () => {
        await api.logout();
        onLogout();
    });

    // Un service qui redémarre (mise à jour) ne répond pas quelques
    // secondes : « Redémarrage » d'abord, « Service arrêté » s'il dure.
    // Un service débordé (gros import) est « occupé » : il n'est pas arrêté.
    let misses = 0;
    const MISSES_BEFORE_STOPPED = 4;
    async function refreshNetwork() {
        const status = shell.querySelector('.status');
        try {
            const net = await api.networkStatus();
            misses = net.state === 'service_arrete' ? misses + 1 : 0;
            if (net.state === 'service_arrete' && misses < MISSES_BEFORE_STOPPED) net.state = 'redemarrage';
            status.dataset.netState = net.state;
            setText('[data-net-label]', t(`net.state.${net.state}`), shell);
            const note = net.state === 'connecte' && net.firewalled
                ? t('net.firewalled')
                : t(`net.note.${net.state}`);
            const noteEl = shell.querySelector('[data-net-note]');
            noteEl.textContent = note;
            noteEl.hidden = !noteEl.textContent;
            const n = (v) => v.toLocaleString(locale());
            setText('[data-net="dht_nodes"]', n(net.dht_nodes), shell);
            // Les personnes en ligne (comme la page « Maillage »), plus soi-même une fois connecté.
            setText('[data-net="peers"]', n((net.online ?? 0) + (net.state === 'connecte' ? 1 : 0)), shell);
            // Adresses annoncées au rendez-vous DHT : anciennes annonces et PC injoignables compris.
            setText('[data-net="rendezvous"]', net.state === 'connecte' ? n(net.peers) : '—', shell);
            setText('[data-net="dht_size"]', net.dht_size ? `≈ ${formatCount(net.dht_size)}` : '—', shell);
            setText('[data-net="reachable"]', net.state === 'connecte' ? t(net.firewalled ? 'common.no' : 'common.yes') : '—', shell);
            setText('[data-net="down"]', formatSpeed(net.download_bps), shell);
            setText('[data-net="up"]', formatSpeed(net.upload_bps), shell);
            setText('[data-net="uptime"]', net.uptime_secs ? t('net.uptime', { time: formatDuration(net.uptime_secs) }) : '', shell);
            setText('[data-version]', net.version, shell);
            const upnp = net.upnp ? t(`net.upnp.${net.upnp}`) : '—';
            setText('[data-net="upnp"]', net.upnp_detail ? `${upnp} (${net.upnp_detail})` : upnp, shell);
            // Iroh : chat, présences, fiches et mises à jour (chiffré, passe les box fermées).
            const iroh = net.state === 'connecte'
                ? t('net.irohPeers', { n: n(net.iroh_peers ?? 0), relayed: n(net.iroh_relayed ?? 0) })
                    + (net.iroh_relay ? ` · ${t('net.irohRelay')}` : '')
                : '—';
            setText('[data-net="iroh"]', iroh, shell);
            // Comment ce PC parle aux autres Veldra : en direct, par un relais, ou les deux.
            const peers = net.iroh_peers ?? 0;
            const relayed = net.iroh_relayed ?? 0;
            const link = net.state !== 'connecte' ? '—'
                : peers === 0 ? t('net.link.searching')
                : relayed === 0 ? t('net.link.direct')
                : relayed >= peers ? t('net.link.relay')
                : t('net.link.mixed', { relayed: n(relayed) });
            setText('[data-net="link"]', link, shell);
            showWanted(net.wanted_shares ?? 0);
        } catch {
            misses += 1;
            const state = misses < MISSES_BEFORE_STOPPED ? 'redemarrage' : 'service_arrete';
            status.dataset.netState = state;
            setText('[data-net-label]', t(`net.state.${state}`), shell);
        }
    }

    // Quelqu'un attend un de nos partages : pastille sur « Mes partages » et
    // un message la première fois.
    let wanted = 0;
    function showWanted(count) {
        const badge = shell.querySelector('[data-shares-badge]');
        badge.hidden = count === 0;
        badge.textContent = String(count);
        if (count > wanted) toast(t('shares.wantedToast'));
        wanted = count;
    }

    return {
        open(session) {
            showSession(session);
            shell.hidden = false;
            onViewChange(showView(location.hash.slice(1)));
            refreshNetwork();
            timer = setInterval(refreshNetwork, POLL_MS);
        },
        showSession,
        close() {
            clearInterval(timer);
            shell.hidden = true;
        },
    };

    function showSession(session) {
        setText('[data-pseudo]', session.pseudo, shell);
        setText('[data-fingerprint]', session.fingerprint, shell);
        setText('[data-avatar]', session.pseudo.charAt(0).toUpperCase(), shell);
    }
}

/** Affiche la vue demandée et renvoie son nom. */
function showView(name) {
    const views = [...document.querySelectorAll('[data-view]')];
    const target = views.find((v) => v.dataset.view === name) ?? views[0];
    views.forEach((v) => { v.hidden = v !== target; });
    document.querySelectorAll('.sidebar__link[data-view-link]').forEach((link) => {
        if (link.dataset.viewLink === target.dataset.view) link.setAttribute('aria-current', 'page');
        else link.removeAttribute('aria-current');
    });
    document.getElementById('content').scrollTop = 0;
    document.dispatchEvent(new CustomEvent('view:show', { detail: target.dataset.view }));
    return target.dataset.view;
}

function toggle(shell, name) {
    const collapsed = shell.dataset[name] !== 'collapsed';
    shell.dataset[name] = collapsed ? 'collapsed' : 'open';
    prefs.set(`veldra.${name}`, shell.dataset[name]);
}

function restoreToggle(shell, name) {
    shell.dataset[name] = prefs.get(`veldra.${name}`) ?? 'open';
}
