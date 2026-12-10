/**
 * Settings › Server: relay Torznab. Everything needed to plug
 * Prowlarr (or Sonarr, Radarr…) into the server's catalogue, which stays
 * on when this PC is off: address, path, key, and three ways of
 * reach the relay without ever opening it to the Internet.
 *
 *  - Prowlarr on the server itself: 127.0.0.1, nothing to open.
 *  - Prowlarr elsewhere, on the local network, Tailscale or Docker: the relay
 *    accepts port 47811 from private addresses only (Torznab
 *    only, with the key). The address offered first is the one the
 *    app uses to reach the server: in Docker, the addresses seen by the
 *    relay are those of the container, unreachable from the network.
 *  - Prowlarr elsewhere, through an SSH tunnel: nothing to open on the server.
 */
import { api } from '../api.js';
import { t } from '../i18n.js';
import { el, errorMessage, icon, setLoading, toast } from '../ui.js';

/** Local port of the SSH tunnel: not 47811, already taken by the Veldra of this PC. */
const TUNNEL_PORT = 47821;
const WAYS = ['serveur', 'prive', 'tunnel'];

async function copy(text) {
    try {
        await navigator.clipboard.writeText(text);
        toast(t('tz.copied'));
    } catch {
        toast(t('tz.copyFailed'), 'error');
    }
}

function copyButton(get) {
    return el('button', { class: 'btn btn--ghost btn--sm', type: 'button', title: t('tz.copy'), onclick: () => copy(get()) },
        icon('copy', 'icon--sm'), el('span', { text: t('tz.copy') }));
}

/** "Label, value + buttons" field (value on the full width). */
function row(label, value, ...extra) {
    return [el('div', { class: 'srv-tz__field' },
        el('span', { class: 'field__label', text: label }),
        el('div', { class: 'srv-tz__value' }, value, ...extra))];
}

