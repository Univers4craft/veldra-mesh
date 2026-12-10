/**
 * Settings › Server: installing the relay as a Docker container, before
 * connecting to it (direct connection, port 47820).
 *
 *  - "docker": any machine with Docker and docker compose.
 *  - "nas": Synology, QNAP, Unraid, Portainer or TrueNAS SCALE.
 *
 * The installation file (docker-compose.yml, or XML template for Unraid)
 * is written here from three answers (PUID, PGID, folders). It already
 * carries the direct connection token, prepared by the app
 * (`VELDRA_JETON`): once the container is started, the app finds it
 * on its own on the local network and connects to it, without copying anything.
 * The token is hidden on screen; it is in the copied or saved file.
 */
import { api } from '../api.js';
import { t } from '../i18n.js';
import { el, errorMessage, icon, setLoading, toast } from '../ui.js';

const IMAGE = 'ghcr.io/veldra-opensource/veldra-mesh:latest';
const PORTS = ['47812:47812/tcp', '47812:47812/udp', '47813:47813/tcp', '47814:47814/udp', '47817:47817/udp', '47820:47820/tcp', '47821:47821/tcp', '47811:47811/tcp'];

/** Project folder on each NAS, and example of a folder to share. */
const PLACES = {
    docker: { base: '.', example: '/srv/films' },
    synology: { base: '/volume1/docker/veldra-mesh', example: '/volume1/video' },
    qnap: { base: '/share/Container/veldra-mesh', example: '/share/Multimedia/Films' },
    unraid: { base: '/mnt/user/appdata/veldra-mesh', example: '/mnt/user/Films' },
    portainer: { base: '/srv/veldra-mesh', example: '/srv/films' },
    truenas: { base: '/mnt/tank/apps/veldra-mesh', example: '/mnt/tank/films' },
};
const NAS = ['synology', 'qnap', 'unraid', 'portainer', 'truenas'];
/** Token displayed on screen in place of the real one. */
const HIDDEN = '••••••••••••••••';

async function copy(text) {
    try {
        await navigator.clipboard.writeText(text);
        toast(t('srvdk.copied'));
    } catch {
        toast(t('srvdk.copyFailed'), 'error');
    }
}

function copyButton(get) {
    return el('button', { class: 'btn btn--ghost btn--sm', type: 'button', onclick: () => copy(get()) },
        icon('copy', 'icon--sm'), el('span', { text: t('srvdk.copy') }));
}

/** Code block with its Copy button. */
function codeBlock(text) {
    const code = el('code', { text });
    let real = text;
    return {
        root: el('div', { class: 'srv-dk__code' }, el('pre', {}, code), copyButton(() => real)),
        /** `value`: the real text (copied); `shown`: the displayed one, token hidden. */
        set: (value, shown = value) => { real = value; code.textContent = shown; },
    };
}

