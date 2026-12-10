/**
 * Settings › VPN: import of a provider's WireGuard file (tunnel
 * for Veldra Mesh only), or choice of the card of an already running VPN. Without a
 * VPN, a warning reminds that the public IP is visible; with a
 * VPN, the service cuts its traffic as soon as the tunnel drops.
 */
import { api } from './api.js';
import { t } from './i18n.js';
import { el, errorMessage, toast } from './ui.js';

const ON_WINDOWS = /Windows/.test(navigator.userAgent);

export function initVpn() {
    const section = document.getElementById('s-vpn');
    const form = section.querySelector('[data-vpn-form]');
    const select = form.querySelector('[data-vpn-select]');

    async function refresh() {
        let vpn;
        try {
            vpn = await api.vpnStatus();
        } catch (err) {
            toast(errorMessage(err), 'error');
            return;
        }
        const names = vpn.cards.map((c) => c.name);
        const options = [new Option(t('vpn.none'), '')];
        for (const card of vpn.cards) {
            options.push(new Option(card.vpn ? `${card.name} · ${t('vpn.tag')}` : card.name, card.name));
        }
        // Card chosen but absent (VPN cut): kept in the list.
        if (vpn.interface && !names.includes(vpn.interface)) {
            options.push(new Option(`${vpn.interface} · ${t('vpn.missing')}`, vpn.interface));
        }
        select.replaceChildren(...options);
        select.value = vpn.interface;
        section.querySelector('[data-vpn-warning]').hidden = vpn.state !== 'aucun';
        section.querySelector('[data-vpn-on]').hidden = vpn.state !== 'actif';
        section.querySelector('[data-vpn-cut]').hidden = vpn.state !== 'coupe';
        section.querySelector('[data-vpn-on-title]').textContent = t('vpn.onTitle', { name: vpn.interface });
        section.querySelector('[data-vpn-cut-title]').textContent = t('vpn.cutTitle', { name: vpn.interface });
        drawTunnels(vpn);
        drawPort(vpn);
    }

    const list = section.querySelector('[data-vpn-wg-list]');
    const importButton = section.querySelector('[data-vpn-wg-import]');

    function drawTunnels(vpn) {
        importButton.disabled = !vpn.wireguard;
        // Windows: WireGuard for Windows makes the tunnel; when absent, we
        // point to its official page (never installed by Veldra).
        section.querySelector('[data-vpn-wg-missing]').hidden = !vpn.wireguard_missing;
        section.querySelector('[data-vpn-wg-windows]').hidden = !(vpn.wireguard && ON_WINDOWS);
        section.querySelector('[data-vpn-wg-unsupported]').hidden = vpn.wireguard || vpn.wireguard_missing;
        const tunnels = vpn.tunnels ?? [];
        if (!tunnels.length) {
            list.replaceChildren(el('li', { class: 'field__help', text: t('vpn.wgEmpty') }));
            return;
        }
        list.replaceChildren(...tunnels.map((tunnel) => {
            const used = tunnel.interface === vpn.interface;
            const remove = el('button', { class: 'btn btn--ghost btn--sm', type: 'button', text: t('vpn.wgRemove') });
            remove.addEventListener('click', async () => {
                // Two clicks: the first asks for confirmation.
                if (!remove.dataset.armed) {
                    remove.dataset.armed = '1';
                    remove.textContent = t('vpn.wgConfirm');
                    return;
                }
                try {
                    await api.vpnWireguardRemove(tunnel.interface);
                    if (used) await choose('');
                    toast(t('vpn.wgRemoved'));
                    await refresh();
                } catch (err) {
                    toast(errorMessage(err), 'error');
                }
            });
            return el('li', { class: `vpn-wg__item${used ? ' vpn-wg__item--used' : ''}` },
                el('span', { class: 'vpn-wg__name', text: tunnel.interface }),
                el('span', { class: 'vpn-wg__meta', text: `${tunnel.endpoint} · ${t(tunnel.active ? 'vpn.wgActive' : 'vpn.wgIdle')}` }),
                used
                    ? el('span', { class: 'badge', text: t('vpn.wgUsed') })
                    : el('button', { class: 'btn btn--primary btn--sm', type: 'button', text: t('vpn.wgUse'), onclick: () => apply(tunnel.interface) }),
                remove);
        }));
    }

    const portForm = section.querySelector('[data-vpn-port]');
    const portState = portForm.querySelector('[data-vpn-port-state]');

    /** Port opened by the VPN (NAT-PMP): setting and live state. */
    function drawPort(vpn) {
        const pf = vpn.port_forward ?? {};
        portForm.querySelector('[data-vpn-port-toggle]').checked = vpn.port_forward_enabled !== false;
        const gateway = portForm.querySelector('[data-vpn-port-gateway]');
        if (document.activeElement !== gateway) gateway.value = vpn.gateway_setting ?? '';
        const vars = {
            port: pf.port ?? '',
            listening: pf.listening_port ?? '',
            ip: pf.public_ip ?? '',
            gateway: pf.gateway ?? '',
            ago: pf.renewed_secs_ago ?? 0,
            detail: pf.detail ?? '',
        };
        let key = `vpn.port_${pf.state ?? 'sans_vpn'}`;
        if (pf.state === 'actif' && pf.public_ip) key = 'vpn.port_actif_ip';
        portState.textContent = t(key, vars);
        portState.className = 'vpn-port__state'
            + (pf.state === 'actif' ? ' vpn-port__state--ok' : '')
            + (pf.state === 'indisponible' || pf.state === 'a_appliquer' ? ' vpn-port__state--warn' : '');
    }

    portForm.addEventListener('submit', async (event) => {
        event.preventDefault();
        const button = portForm.querySelector('[data-vpn-port-save]');
        button.disabled = true;
        try {
            const current = await api.settings();
            const saved = await api.saveSettings({
                ...current,
                network: {
                    ...current.network,
                    vpn_port_forward: portForm.querySelector('[data-vpn-port-toggle]').checked,
                    vpn_gateway: portForm.querySelector('[data-vpn-port-gateway]').value.trim(),
                },
            });
            document.dispatchEvent(new CustomEvent('settings:changed', { detail: saved }));
            await api.restartService();
            toast(t('vpn.applied'));
            setTimeout(refresh, 8000);
        } catch (err) {
            toast(errorMessage(err), 'error');
        } finally {
            button.disabled = false;
        }
    });

    // The port state moves on its own (renewal, VPN reconnection):
    // reread every 15 s while the VPN page is displayed.
    setInterval(async () => {
        if (section.offsetParent === null || document.hidden) return;
        try {
            drawPort(await api.vpnStatus());
        } catch {
            // Service restarting: we will retry on the next tick.
        }
    }, 15000);

    /** Saves the chosen card (or tunnel) and restarts the service. */
    async function choose(name) {
        const current = await api.settings();
        const saved = await api.saveSettings({ ...current, network: { ...current.network, vpn_interface: name } });
        document.dispatchEvent(new CustomEvent('settings:changed', { detail: saved }));
        await api.restartService();
    }

    async function apply(name) {
        try {
            await choose(name);
            toast(t('vpn.applied'));
            await refresh();
        } catch (err) {
            toast(errorMessage(err), 'error');
        }
    }

    importButton.addEventListener('click', async () => {
        importButton.disabled = true;
        try {
            const path = await api.pickFile();
            if (!path) return;
            const tunnel = await api.vpnWireguardImport(path);
            await choose(tunnel.interface);
            toast(t('vpn.wgImported', { name: tunnel.interface }));
            await refresh();
        } catch (err) {
            toast(errorMessage(err), 'error');
        } finally {
            importButton.disabled = false;
        }
    });

    section.querySelector('[data-vpn-wg-download]').addEventListener('click', async () => {
        try {
            await api.openWireguardDownload();
        } catch (err) {
            toast(errorMessage(err), 'error');
        }
    });

    form.addEventListener('submit', async (event) => {
        event.preventDefault();
        const button = form.querySelector('[data-vpn-save]');
        button.disabled = true;
        try {
            await choose(select.value);
            toast(t('vpn.applied'));
            await refresh();
        } catch (err) {
            toast(errorMessage(err), 'error');
        } finally {
            button.disabled = false;
        }
    });
    form.querySelector('[data-vpn-refresh]').addEventListener('click', refresh);
    document.addEventListener('settings:shown', (event) => { if (event.detail === 's-vpn') refresh(); });
}