export function relayTorznab() {
    let state = null;
    let server = null;
    let way = 'prive';
    let shown = false;

    const intro = el('p', { class: 'section__text', text: t('srvtz.text') });
    const notice = el('p', { class: 'alert alert--info', hidden: true });
    const choices = el('div', { class: 'segmented srv-tz__ways', role: 'radiogroup', 'aria-label': t('srvtz.where') },
        ...WAYS.map((w) => el('label', {},
            el('input', { type: 'radio', name: 'srv-tz-way', value: w, checked: w === way, onchange: () => { way = w; draw(); } }),
            el('span', {}, t(`srvtz.way.${w}`), w === 'prive' ? el('em', { class: 'srv-tz__tag', text: t('srvtz.recommended') }) : ''))));
    const wayHelp = el('p', { class: 'field__help' });
    const details = el('div', { class: 'srv-tz__fields' });
    const extra = el('div', { class: 'srv-tz__extra' });
    const lan = el('input', { type: 'checkbox' });
    const lanRow = el('label', { class: 'setting switch' },
        el('span', { class: 'setting__label', text: t('srvtz.lan') }),
        el('span', { class: 'setting__help', text: t('srvtz.lanHelp') }),
        el('span', { class: 'setting__control' }, lan));
    const renew = el('button', { class: 'btn btn--ghost btn--sm', type: 'button' }, icon('key', 'icon--sm'), el('span', { text: t('tz.renew') }));
    const reload = el('button', { class: 'btn btn--ghost btn--sm', type: 'button' }, icon('refresh', 'icon--sm'), el('span', { text: t('srv.refresh') }));
    const steps = el('ol', { class: 'steps' });
    const safety = el('div', { class: 'alert alert--info srv-tz__safety' },
        el('p', { class: 'srv-tz__safety-title' }, icon('shield', 'icon--sm'), el('strong', { text: t('srvtz.safeTitle') })),
        el('p', { text: t('srvtz.safe') }));
    const body = el('div', { class: 'srv-tz__body' },
        el('p', { class: 'field__label', text: t('srvtz.where') }), choices, wayHelp,
        lanRow, extra, details,
        el('div', { class: 'row' }, renew, reload),
        el('h4', { class: 'srv-subtitle', text: t('srvtz.howTitle') }), steps, safety);
    const root = el('div', { class: 'section__group srv-tz', hidden: true },
        el('h3', { class: 'section__group-title' }, t('srvtz.title')),
        intro, notice, body);

    const key = () => state?.key ?? '';
    const lanUrls = () => {
        const urls = state?.lan_urls ?? [];
        const tailscale = urls.filter((u) => /\/\/100\./.test(u));
        const host = server?.host && !/^(localhost|127\.)/.test(server.host)
            ? [`http://${server.host.includes(':') ? `[${server.host}]` : server.host}:${state?.lan_port ?? 47811}/torznab`]
            : [];
        const rest = [...tailscale, ...urls.filter((u) => !tailscale.includes(u))];
        return [...host, ...rest.filter((u) => !host.includes(u))];
    };
    const tunnelCommand = () => {
        const port = server?.port && server.port !== 22 ? ` -p ${server.port}` : '';
        return `ssh -N -L ${TUNNEL_PORT}:127.0.0.1:${state?.local_port ?? 47811}${port} ${server?.username ?? 'utilisateur'}@${server?.host ?? 'serveur'}`;
    };
    const url = () => {
        if (way === 'serveur') return state.url;
        if (way === 'tunnel') return `http://127.0.0.1:${TUNNEL_PORT}/torznab`;
        return lanUrls()[0] ?? '';
    };

    function keyValue() {
        const code = el('code', { class: 'code break srv-tz__code', text: '•'.repeat(32) });
        const toggle = el('button', { class: 'btn btn--ghost btn--sm', type: 'button', text: t('srvtz.show') });
        toggle.addEventListener('click', () => {
            const hidden = code.textContent !== key();
            code.textContent = hidden ? key() : '•'.repeat(32);
            toggle.textContent = t(hidden ? 'srvtz.hide' : 'srvtz.show');
        });
        return row(t('tz.key'), code, toggle, copyButton(key));
    }

    function draw() {
        if (!state) return;
        const isPrivate = way === 'prive';
        wayHelp.textContent = t(`srvtz.help.${way}`);
        lanRow.hidden = !isPrivate;
        lan.checked = state.lan;
        const urls = lanUrls();
        const blocks = [];
        if (isPrivate && state.lan_error) blocks.push(el('p', { class: 'field__error', text: state.lan_error }));
        if (isPrivate && !urls.some((u) => /\/\/100\./.test(u))) {
            blocks.push(el('p', { class: 'alert alert--info', text: t('srvtz.noTailscale') }));
        }
        if (way === 'tunnel') {
            blocks.push(el('p', { class: 'field__label', text: t('srvtz.tunnelCmd') }),
                el('div', { class: 'srv-tz__value' }, el('code', { class: 'code break srv-tz__code srv-tz__cmd', text: tunnelCommand() }), copyButton(tunnelCommand)),
                el('p', { class: 'field__help', text: t('srvtz.tunnelHelp', { port: TUNNEL_PORT }) }));
        }
        extra.replaceChildren(...blocks);
        const address = url();
        const closed = isPrivate && !state.lan_open;
        details.hidden = closed || !address;
        renew.hidden = false;
        if (!details.hidden) {
            const others = isPrivate ? urls.slice(1) : [];
            details.replaceChildren(
                ...row(t('tz.url'), el('code', { class: 'code break srv-tz__code', text: address }), copyButton(() => address)),
                ...(others.length ? row(t('srvtz.otherUrls'), el('span', { class: 'srv-tz__list' }, ...others.map((u) => el('code', { class: 'code srv-tz__code', text: u })))) : []),
                ...row(t('tz.path'), el('code', { class: 'code srv-tz__code', text: state.api_path ?? '/api' })),
                ...keyValue());
        }
        steps.replaceChildren(
            el('li', { text: t('tz.how1') }),
            el('li', { text: t('srvtz.how2') }),
            el('li', { text: t('tz.how3') }),
            el('li', { text: t('tz.how4') }));
    }

    /** `relay`: relay state (or null), `config`: saved server. */
    function show(relay, config) {
        server = config;
        root.hidden = !relay?.installed;
        if (root.hidden) return;
        const active = relay.service === 'active';
        const next = relay.torznab ?? null;
        notice.hidden = active && next;
        notice.textContent = !active ? t('srvtz.stopped') : next ? '' : t('srvtz.old');
        body.hidden = !next;
        if (next) {
            if (!state && !shown) way = next.lan_open ? 'prive' : way;
            state = next;
            shown = true;
            draw();
        }
    }

    async function act(button, call, done) {
        setLoading(button, true);
        try {
            state = await call();
            draw();
            if (done) toast(done);
            return true;
        } catch (err) {
            toast(errorMessage(err), 'error');
            return false;
        } finally {
            setLoading(button, false);
        }
    }

    renew.addEventListener('click', () => act(renew, () => api.serverTorznab('cle'), t('tz.renewed')));
    reload.addEventListener('click', () => act(reload, () => api.serverTorznab('etat')));
    lan.addEventListener('change', async () => {
        const wanted = lan.checked;
        const ok = await act(lan, () => api.serverTorznab(wanted ? 'lan-oui' : 'lan-non'), t(wanted ? 'srvtz.lanOn' : 'srvtz.lanOff'));
        if (!ok) lan.checked = !wanted;
    });

    return { root, show };
}