/** Text with **bold** and inline `code`. */
function inline(text) {
    return String(text).split(/(\*\*[^*]+\*\*|`[^`]+`)/g).filter(Boolean).map((part) => {
        if (part.startsWith('**') && part.endsWith('**')) return el('strong', { text: part.slice(2, -2) });
        if (part.startsWith('`') && part.endsWith('`')) return el('code', { class: 'code', text: part.slice(1, -1) });
        return document.createTextNode(part);
    });
}

/** Displayed name of a shared folder: the end of its path, without troublesome characters. */
export function shareName(path, taken) {
    const last = path.replace(/[\\/]+$/, '').split(/[\\/]/).pop() || 'Partage';
    const base = last.replace(/[^\p{L}\p{N} ._-]/gu, '').trim() || 'Partage';
    let name = base;
    for (let i = 2; taken.has(name); i += 1) name = `${base} ${i}`;
    taken.add(name);
    return name;
}

/** The docker-compose.yml file, and the equivalent docker run command. */
export function composeFile({ base, puid, pgid, folders, token }) {
    const taken = new Set();
    const shares = folders.map((path) => ({ path, name: shareName(path, taken) }));
    const quote = (s) => (/[\s#"'\\]/.test(s) ? `"${s.replace(/[\\"]/g, (c) => `\\${c}`)}"` : s);
    const dir = base === '.' ? '.' : base;
    const lines = [
        'services:',
        '  veldra-mesh:',
        `    image: ${IMAGE}`,
        '    container_name: veldra-mesh',
        '    restart: unless-stopped',
        '    environment:',
        `      PUID: "${puid}"`,
        `      PGID: "${pgid}"`,
        ...(token ? [`      VELDRA_JETON: "${token}"   # ${t('srvdk.tokenNote')}`] : []),
        '    volumes:',
        `      - ${dir}/donnees:/donnees`,
        `      - ${dir}/telechargements:/telechargements`,
        ...shares.map((s) => `      - ${quote(`${s.path}:/partages/${s.name}:ro`)}`),
        '    ports:',
        ...PORTS.map((p) => `      - "${p}"${p.startsWith('4782') || p.startsWith('47811') ? `   # ${t('srvdk.never')}` : ''}`),
    ];
    const vol = (v) => `-v ${/\s/.test(v) ? `"${v}"` : v}`;
    const run = [
        'docker run -d --name veldra-mesh --restart unless-stopped',
        `  -e PUID=${puid} -e PGID=${pgid}${token ? ` -e VELDRA_JETON=${token}` : ''}`,
        `  ${vol(`${base === '.' ? '$PWD' : base}/donnees:/donnees`)} ${vol(`${base === '.' ? '$PWD' : base}/telechargements:/telechargements`)}`,
        ...shares.map((s) => `  ${vol(`${s.path}:/partages/${s.name}:ro`)}`),
        `  ${PORTS.slice(0, 3).map((p) => `-p ${p}`).join(' ')}`,
        `  ${PORTS.slice(3).map((p) => `-p ${p}`).join(' ')}`,
        `  ${IMAGE}`,
    ];
    return { compose: `${lines.join('\n')}\n`, run: run.join(' \\\n') };
}

const xml = (v) => String(v).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');

/** Unraid template (Docker › Add Container › Template). */
export function unraidTemplate({ base, puid, pgid, folders, token }) {
    const taken = new Set();
    const shares = folders.map((path) => ({ path, name: shareName(path, taken) }));
    const port = (p) => {
        const [num, proto] = p.split('/');
        const [host] = num.split(':');
        return `  <Config Name="Port ${host}/${proto}" Target="${host}" Default="${host}" Mode="${proto}" Type="Port" Display="always" Required="true" Mask="false">${host}</Config>`;
    };
    const path = (name, host, target, mode) => `  <Config Name="${xml(name)}" Target="${xml(target)}" Default="${xml(host)}" Mode="${mode}" Type="Path" Display="always" Required="true" Mask="false">${xml(host)}</Config>`;
    const variable = (name, value, mask = false) => `  <Config Name="${name}" Target="${name}" Default="${xml(value)}" Mode="" Type="Variable" Display="${mask ? 'advanced' : 'always'}" Required="true" Mask="${mask}">${xml(value)}</Config>`;
    return [
        '<?xml version="1.0"?>',
        '<Container version="2">',
        '  <Name>veldra-mesh</Name>',
        `  <Repository>${IMAGE}</Repository>`,
        '  <Network>bridge</Network>',
        '  <Shell>sh</Shell>',
        '  <Overview>Veldra Mesh relay (peer-to-peer, open source).</Overview>',
        '  <Project>https://github.com/veldra-opensource/veldra-mesh</Project>',
        path('Données', `${base}/donnees`, '/donnees', 'rw'),
        path('Téléchargements', `${base}/telechargements`, '/telechargements', 'rw'),
        ...shares.map((sh) => path(`Partage ${sh.name}`, sh.path, `/partages/${sh.name}`, 'ro')),
        ...PORTS.map(port),
        variable('PUID', puid),
        variable('PGID', pgid),
        ...(token ? [variable('VELDRA_JETON', token, true)] : []),
        '</Container>',
        '',
    ].join('\n');
}

