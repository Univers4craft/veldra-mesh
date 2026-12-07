/**
 * Réglages › Serveur : marche à suivre pour lancer le relais en conteneur
 * Docker, avant de s'y connecter (connexion directe, port 47820).
 *
 *  - « docker » : n'importe quelle machine avec Docker et docker compose.
 *  - « nas » : Synology (Container Manager) ou QNAP (Container Station).
 *
 * Le fichier docker-compose.yml est écrit ici à partir de trois réponses
 * (PUID, PGID, dossiers à partager), prêt à copier. Rien n'est envoyé au
 * service : tout reste dans la page.
 */
import { t } from '../i18n.js';
import { el, icon, toast } from '../ui.js';

const IMAGE = 'ghcr.io/veldra-opensource/veldra-mesh:latest';
const PORTS = ['47812:47812/tcp', '47812:47812/udp', '47813:47813/tcp', '47814:47814/udp', '47817:47817/udp', '47820:47820/tcp'];

/** Dossier du projet sur chaque NAS, et exemple de dossier à partager. */
const PLACES = {
    docker: { base: '.', example: '/srv/films' },
    synology: { base: '/volume1/docker/veldra-mesh', example: '/volume1/video' },
    qnap: { base: '/share/Container/veldra-mesh', example: '/share/Multimedia/Films' },
};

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

/** Bloc de code avec son bouton Copier. */
function codeBlock(text) {
    const code = el('code', { text });
    return {
        root: el('div', { class: 'srv-dk__code' }, el('pre', {}, code), copyButton(() => code.textContent)),
        set: (value) => { code.textContent = value; },
    };
}

/** Texte avec **gras** et `code` en ligne. */
function inline(text) {
    return String(text).split(/(\*\*[^*]+\*\*|`[^`]+`)/g).filter(Boolean).map((part) => {
        if (part.startsWith('**') && part.endsWith('**')) return el('strong', { text: part.slice(2, -2) });
        if (part.startsWith('`') && part.endsWith('`')) return el('code', { class: 'code', text: part.slice(1, -1) });
        return document.createTextNode(part);
    });
}

/** Nom affiché d'un dossier partagé : la fin de son chemin, sans caractère gênant. */
export function shareName(path, taken) {
    const last = path.replace(/[\\/]+$/, '').split(/[\\/]/).pop() || 'Partage';
    const base = last.replace(/[^\p{L}\p{N} ._-]/gu, '').trim() || 'Partage';
    let name = base;
    for (let i = 2; taken.has(name); i += 1) name = `${base} ${i}`;
    taken.add(name);
    return name;
}

/** Le fichier docker-compose.yml, et la commande docker run équivalente. */
export function composeFile({ base, puid, pgid, folders }) {
    const taken = new Set();
    const shares = folders.map((path) => ({ path, name: shareName(path, taken) }));
    const quote = (s) => (/[\s#"']/.test(s) ? `"${s.replace(/"/g, '\\"')}"` : s);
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
        '    volumes:',
        `      - ${dir}/donnees:/donnees`,
        `      - ${dir}/telechargements:/telechargements`,
        ...shares.map((s) => `      - ${quote(`${s.path}:/partages/${s.name}:ro`)}`),
        '    ports:',
        ...PORTS.map((p) => `      - "${p}"${p.startsWith('47820') ? `   # ${t('srvdk.never')}` : ''}`),
    ];
    const vol = (v) => `-v ${/\s/.test(v) ? `"${v}"` : v}`;
    const run = [
        'docker run -d --name veldra-mesh --restart unless-stopped',
        `  -e PUID=${puid} -e PGID=${pgid}`,
        `  ${vol(`${base === '.' ? '$PWD' : base}/donnees:/donnees`)} ${vol(`${base === '.' ? '$PWD' : base}/telechargements:/telechargements`)}`,
        ...shares.map((s) => `  ${vol(`${s.path}:/partages/${s.name}:ro`)}`),
        `  ${PORTS.slice(0, 3).map((p) => `-p ${p}`).join(' ')}`,
        `  ${PORTS.slice(3).map((p) => `-p ${p}`).join(' ')}`,
        `  ${IMAGE}`,
    ];
    return { compose: `${lines.join('\n')}\n`, run: run.join(' \\\n') };
}

