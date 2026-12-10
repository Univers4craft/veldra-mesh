/**
 * Settings › Server › Sharing › Ports: a button opens the relay's ports
 * in the server firewall (ufw or firewalld), over SSH. The ports for
 * everyone: listings (TCP and UDP, with Iroh's), torrents, DHT, and the web
 * page if it is public. For the local network and Tailscale only:
 * the web page in "network" access, and Torznab if it accepts the private network.
 * A NAS or a Docker machine is configured on the machine itself.
 */
import { api } from '../api.js';
import { t } from '../i18n.js';
import { el, errorMessage, icon, setLoading, toast } from '../ui.js';

/** Ports to open based on the relay state. */
export function firewallPorts(state) {
    const c = state?.config ?? {};
    const tcp = [c.fiche_port, c.torrent_port].filter(Boolean);
    const udp = [c.fiche_port, c.fiche_port && c.fiche_port + 5, c.dht_port].filter(Boolean);
    const local = [];
    if (state?.page_web) (state.page_web_acces === 'public' ? tcp : state.page_web_acces === 'reseau' ? local : []).push(state.page_web);
    if (state?.torznab?.lan_open && state.torznab.lan_port) local.push(state.torznab.lan_port);
    return { tcp, udp, tcp_local: local };
}

export function relayFirewall() {
    const button = el('button', { class: 'btn btn--primary btn--sm', type: 'button' },
        icon('shield', 'icon--sm'), el('span', { text: t('srv.fw.open') }));
    const list = el('p', { class: 'field__help mono' });
    const result = el('p', { class: 'field__help', hidden: true });
    const sshBox = el('div', { class: 'srv-fw__body' },
        el('p', { class: 'field__help', text: t('srv.fw.help') }), list, el('div', { class: 'row' }, button), result);
    const nasHelp = el('p', { class: 'field__help', text: t('srv.fw.nas') });
    const root = el('div', { class: 'srv-fw' },
        el('p', { class: 'srv-fw__title' }, icon('shield', 'icon--sm'), el('strong', { text: t('srv.fw.title') })),
        sshBox, nasHelp);
    let ports = null;

    button.addEventListener('click', async () => {
        setLoading(button, true);
        try {
            const r = await api.serverFirewall(ports);
            const done = r.tool === 'ufw' || r.tool === 'firewalld';
            result.hidden = false;
            result.textContent = done
                ? t('srv.fw.done', { tool: r.tool, list: (r.opened ?? []).join(', ') })
                : t(r.tool === 'droits' ? 'srv.fw.rights' : 'srv.fw.none');
            toast(result.textContent, done ? undefined : 'error');
        } catch (err) {
            toast(errorMessage(err), 'error');
        } finally {
            setLoading(button, false);
        }
    });

    /** `c`: controlled connection; `state`: relay state. */
    function show(c, state) {
        const ssh = c?.kind === 'ssh';
        sshBox.hidden = !ssh;
        nasHelp.hidden = ssh;
        ports = firewallPorts(state);
        const fmt = (v, p) => v.map((n) => `${n}/${p}`);
        list.textContent = [...fmt(ports.tcp, 'tcp'), ...fmt([...new Set(ports.udp)], 'udp'),
            ...ports.tcp_local.map((n) => t('srv.fw.localPort', { port: `${n}/tcp` }))].join(', ');
    }

    return { root, show };
}
