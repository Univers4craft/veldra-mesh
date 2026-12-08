/**
 * Sous-titres de la visionneuse : fichiers .srt, .vtt, .ass ou .ssa trouvés
 * dans le torrent, choisis sur l'ordinateur ou cherchés sur OpenSubtitles
 * (avec la clé de l'utilisateur). Le fichier est lu comme du texte et
 * découpé en répliques posées sur la piste de la vidéo (`addTextTrack`) :
 * aucune adresse à charger, rien n'est interprété, et les sous-titres
 * restent visibles en plein écran. Décalage et taille se règlent en direct ;
 * la langue choisie est retenue pour les vidéos suivantes.
 */
import { api } from './api.js';
import { locale, t } from './i18n.js';
import { el, errorMessage, icon, prefs } from './ui.js';

const LANG_KEY = 'veldra.subs.lang';
const SIZE_KEY = 'veldra.subs.size';
const SIZES = ['s', 'm', 'l', 'xl'];
const EXTENSIONS = ['srt', 'vtt', 'ass', 'ssa'];
/** Langues proposées pour OpenSubtitles. */
const SEARCH_LANGS = ['fr', 'en', 'es', 'de', 'it', 'pt-pt', 'pt-br', 'nl', 'pl', 'ru', 'ar', 'ja', 'zh-cn'];
const MAX_TEXT = 2 * 1024 * 1024;

/** Mots d'un nom de fichier qui disent sa langue. */
const LANG_WORDS = {
    fr: ['fr', 'fre', 'fra', 'french', 'francais', 'français', 'vf', 'vff', 'vfq'],
    en: ['en', 'eng', 'english', 'vo'],
    es: ['es', 'spa', 'esp', 'spanish', 'espanol', 'español', 'castellano'],
    de: ['de', 'ger', 'deu', 'german', 'deutsch'],
    it: ['it', 'ita', 'italian', 'italiano'],
    pt: ['pt', 'por', 'portuguese', 'portugues', 'português', 'ptbr', 'pt-br', 'brazilian'],
    nl: ['nl', 'dut', 'nld', 'dutch'],
    ru: ['ru', 'rus', 'russian'],
    ja: ['ja', 'jpn', 'japanese'],
};

export const isSubtitleFile = (path) => EXTENSIONS.includes(path.split('.').pop().toLowerCase());

/** Langue devinée d'après le nom (« film.fr.srt », « French.srt »…). */
export function guessLanguage(path) {
    const words = path.split('/').pop().toLowerCase().replace(/\.[^.]+$/, '').split(/[^a-zà-ÿ-]+/);
    for (const [code, list] of Object.entries(LANG_WORDS)) {
        if (words.some((w) => list.includes(w))) return code;
    }
    return null;
}

export function languageName(code) {
    if (!code) return t('subs.unknownLang');
    try {
        const name = new Intl.DisplayNames([locale()], { type: 'language' }).of(code);
        return name.charAt(0).toUpperCase() + name.slice(1);
    } catch {
        return code;
    }
}

const preferredLang = () => prefs.get(LANG_KEY) || locale().split('-')[0] || 'fr';

/* ---------- Lecture des formats ---------- */

function time(text) {
    const m = text.trim().match(/^(?:(\d+):)?(\d{1,2}):(\d{1,2})(?:[.,](\d{1,3}))?$/);
    if (!m) return null;
    const ms = m[4] ? Number(m[4].padEnd(3, '0')) : 0;
    return Number(m[1] ?? 0) * 3600 + Number(m[2]) * 60 + Number(m[3]) + ms / 1000;
}

/** Balises de mise en forme retirées : le texte reste du texte. */
const plain = (text) => text.replace(/<[^>]*>/g, '').replace(/\{[^}]*\}/g, '').trim();