/** Panneau « Docker » ou « NAS » : étapes, fichier prêt à copier. */
export function dockerGuide(kind) {
    const nas = kind === 'nas';
    let place = nas ? 'synology' : 'docker';

    const puid = el('input', { class: 'input', type: 'number', min: '0', inputmode: 'numeric', value: '1000' });
    const pgid = el('input', { class: 'input', type: 'number', min: '0', inputmode: 'numeric', value: '1000' });
    const folders = el('textarea', { class: 'input srv-dk__folders', rows: '3', spellcheck: 'false' });
    const compose = codeBlock('');
    const run = codeBlock('');
    const steps = el('ol', { class: 'steps srv-dk__steps' });

    const field = (label, input, help) => el('label', { class: 'field' },
        el('span', { class: 'field__label', text: label }), input,
        help && el('span', { class: 'field__help', text: help }));

    const choices = nas ? el('div', { class: 'segmented srv-dk__nas', role: 'radiogroup', 'aria-label': t('srvdk.nasWhich') },
        ...['synology', 'qnap'].map((p) => el('label', {},
            el('input', { type: 'radio', name: 'srv-dk-nas', value: p, checked: p === place, onchange: () => { place = p; draw(); } }),
            el('span', { text: t(p === 'synology' ? 'srvdk.synology' : 'srvdk.qnap') })))) : null;

    const root = el('div', { class: 'srv-dk' },
        el('p', { class: 'section__text', text: t(nas ? 'srvdk.nasText' : 'srvdk.dockerText') }),
        choices,
        el('h4', { class: 'srv-subtitle', text: t('srvdk.fileTitle') }),
        el('div', { class: 'form form--inline' },
            field(t('srvdk.puid'), puid), field(t('srvdk.pgid'), pgid),
            el('div', { class: 'form__wide' }, field(t('srvdk.folders'), folders, t('srvdk.foldersHelp')))),
        compose.root,
        nas ? null : el('details', { class: 'srv-dk__run' },
            el('summary', { text: t('srvdk.runTitle') }), run.root),
        el('h4', { class: 'srv-subtitle', text: t('srvdk.stepsTitle') }),
        steps,
        el('p', { class: 'alert alert--warning srv-dk__ports' }, icon('alert', 'icon--sm'), el('span', { text: t('srvdk.ports') })));

    const command = (text) => el('div', { class: 'srv-dk__cmd' }, el('code', { class: 'code', text }), copyButton(() => text));

    function draw() {
        const { base, example } = PLACES[place];
        folders.placeholder = `${example}\n…`;
        const list = folders.value.split('\n').map((s) => s.trim()).filter(Boolean);
        const files = composeFile({ base, puid: puid.value || '1000', pgid: pgid.value || '1000', folders: list });
        compose.set(files.compose);
        run.set(files.run);
        const items = place === 'docker'
            ? [
                [t('srvdk.d1')],
                [t('srvdk.d2'), command('docker compose up -d')],
                [t('srvdk.d3'), command('docker compose exec veldra-mesh veldrad jeton')],
                [t('srvdk.connect')],
            ]
            : place === 'synology'
                ? [[t('srvdk.s1')], [t('srvdk.s2')], [t('srvdk.s3')], [t('srvdk.s4')], [t('srvdk.s5')], [t('srvdk.connect')]]
                : [[t('srvdk.q1')], [t('srvdk.q2')], [t('srvdk.q3')], [t('srvdk.q4')], [t('srvdk.q5')], [t('srvdk.connect')]];
        steps.replaceChildren(...items.map(([text, extra]) => el('li', {}, el('span', {}, inline(text)), extra)));
    }

    for (const input of [puid, pgid, folders]) input.addEventListener('input', draw);
    draw();
    return { root };
}
