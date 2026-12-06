/** Réglages > Réseau : ouverture des ports. */
import { api } from './api.js';
import { t } from './i18n.js';
import { errorMessage, toast } from './ui.js';

/**
 * Ouverture des ports : automatique (UPnP) ou manuelle. Un changement de
 * port ne s'applique qu'au redémarrage du service, proposé aussitôt.
 */
export function bindPorts(form, save, settings) {
    const f = form.elements;
    let running = null; // ports (et mot de réseau) du service en cours
    const portsOf = (n) => [n.torrent_port, n.fiche_port, n.dht_port, n.rendezvous_key].join();

    const show = (n) => {
        form.querySelector('[data-ports-manual]').hidden = n.upnp;
        form.querySelector('[data-ports-list]').textContent =
            `TCP ${n.torrent_port} · TCP ${n.fiche_port} · UDP ${n.dht_port}`;
        showFirewallHint(n);
        form.querySelector('[data-ports-restart]').hidden = running === null || running === portsOf(n);
    };

    form.addEventListener('change', async () => {
        const port = (name) => Number.parseInt(f[name].value, 10) || 0;
        await save({
            network: {
                ...settings().network,
                upnp: f.mode.value === 'upnp',
                torrent_port: port('torrent_port'),
                fiche_port: port('fiche_port'),
                dht_port: port('dht_port'),
                rendezvous_key: f.rendezvous_key.value,
            },
        });
        show(settings().network);
    });
    form.addEventListener('submit', (event) => event.preventDefault());

    // Pare-feu détecté sur ce PC : « ufw », « firewalld », « windows »,
    // « aucun », ou null tant qu'on ne sait pas.
    let firewallKind = null;

    /** Consigne pour le pare-feu de ce PC, selon le système : jamais de commande ufw sous Windows. */
    const showFirewallHint = (n) => {
        const text = form.querySelector('[data-ports-firewall]');
        const command = form.querySelector('[data-ports-command]');
        const hint = FIREWALL_HINTS[firewallKind] ?? FIREWALL_HINTS.inconnu;
        text.hidden = !hint.key;
        if (hint.key) {
            text.dataset.i18n = hint.key; // gardée si la langue change
            text.textContent = t(hint.key);
        }
        command.hidden = !hint.command;
        command.textContent = hint.command ? hint.command(n) : '';
    };

    const firewall = form.querySelector('[data-firewall]');
    const showFirewall = async () => {
        try {
            const state = await api.firewallState();
            firewallKind = state.kind;
            firewall.hidden = state.kind === 'aucun';
            form.querySelector('[data-firewall-text]').textContent = t(`set.firewallKind.${state.kind}`);
        } catch {
            firewallKind = null;
            firewall.hidden = true;
        }
        showFirewallHint(settings().network);
    };
    form.querySelector('[data-firewall-allow]').addEventListener('click', async (event) => {
        const button = event.currentTarget;
        button.disabled = true;
        try {
            await api.firewallAllow();
            toast(t('set.firewallDone'));
        } catch (err) {
            toast(errorMessage(err), 'error');
        } finally {
            button.disabled = false;
        }
    });

    form.querySelector('[data-restart-service]').addEventListener('click', async (event) => {
        event.currentTarget.disabled = true;
        try {
            await api.restartService();
            running = portsOf(settings().network);
            toast(t('set.restarting'));
            show(settings().network);
        } catch (err) {
            toast(errorMessage(err), 'error');
        } finally {
            event.currentTarget.disabled = false;
        }
    });

    return {
        /** `initial` : réglages lus à l'ouverture, donc ceux du service en cours. */
        fill(s, initial = false) {
            if (!s) return;
            if (initial && running === null) running = portsOf(s.network);
            if (initial) showFirewall();
            f.mode.value = s.network.upnp ? 'upnp' : 'manuel';
            f.torrent_port.value = s.network.torrent_port;
            f.fiche_port.value = s.network.fiche_port;
            f.dht_port.value = s.network.dht_port;
            f.rendezvous_key.value = s.network.rendezvous_key;
            show(s.network);
        },
    };
}

/**
 * Pare-feu de ce PC, en mode manuel : une phrase et, sous Linux, la commande
 * à taper. Windows a le bouton « Autoriser dans le pare-feu » ; sans pare-feu
 * actif, rien à faire.
 */
const FIREWALL_HINTS = {
    ufw: {
        key: 'set.portsFirewallUfw',
        command: (n) => `sudo ufw allow ${n.torrent_port}/tcp && sudo ufw allow ${n.fiche_port}/tcp && sudo ufw allow ${n.dht_port}/udp`,
    },
    firewalld: {
        key: 'set.portsFirewallFirewalld',
        command: (n) => `sudo firewall-cmd --permanent --add-port=${n.torrent_port}/tcp --add-port=${n.fiche_port}/tcp --add-port=${n.dht_port}/udp && sudo firewall-cmd --reload`,
    },
    windows: { key: 'set.portsFirewallWindows' },
    aucun: {},
    inconnu: { key: 'set.portsFirewall' },
};