function parseSrtVtt(text) {
    const cues = [];
    for (const block of text.replace(/\r/g, '').split(/\n{2,}/)) {
        const lines = block.split('\n');
        const at = lines.findIndex((l) => l.includes('-->'));
        if (at < 0) continue;
        const [a, b] = lines[at].split('-->');
        const start = time(a);
        const end = time((b ?? '').trim().split(/\s+/)[0]);
        const body = plain(lines.slice(at + 1).join('\n'));
        if (start !== null && end !== null && end > start && body) cues.push({ start, end, text: body });
    }
    return cues;
}

function parseAss(text) {
    const cues = [];
    let fields = null;
    for (const raw of text.replace(/\r/g, '').split('\n')) {
        const line = raw.trim();
        if (/^format:/i.test(line) && fields === null) {
            const list = line.slice(7).split(',').map((f) => f.trim().toLowerCase());
            if (list.includes('text')) fields = list;
        } else if (/^dialogue:/i.test(line)) {
            const names = fields ?? ['layer', 'start', 'end', 'style', 'name', 'marginl', 'marginr', 'marginv', 'effect', 'text'];
            const parts = line.slice(9).split(',');
            const value = (name) => parts[names.indexOf(name)] ?? '';
            const body = plain(parts.slice(names.length - 1).join(',').replace(/\\[Nn]/g, '\n').replace(/\\h/g, ' '));
            const start = time(value('start'));
            const end = time(value('end'));
            if (start !== null && end !== null && end > start && body) cues.push({ start, end, text: body });
        }
    }
    return cues.sort((x, y) => x.start - y.start);
}

export function parseSubtitles(text) {
    return /^\s*\[script info\]/i.test(text) || /^dialogue:/im.test(text) ? parseAss(text) : parseSrtVtt(text);
}

/** Texte d'un fichier : UTF-8, sinon Windows-1252 (vieux .srt). */
export function decodeText(buffer) {
    const bytes = new Uint8Array(buffer.byteLength > MAX_TEXT ? buffer.slice(0, MAX_TEXT) : buffer);
    try {
        return new TextDecoder('utf-8', { fatal: true }).decode(bytes);
    } catch {
        return new TextDecoder('windows-1252').decode(bytes);
    }
}

/* ---------- Menu de la visionneuse ---------- */

/**
 * Barre sous la vidéo avec le bouton CC et son panneau. `files` : fichiers
 * du torrent (pour trouver les sous-titres voisins), `name` : nom de la
 * vidéo (recherche OpenSubtitles).
 */
