/**
 * Réglages › Serveur › Partage › Ports : un bouton ouvre les ports du relais
 * dans le pare-feu du serveur (ufw ou firewalld), par SSH. Les ports pour
 * tous : fiches (TCP et UDP, avec celui d'Iroh), torrents, DHT, et la page
 * web si elle est publique. Pour le réseau local et Tailscale seulement :
 * la page web en accès « réseau », et Torznab s'il accepte le réseau privé.
 * Un NAS ou une machine Docker se règle sur la machine elle-même.
 */
import { api } from '../api.js';
import { t } from '../i18n.js';
import { el, errorMessage, icon, setLoading, toast } from '../ui.js';

/** Ports à ouvrir d'après l'état du relais. */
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
            const r = await api.serveurFirewall(ports);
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

    /** `c` : connexion pilotée ; `state` : état du relais. */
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
