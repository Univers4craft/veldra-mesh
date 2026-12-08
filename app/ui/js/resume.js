/**
 * Reprise de la lecture et « vu » : la position de chaque vidéo ou musique
 * est retenue sur ce PC (jamais envoyée ailleurs). En rouvrant le fichier,
 * la visionneuse propose de reprendre là où on s'était arrêté ; passé 92 %,
 * le fichier compte comme vu. Téléchargements montre « Arrêté à… » ou
 * « Vu », avec un bouton pour marquer (ou démarquer) à la main.
 */
import { locale, t } from './i18n.js';
import { el, icon, prefs } from './ui.js';

const KEY = 'veldra.lecture';
const MAX_ENTRIES = 500;
/** Au-dessous, rien à reprendre ; au-delà de WATCHED, c'est vu. */
const MIN_RESUME = 30;
const WATCHED = 0.92;
const SAVE_EVERY_MS = 5000;

const all = () => prefs.getJson(KEY, {});

function save(map) {
    const entries = Object.entries(map);
    if (entries.length > MAX_ENTRIES) {
        entries.sort((a, b) => b[1].at - a[1].at);
        map = Object.fromEntries(entries.slice(0, MAX_ENTRIES));
    }
    prefs.setJson(KEY, map);
}

const id = (torrentId, index) => `${torrentId}:${index}`;

/** `{t, d, at, watched}` ou null. */
export function playback(torrentId, index) {
    return all()[id(torrentId, index)] ?? null;
}

export function setWatched(torrentId, index, watched) {
    const map = all();
    const key = id(torrentId, index);
    map[key] = { ...(map[key] ?? { t: 0, d: 0 }), watched, t: watched ? 0 : map[key]?.t ?? 0, at: Date.now() };
    save(map);
}

/** Position à proposer, ou null. */
function resumeAt(entry) {
    if (!entry || entry.watched || !entry.d) return null;
    return entry.t >= MIN_RESUME && entry.t < entry.d * WATCHED ? entry.t : null;
}

export function clock(seconds) {
    const s = Math.max(0, Math.floor(seconds));
    const h = Math.floor(s / 3600);
    const m = Math.floor((s % 3600) / 60);
    const sec = String(s % 60).padStart(2, '0');
    return h ? `${h}:${String(m).padStart(2, '0')}:${sec}` : `${m}:${sec}`;
}

function when(at) {
    const date = new Date(at);
    const day = new Date();
    day.setHours(0, 0, 0, 0);
    const hour = date.toLocaleTimeString(locale(), { hour: '2-digit', minute: '2-digit' });
    if (date >= day) return t('resume.today', { hour });
    if (date >= day - 864e5) return t('resume.yesterday', { hour });
    return t('resume.on', { date: date.toLocaleDateString(locale(), { day: 'numeric', month: 'long' }), hour });
}

/**
 * Suit la lecture de `media` et, s'il y a de quoi reprendre, pose la
 * question dans `stage` (la vidéo attend en pause).
 */
export function trackPlayback(media, stage, torrentId, index) {
    const key = id(torrentId, index);
    let last = 0;
    const record = (force = false) => {
        const d = media.duration;
        if (!Number.isFinite(d) || d <= 0) return;
        const now = Date.now();
        if (!force && now - last < SAVE_EVERY_MS) return;
        last = now;
        const map = all();
        const watched = media.currentTime >= d * WATCHED || (map[key]?.watched && media.currentTime < MIN_RESUME);
        map[key] = { t: Math.round(media.currentTime), d: Math.round(d), at: now, watched: Boolean(watched) };
        save(map);
    };
    const asked = resumeAt(all()[key]);
    media.addEventListener('timeupdate', () => record());
    media.addEventListener('pause', () => record(true));
    media.addEventListener('ended', () => record(true));
    if (asked === null) return;
    const entry = all()[key];
    media.autoplay = false;
    const close = (seek) => {
        if (seek) media.currentTime = asked;
        box.remove();
        media.play().catch(() => {});
    };
    const box = el('div', { class: 'resume', role: 'dialog', 'aria-labelledby': 'resume-title' },
        el('h3', { class: 'resume__title', id: 'resume-title', text: t('resume.title') }),
        el('p', { class: 'resume__text', text: t('resume.text', { at: clock(asked), total: clock(entry.d), when: when(entry.at) }) }),
        el('div', { class: 'resume__bar' }, el('span', { class: 'resume__fill' })),
        el('div', { class: 'resume__actions' },
            el('button', { class: 'btn btn--primary', type: 'button', onclick: () => close(true) },
                icon('play', 'icon--sm'), el('span', { text: t('resume.resume', { at: clock(asked) }) })),
            el('button', { class: 'btn btn--ghost', type: 'button', onclick: () => close(false), text: t('resume.restart') })));
    const fill = box.querySelector('.resume__fill');
    fill.style.width = `${Math.round((asked / entry.d) * 100)}%`; // propriété DOM : permise par la CSP
    media.addEventListener('loadedmetadata', () => media.pause(), { once: true });
    stage.append(box);
    box.querySelector('.btn--primary').focus();
}

/** Ligne « Arrêté à… » / « Vu » d'un téléchargement, avec son bouton. */
export function playbackLine(item, onPlay, refresh) {
    const main = item.main_file;
    if (!main || !['video', 'audio'].includes(main.kind)) return null;
    const entry = playback(item.id, main.index);
    const at = resumeAt(entry);
    const toggle = (watched) => () => {
        setWatched(item.id, main.index, watched);
        refresh?.();
    };
    if (entry?.watched) {
        return el('div', { class: 'playback' },
            el('span', { class: 'playback__pill playback__pill--seen' }, icon('check-circle', 'icon--sm'), el('span', { text: t('resume.seen') })),
            el('button', { class: 'btn btn--ghost btn--sm', type: 'button', onclick: toggle(false), text: t('resume.unsee') }));
    }
    return el('div', { class: 'playback' },
        at === null ? null : el('button', {
            class: 'playback__pill playback__pill--at', type: 'button', onclick: onPlay,
        }, icon('play', 'icon--sm'), el('span', { text: t('resume.stoppedAt', { at: clock(at), pct: Math.round((at / entry.d) * 100) }) })),
        el('button', { class: 'btn btn--ghost btn--sm', type: 'button', onclick: toggle(true) },
            icon('check-circle', 'icon--sm'), el('span', { text: t('resume.markSeen') })));
}
