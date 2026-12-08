/**
 * Outils torrent du bureau : inspecteur (.torrent ou lien magnet), créateur
 * de torrent, calculatrice de partage et bilan d'envoi. Les noms et trackers
 * viennent de l'extérieur : ils passent par `el()`, jamais par du HTML.
 */
import { api } from '../api.js';
import { toBase64 } from '../attach.js';
import { locale, t } from '../i18n.js';
import { el, errorMessage, formatBytes, formatDuration, toast } from '../ui.js';

const MAX_TORRENT = 4 * 1024 * 1024;

function row(label, value) {
    return el('div', { class: 'tool-row' }, el('span', { class: 'tool-row__label', text: label }), el('span', { class: 'tool-row__value' }, value));
}

function copyButton(text) {
    return el('button', { class: 'btn btn--ghost btn--sm', type: 'button', text: t('tools.copy'), onclick: async () => {
        try {
            await navigator.clipboard.writeText(text);
            toast(t('tools.copied'));
        } catch {
            toast(t('tools.copyFailed'), 'error');
        }
    } });
}

/** Lit un lien magnet sans réseau : empreinte, nom, taille, trackers. */
export function parseMagnet(text) {
    let url;
    try {
        url = new URL(text.trim());
    } catch {
        return null;
    }
    if (url.protocol !== 'magnet:') return null;
    const params = new URLSearchParams(url.search);
    const xt = params.getAll('xt').find((x) => /^urn:btih:/i.test(x));
    if (!xt) return null;
    return {
        hash: xt.slice(9).toLowerCase(),
        name: params.get('dn') ?? '',
        size: Number(params.get('xl')) || null,
        trackers: params.getAll('tr'),
    };
}

export function buildInspector(body) {
    const input = el('textarea', { class: 'input', rows: '3', spellcheck: 'false', placeholder: t('tools.inspect.paste'), 'aria-label': t('tools.inspect.paste') });
    const file = el('input', { type: 'file', accept: '.torrent,application/x-bittorrent', class: 'tool-file', 'aria-label': t('tools.inspect.file') });
    const out = el('div', { class: 'tool-out' });

    function show(info) {
        out.replaceChildren(...[
            row(t('tools.name'), info.name || '—'),
            row(t('tools.hash'), el('code', { class: 'code', text: info.hash })),
            info.size ? row(t('tools.size'), formatBytes(info.size)) : null,
            info.files ? row(t('tools.files'), String(info.files)) : null,
            row(t('tools.trackers'), info.trackers?.length ? el('ul', { class: 'tool-list' }, ...info.trackers.map((tr) => el('li', { text: tr }))) : t('tools.dhtOnly')),
            el('div', { class: 'widget__row' },
                copyButton(info.magnet),
                el('button', { class: 'btn btn--primary btn--sm', type: 'button', text: t('tools.inspect.download'), onclick: async () => {
                    try {
                        await api.torrentAdd(info.magnet);
                        toast(t('home.magnetAdded'));
                    } catch (err) {
                        toast(errorMessage(err), 'error');
                    }
                } })),
            el('p', { class: 'widget__hint', text: t('tools.responsibility') })].filter(Boolean));
    }

    input.addEventListener('input', () => {
        const m = parseMagnet(input.value);
        if (m) show({ ...m, magnet: input.value.trim() });
        else out.replaceChildren(input.value.trim() ? el('p', { class: 'widget__hint', text: t('tools.inspect.bad') }) : '');
    });
    file.addEventListener('change', async () => {
        const f = file.files?.[0];
        if (!f) return;
        if (f.size > MAX_TORRENT) {
            toast(t('attach.torrentTooBig'), 'error');
            return;
        }
        try {
            const info = await api.torrentPreview(toBase64(new Uint8Array(await f.arrayBuffer())));
            const m = parseMagnet(info.magnet) ?? {};
            show({ ...info, trackers: m.trackers ?? [] });
        } catch (err) {
            out.replaceChildren(el('p', { class: 'widget__hint', text: errorMessage(err) }));
        }
    });
    body.append(el('div', { class: 'tool' }, input, el('label', { class: 'btn btn--ghost btn--sm tool-file-label' }, file, t('tools.inspect.file')), out));
    return null;
}