/** "Docker" or "NAS" panel: file ready, steps, server found. */
export function dockerGuide(kind, { onAdopted } = {}) {
    const nas = kind === 'nas';
    let place = nas ? 'synology' : 'docker';
    let token = '';

    const puid = el('input', { class: 'input', type: 'number', min: '0', inputmode: 'numeric', value: '1000' });
    const pgid = el('input', { class: 'input', type: 'number', min: '0', inputmode: 'numeric', value: '1000' });
    const folders = el('textarea', { class: 'input srv-dk__folders', rows: '3', spellcheck: 'false' });
    const file = codeBlock('');
    const run = codeBlock('');
    const steps = el('ol', { class: 'steps srv-dk__steps' });
    const fileTitle = el('span');
    const readyName = el('strong');
    const readyText = el('span', { class: 'srv-dk__ready-text' });
    const saveFile = el('button', { class: 'btn btn--primary btn--sm', type: 'button' },
        icon('download', 'icon--sm'), el('span', { text: t('srvdk.saveFile') }));
    const ready = el('div', { class: 'srv-dk__ready' }, icon('package', 'srv-dk__ready-icon'),
        el('div', {}, readyName, readyText), saveFile);

    const field = (label, input, help) => el('label', { class: 'field' },
        el('span', { class: 'field__label', text: label }), input,
        help && el('span', { class: 'field__help', text: help }));

    const choices = nas ? el('div', { class: 'segmented srv-dk__nas', role: 'radiogroup', 'aria-label': t('srvdk.nasWhich') },
        ...NAS.map((p) => el('label', {},
            el('input', { type: 'radio', name: 'srv-dk-nas', value: p, checked: p === place, onchange: () => { place = p; draw(); } }),
            el('span', { text: t(`srvdk.${p}`) })))) : null;

    // Server found on the local network.
    const foundList = el('div', { class: 'srv-dk__found-list' });
    const searchButton = el('button', { class: 'btn btn--ghost btn--sm', type: 'button' },
        icon('refresh', 'icon--sm'), el('span', { text: t('srvdk.search') }));
    const searchStatus = el('span', { class: 'field__help' });
    const finder = el('div', { class: 'srv-dk__finder' },
        foundList, el('div', { class: 'row' }, searchButton, searchStatus));

    const root = el('div', { class: 'srv-dk' },
        el('p', { class: 'section__text', text: t(nas ? 'srvdk.nasText' : 'srvdk.dockerText') }),
        choices,
        el('div', { class: 'form form--inline' },
            field(t('srvdk.puid'), puid), field(t('srvdk.pgid'), pgid),
            el('div', { class: 'form__wide' }, field(t('srvdk.folders'), folders, t('srvdk.foldersHelp')))),
        ready,
        el('details', { class: 'srv-dk__run' }, el('summary', {}, fileTitle), file.root,
            nas ? null : el('details', { class: 'srv-dk__run' }, el('summary', { text: t('srvdk.runTitle') }), run.root)),
        el('h4', { class: 'srv-subtitle', text: t('srvdk.stepsTitle') }),
        steps,
        finder,
        el('p', { class: 'alert alert--warning srv-dk__ports' }, icon('alert', 'icon--sm'), el('span', { text: t('srvdk.ports') })));

    const command = (text) => el('div', { class: 'srv-dk__cmd' }, el('code', { class: 'code', text }), copyButton(() => text));
    const fileName = () => (place === 'unraid' ? 'my-veldra-mesh.xml' : place === 'docker' ? 'docker-compose.yml' : `veldra-mesh-${place}.yml`);

    function current(withToken) {
        const { base } = PLACES[place];
        const list = folders.value.split('\n').map((v) => v.trim()).filter(Boolean);
        const args = { base, puid: puid.value || '1000', pgid: pgid.value || '1000', folders: list, token: withToken ? token : (token && HIDDEN) };
        return place === 'unraid' ? { file: unraidTemplate(args), run: '' } : (({ compose, run: r }) => ({ file: compose, run: r }))(composeFile(args));
    }

    function draw() {
        folders.placeholder = `${PLACES[place].example}\n…`;
        const real = current(true);
        const shown = current(false);
        file.set(real.file, shown.file);
        run.set(real.run, shown.run);
        fileTitle.textContent = t('srvdk.showFile', { name: fileName() });
        readyName.textContent = t('srvdk.readyTitle');
        const count = folders.value.split('\n').filter((v) => v.trim()).length;
        readyText.textContent = [fileName(), token ? t('srvdk.readyToken') : t('srvdk.noToken'),
            count ? t('srvdk.readyFolders', { n: count }) : null].filter(Boolean).join(' · ');
        const name = fileName();
        const items = {
            docker: [
                [t('srvdk.d1', { name })],
                [t('srvdk.d2'), command('docker compose up -d')],
                [t('srvdk.back')],
            ],
            synology: [[t('srvdk.s1')], [t('srvdk.s2')], [t('srvdk.s3')], [t('srvdk.s4', { name })], [t('srvdk.back')]],
            qnap: [[t('srvdk.q1')], [t('srvdk.q2')], [t('srvdk.q3')], [t('srvdk.q4', { name })], [t('srvdk.back')]],
            unraid: [[t('srvdk.u1')], [t('srvdk.u2', { name })], [t('srvdk.u3')], [t('srvdk.back')]],
            portainer: [[t('srvdk.p1')], [t('srvdk.p2', { name })], [t('srvdk.back')]],
            truenas: [[t('srvdk.t1')], [t('srvdk.t2', { name })], [t('srvdk.back')]],
        }[place];
        steps.replaceChildren(...items.map(([text, extra]) => el('li', {}, el('span', {}, inline(text)), extra)));
    }

    saveFile.addEventListener('click', async () => {
        setLoading(saveFile, true);
        try {
            const path = await api.serverSaveText(fileName(), current(true).file);
            if (path) toast(t('srvdk.saved', { path }));
        } catch (err) {
            toast(errorMessage(err), 'error');
        } finally {
            setLoading(saveFile, false);
        }
    });

    function drawFound(found) {
        foundList.replaceChildren(...found.map((f) => {
            const connect = el('button', { class: 'btn btn--primary btn--sm', type: 'button', text: t('srv.connect'), hidden: !f.ready });
            connect.addEventListener('click', async () => {
                setLoading(connect, true);
                try {
                    await api.serverAdopt(f.host);
                    toast(t('srv.connected', { host: f.host }));
                    stopSearch();
                    onAdopted?.();
                } catch (err) {
                    toast(errorMessage(err), 'error');
                } finally {
                    setLoading(connect, false);
                }
            });
            const facts = [f.host, f.platform, f.version && t('srv.update.server', { v: f.version })].filter(Boolean).join(' · ');
            return el('div', { class: `srv-dk__found${f.ready ? '' : ' srv-dk__found--other'}` },
                el('span', { class: 'srv-dk__dot' }),
                el('div', {}, el('strong', { text: t(f.ready ? 'srvdk.found' : 'srvdk.foundOther') }),
                    el('span', { class: 'srv-dk__found-facts', text: f.ready ? facts : `${facts} · ${t('srvdk.foundOtherHelp')}` })),
                connect);
        }));
    }

    let timer = null;
    let tries = 0;
    async function search(manual) {
        clearTimeout(timer);
        if (manual) tries = 0;
        setLoading(searchButton, true);
        searchStatus.textContent = t('srvdk.searching');
        try {
            const { found } = await api.serverFind();
            drawFound(found);
            searchStatus.textContent = found.some((f) => f.ready) ? '' : t('srvdk.notYet');
        } catch (err) {
            searchStatus.textContent = errorMessage(err);
        } finally {
            setLoading(searchButton, false);
        }
        // Automatic search every 20 s for 10 minutes.
        tries += 1;
        if (!root.hidden && root.isConnected && tries < 30 && !foundList.querySelector('.srv-dk__found:not(.srv-dk__found--other)')) {
            timer = setTimeout(() => search(false), 20_000);
        }
    }
    function stopSearch() { clearTimeout(timer); }
    searchButton.addEventListener('click', () => search(true));

    for (const input of [puid, pgid, folders]) input.addEventListener('input', draw);
    draw();
    api.serverPreparedToken().then((r) => { token = r.token; draw(); }).catch(() => { /* file without a token */ });

    /** Called when the tab is displayed (true) or hidden. */
    function shown(visible) {
        if (visible) search(true);
        else stopSearch();
    }
    return { root, shown };
}
