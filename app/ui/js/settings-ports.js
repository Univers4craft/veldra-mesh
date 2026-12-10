/** Settings > Network: opening the ports. */
import { api } from './api.js';
import { t } from './i18n.js';
import { errorMessage, toast } from './ui.js';
import { PORT_MAX, PORT_MIN, parsePort } from './port-field.js';

/**
 * Opening the ports: automatic (UPnP) or manual. A port
 * change only applies when the service restarts, offered right away.
 */
export function bindPorts(form, save, settings) {
    const f = form.elements;
    let running = null; // ports (and network word) of the running service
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
     * Ports read from the fields, or null (faulty field flagged) if one is
     * invalid. `tidy` rewrites the cleaned field; not while typing:
     * changing the value by script would prevent the "change" event.
     */
    const readPorts = (tidy) => {
        const ports = {};
        let bad = null;
        for (const name of PORT_FIELDS) {
            const port = parsePort(f[name].value);
            f[name].setAttribute('aria-invalid', String(port === null));
            if (port === null) bad ??= f[name];
            else if (tidy) f[name].value = String(port); // "47 813⏎" pasted becomes "47813"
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
        // Empty or invalid port: nothing is sent until it is fixed.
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

    // Firewall detected on this PC: "ufw", "firewalld", "windows",
    // "none", or null while unknown.
    let firewallKind = null;

    /** Instruction for this PC's firewall, depending on the system: never a ufw command on Windows. */
    const showFirewallHint = (n) => {
        const text = form.querySelector('[data-ports-firewall]');
        const command = form.querySelector('[data-ports-command]');
        const hint = FIREWALL_HINTS[firewallKind] ?? FIREWALL_HINTS.inconnu;
        text.hidden = !hint.key;
        if (hint.key) {
            text.dataset.i18n = hint.key; // kept if the language changes
            text.textContent = t(hint.key);
        }
        command.hidden = !hint.command;
        command.textContent = hint.command ? hint.command(n) : '';
    };

    const firewall = form.querySelector('[data-firewall]');
    const showFirewall = async () => {
        try {
            const state = await api.firewallState();
            // Server web page: no "this PC" firewall to configure.
            firewallKind = state.kind ?? null;
            firewall.hidden = !state.kind || state.kind === 'aucun';
            if (state.kind) form.querySelector('[data-firewall-text]').textContent = t(`set.firewallKind.${state.kind}`);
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
        /** `initial`: settings read on opening, so those of the running service. */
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
 * This PC's firewall, in manual mode: a sentence and, on Linux, the command
 * to type. Windows has the "Allow in the firewall" button; without an active
 * firewall, nothing to do.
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