export function buildMaker(body) {
    const path = el('input', { class: 'input', readonly: true, placeholder: t('tools.make.choose'), 'aria-label': t('tools.make.choose') });
    const trackers = el('textarea', { class: 'input', rows: '3', spellcheck: 'false', placeholder: t('tools.make.trackers'), 'aria-label': t('tools.make.trackers') });
    const go = el('button', { class: 'btn btn--primary btn--sm', type: 'button', text: t('tools.make.go'), disabled: true });
    const out = el('div', { class: 'tool-out' });
    let timer = null;

    const choose = (picker) => async () => {
        try {
            const chosen = await picker();
            if (chosen) {
                path.value = chosen;
                go.disabled = false;
            }
        } catch (err) {
            toast(errorMessage(err), 'error');
        }
    };

    function render(s) {
        if (s.running) {
            const pct = s.total_bytes ? Math.round((s.done_bytes / s.total_bytes) * 100) : 0;
            out.replaceChildren(
                el('progress', { class: 'progress', max: '100', value: String(pct) }),
                el('p', { class: 'widget__meta', text: t('tools.make.progress', { done: formatBytes(s.done_bytes), total: formatBytes(s.total_bytes), pct }) }));
            return;
        }
        clearInterval(timer);
        go.disabled = !path.value;
        if (s.error) out.replaceChildren(el('p', { class: 'cal-status__error', text: s.error }));
        else if (s.result) {
            const r = s.result;
            out.replaceChildren(
                el('p', { class: 'tool-ok', text: t('tools.make.done') }),
                row(t('tools.name'), r.name),
                row(t('tools.size'), formatBytes(r.size)),
                row(t('tools.hash'), el('code', { class: 'code', text: r.hash })),
                row(t('tools.make.file'), r.file),
                el('div', { class: 'widget__row' },
                    copyButton(r.magnet),
                    el('button', { class: 'btn btn--ghost btn--sm', type: 'button', text: t('tools.make.open'), onclick: () => api.openFolder(r.folder).catch((err) => toast(errorMessage(err), 'error')) })),
                el('p', { class: 'widget__hint', text: t('tools.make.share') }));
        }
    }

    async function poll() {
        if (!body.isConnected) {
            clearInterval(timer);
            return;
        }
        try {
            render(await api.makerStatus());
        } catch {
            /* nouvel essai au prochain tour */
        }
    }

    go.addEventListener('click', async () => {
        const list = trackers.value.split(/\s+/).filter(Boolean);
        go.disabled = true;
        try {
            render(await api.makerStart(path.value, list));
            clearInterval(timer);
            timer = setInterval(poll, 700);
        } catch (err) {
            go.disabled = false;
            toast(errorMessage(err), 'error');
        }
    });

    body.append(el('div', { class: 'tool' },
        el('div', { class: 'widget__row' },
            el('button', { class: 'btn btn--ghost btn--sm', type: 'button', text: t('tools.make.folder'), onclick: choose(api.pickFolder) }),
            el('button', { class: 'btn btn--ghost btn--sm', type: 'button', text: t('tools.make.fileBtn'), onclick: choose(api.pickFile) })),
        path, trackers,
        el('p', { class: 'widget__hint', text: t('tools.responsibility') }),
        go, out));
    poll();
    timer = setInterval(poll, 2000);
    return null;
}

const UNITS = { Ko: 1024, Mo: 1024 ** 2, Go: 1024 ** 3, To: 1024 ** 4 };

export function buildShareCalc(body) {
    const num = (value, label) => el('input', { class: 'input', type: 'number', min: '0', step: 'any', value, 'aria-label': label });
    const unit = (selected) => el('select', { class: 'input select', 'aria-label': t('tools.unit') }, ...Object.keys(UNITS).map((u) => el('option', { value: u, selected: u === selected, text: u })));

    const size = num('4.5', t('tools.calc.size'));
    const sizeUnit = unit('Go');
    const speed = num('20', t('tools.calc.speed'));
    const speedKind = el('select', { class: 'input select', 'aria-label': t('tools.unit') },
        el('option', { value: 'mbit', text: 'Mbit/s' }), el('option', { value: 'mo', text: 'Mo/s' }));
    const timeOut = el('strong', { class: 'tool-result' });

    const down = num('10', t('tools.calc.down'));
    const downUnit = unit('Go');
    const up = num('4', t('tools.calc.up'));
    const upUnit = unit('Go');
    const ratioOut = el('strong', { class: 'tool-result' });
    const ratioHint = el('p', { class: 'widget__meta' });

    function update() {
        const bytes = Number(size.value) * UNITS[sizeUnit.value];
        const bps = speedKind.value === 'mbit' ? (Number(speed.value) * 1e6) / 8 : Number(speed.value) * UNITS.Mo;
        timeOut.textContent = bytes > 0 && bps > 0 ? formatDuration(Math.ceil(bytes / bps)) : '—';
        const d = Number(down.value) * UNITS[downUnit.value];
        const u = Number(up.value) * UNITS[upUnit.value];
        ratioOut.textContent = d > 0 ? (u / d).toLocaleString(locale(), { maximumFractionDigits: 2 }) : '∞';
        ratioHint.textContent = d > u ? t('tools.calc.toOne', { n: formatBytes(d - u) }) : t('tools.calc.good');
    }

    const root = el('div', { class: 'tool' },
        el('h3', { class: 'tool-title', text: t('tools.calc.timeTitle') }),
        el('div', { class: 'tool-grid' }, size, sizeUnit, speed, speedKind),
        el('div', { class: 'tool-row' }, el('span', { text: t('tools.calc.time') }), timeOut),
        el('h3', { class: 'tool-title', text: t('tools.calc.ratioTitle') }),
        el('div', { class: 'tool-grid' }, down, downUnit, up, upUnit),
        el('div', { class: 'tool-row' }, el('span', { text: t('tools.calc.ratio') }), ratioOut),
        ratioHint);
    root.addEventListener('input', update);
    root.addEventListener('change', update);
    body.append(root);
    update();
    return null;
}