export function subtitleBar(media, { torrentId, name, files = [] }) {
    const state = { cues: [], offset: 0, label: null, source: null, size: prefs.get(SIZE_KEY) || 'm' };
    const track = media.addTextTrack('subtitles', 'Veldra', preferredLang());
    track.mode = 'showing';
    applySize();

    const own = files.filter((f) => isSubtitleFile(f.path) && f.have >= f.size).map((f) => ({
        key: `t${f.index}`, file: f, lang: guessLanguage(f.path), ext: f.path.split('.').pop().toLowerCase(),
    }));
    const found = [];

    const buttonLabel = el('span', { text: t('subs.none') });
    const button = el('button', {
        class: 'btn btn--ghost btn--sm subs__button', type: 'button', 'aria-expanded': 'false',
        onclick: () => toggle(),
    }, icon('cc', 'icon--sm'), buttonLabel);
    const panel = el('div', { class: 'subs__panel', hidden: true, role: 'dialog', 'aria-label': t('subs.title') });
    const status = el('p', { class: 'subs__status muted', role: 'status' });
    const bar = el('div', { class: 'subs' }, status, button, panel);

    function toggle(open = panel.hidden) {
        panel.hidden = !open;
        button.setAttribute('aria-expanded', String(open));
        if (open) render();
    }

    function applySize() {
        media.classList.remove(...SIZES.map((s) => `subs-size--${s}`));
        media.classList.add(`subs-size--${state.size}`);
    }

    function applyCues() {
        for (const cue of [...(track.cues ?? [])]) track.removeCue(cue);
        for (const c of state.cues) {
            const start = Math.max(0, c.start + state.offset);
            const end = c.end + state.offset;
            if (end > start) track.addCue(new VTTCue(start, end, c.text));
        }
    }

    function use(text, label, source) {
        const cues = parseSubtitles(text);
        if (!cues.length) {
            status.textContent = t('subs.empty');
            return false;
        }
        state.cues = cues;
        state.label = label;
        state.source = source;
        applyCues();
        buttonLabel.textContent = label;
        status.textContent = '';
        return true;
    }

    function clearSubs() {
        state.cues = [];
        state.label = null;
        state.source = null;
        applyCues();
        buttonLabel.textContent = t('subs.none');
    }

    async function loadOwn(item, { remember = true } = {}) {
        status.textContent = t('subs.loading');
        try {
            const url = await api.mediaUrl(torrentId, item.file.index);
            const response = await fetch(url);
            if (!response.ok) throw new Error(t('viewer.notReady'));
            const ok = use(decodeText(await response.arrayBuffer()), languageName(item.lang), item.key);
            if (ok && remember && item.lang) prefs.set(LANG_KEY, item.lang);
        } catch (err) {
            status.textContent = err instanceof Error ? err.message : errorMessage(err);
        }
        render();
    }

    async function loadLocal(input) {
        const file = input.files?.[0];
        if (!file) return;
        const ok = use(decodeText(await file.arrayBuffer()), file.name.replace(/\.[^.]+$/, ''), 'local');
        const lang = guessLanguage(file.name);
        if (ok && lang) prefs.set(LANG_KEY, lang);
        render();
    }

    async function loadFound(item) {
        status.textContent = t('subs.loading');
        try {
            const got = await api.subtitlesDownload(item.file_id);
            if (use(got.text ?? '', languageName(item.language), `o${item.file_id}`)) {
                prefs.set(LANG_KEY, item.language.split('-')[0]);
                if (Number.isFinite(got.remaining) && got.remaining <= 3) status.textContent = t('subs.remaining', { n: got.remaining });
            }
        } catch (err) {
            status.textContent = keyError(err);
        }
        render();
    }

    function choice(key, label, detail, onPick) {
        const selected = (state.source ?? null) === key;
        return el('button', {
            class: `subs__choice${selected ? ' is-selected' : ''}`, type: 'button', role: 'menuitemradio',
            'aria-checked': String(selected), onclick: onPick,
        }, el('span', { class: 'subs__radio', 'aria-hidden': 'true' }), el('span', { class: 'subs__label', text: label }),
        detail ? el('span', { class: 'subs__detail', text: detail }) : null);
    }

    function render() {
        const rows = [
            el('p', { class: 'subs__heading', text: t('subs.title') }),
            choice(null, t('subs.none'), null, () => { clearSubs(); render(); }),
            ...own.map((item) => choice(item.key, languageName(item.lang), t('subs.inTorrent', { ext: `.${item.ext}` }), () => loadOwn(item))),
            ...found.map((item) => choice(`o${item.file_id}`, languageName(item.language),
                `OpenSubtitles · ${item.name}`, () => loadFound(item))),
        ];
        if (state.source === 'local') rows.push(choice('local', state.label, t('subs.fromComputer'), () => {}));
        const input = el('input', { type: 'file', accept: EXTENSIONS.map((e) => `.${e}`).join(','), hidden: true, onchange: (e) => loadLocal(e.target) });
        panel.replaceChildren(
            ...rows,
            el('hr', { class: 'subs__sep' }),
            searchBlock(),
            el('button', { class: 'subs__action', type: 'button', onclick: () => input.click() },
                icon('folder', 'icon--sm'), el('span', { text: t('subs.openFile') })),
            input,
            el('hr', { class: 'subs__sep' }),
            el('div', { class: 'subs__row' }, el('span', { text: t('subs.offset') }),
                el('div', { class: 'subs__stepper' },
                    stepButton('−', t('subs.earlier'), () => shift(-0.5)),
                    el('span', { class: 'subs__value', text: formatOffset(state.offset) }),
                    stepButton('+', t('subs.later'), () => shift(0.5)))),
            el('div', { class: 'subs__row' }, el('span', { text: t('subs.size') }),
                el('div', { class: 'subs__stepper' },
                    stepButton('A−', t('subs.smaller'), () => resize(-1)),
                    stepButton('A+', t('subs.bigger'), () => resize(1)))),
            el('p', { class: 'subs__note muted', text: t('subs.note') }));
    }

    function searchBlock() {
        const lang = el('select', { class: 'input input--sm subs__lang', 'aria-label': t('subs.language') },
            ...SEARCH_LANGS.map((code) => el('option', { value: code, text: languageName(code), selected: code.startsWith(preferredLang()) })));
        const query = el('input', { class: 'input input--sm', type: 'search', value: cleanName(name), 'aria-label': t('subs.searchTitle') });
        const go = el('button', { class: 'btn btn--primary btn--sm', type: 'submit' }, icon('search', 'icon--sm'), el('span', { text: t('subs.search') }));
        return el('form', {
            class: 'subs__search',
            onsubmit: async (e) => {
                e.preventDefault();
                go.disabled = true;
                status.textContent = t('subs.searching');
                try {
                    const list = await api.subtitlesSearch(query.value, lang.value);
                    found.splice(0, found.length, ...list.slice(0, 8));
                    status.textContent = list.length ? '' : t('subs.noResult');
                } catch (err) {
                    status.textContent = keyError(err);
                }
                go.disabled = false;
                render();
            },
        }, el('p', { class: 'subs__label', text: t('subs.openSubtitles') }), el('div', { class: 'subs__search-row' }, query, lang, go));
    }

    function stepButton(text, title, onclick) {
        return el('button', { class: 'btn btn--ghost btn--sm subs__step', type: 'button', title, 'aria-label': title, text, onclick });
    }

    function shift(delta) {
        state.offset = Math.round((state.offset + delta) * 10) / 10;
        applyCues();
        render();
    }

    function resize(step) {
        const at = Math.min(SIZES.length - 1, Math.max(0, SIZES.indexOf(state.size) + step));
        state.size = SIZES[at];
        prefs.set(SIZE_KEY, state.size);
        applySize();
    }

    // Sous-titres du torrent dans la langue retenue : posés d'office.
    const wanted = own.find((item) => item.lang && preferredLang().startsWith(item.lang));
    if (wanted) loadOwn(wanted, { remember: false });

    const outside = (e) => {
        if (!bar.isConnected) document.removeEventListener('click', outside);
        // Un bouton du panneau a pu être redessiné entre-temps : il n'est plus
        // dans la page, mais le clic venait bien de l'intérieur.
        else if (!panel.hidden && e.target.isConnected && !bar.contains(e.target)) toggle(false);
    };
    document.addEventListener('click', outside);
    return bar;
}

function formatOffset(value) {
    const text = new Intl.NumberFormat(locale(), { minimumFractionDigits: 1, maximumFractionDigits: 1 }).format(Math.abs(value));
    return `${value < 0 ? '−' : value > 0 ? '+' : ''}${text} s`;
}

/** Nom de vidéo nettoyé pour la recherche : « Sintel.2010.1080p.mkv » → « Sintel 2010 ». */
function cleanName(name) {
    const base = (name ?? '').split('/').pop().replace(/\.[a-z0-9]{2,4}$/i, '').replace(/[._]+/g, ' ');
    const cut = base.search(/\b(2160p|1080p|720p|480p|x26[45]|h26[45]|hevc|web(?:rip|-dl)?|bluray|multi|french|vostfr)\b/i);
    return (cut > 0 ? base.slice(0, cut) : base).replace(/[[\]()]/g, ' ').replace(/\s+/g, ' ').trim();
}

function keyError(err) {
    const text = String(err?.message ?? err ?? '');
    if (text.includes('no_key')) return t('subs.noKey');
    if (text.includes('bad_key')) return t('subs.badKey');
    if (text.includes('quota')) return t('subs.quota');
    return err instanceof Error ? err.message : errorMessage(err);
}
