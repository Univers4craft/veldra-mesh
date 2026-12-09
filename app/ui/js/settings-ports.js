/** Réglages > Réseau : ouverture des ports. */
import { api } from './api.js';
import { t } from './i18n.js';
import { errorMessage, toast } from './ui.js';
import { PORT_MAX, PORT_MIN, parsePort } from './port-field.js';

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

    const PORT_FIELDS = ['torrent_port', 'fiche_port', 'dht_port'];
    const error = form.querySelector('[data-ports-error]');
    /**
     * Ports lus dans les champs, ou null (champ fautif signalé) si l'un est
     * invalide. `tidy` réécrit le champ nettoyé ; pas pendant la frappe :
     * changer la valeur par script empêcherait l'événement « change ».
     */
    const readPorts = (tidy) => {
        const ports = {};
        let bad = null;
        for (const name of PORT_FIELDS) {
            const port = parsePort(f[name].value);
            f[name].setAttribute('aria-invalid', String(port === null));
            if (port === null) bad ??= f[name];
            else if (tidy) f[name].value = String(port); // « 47 813⏎ » collé devient « 47813 »
            ports[name] = port;
        }
        error.hidden = !bad;
        error.textContent = bad ? t('set.portInvalid', { min: PORT_MIN, max: PORT_MAX }) : '';
        return bad ? null : ports;
    };
    for (const name of PORT_FIELDS) {
        f[name].addEventListener('input', () => {
            if (!error.hidden) readPorts(false);
        });
    }

    form.addEventListener('change', async () => {
        // Port vide ou invalide : rien n'est envoyé tant qu'il n'est pas corrigé.
        const ports = readPorts(true);
        if (!ports) return;
        await save({
            network: {
                ...settings().network,
                upnp: f.mode.value === 'upnp',
                ...ports,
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
            // Type inconnu (page web du serveur, vieux service) : rien à proposer.
            const known = ['ufw', 'firewalld', 'windows'].includes(state?.kind);
            firewallKind = known || state?.kind === 'aucun' ? state.kind : null;
            firewall.hidden = !known;
            form.querySelector('[data-firewall-text]').textContent = known ? t(`set.firewallKind.${state.kind}`) : '';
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
            for (const name of PORT_FIELDS) f[name].removeAttribute('aria-invalid');
            error.hidden = true;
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
