/**
 * Durée de partage d'un téléchargement : « partager 2 jours », « 7 jours »,
 * « jusqu'au… ». Le compte commence à la fin du téléchargement ; ensuite,
 * le service met le torrent en pause et les fichiers restent sur le disque.
 * La fenêtre de choix vit hors de la liste, rafraîchie toutes les 2 s.
 */
import { api } from './api.js';
import { locale, t } from './i18n.js';
import { el, errorMessage, icon, toast } from './ui.js';

const CHOICES = [null, 1, 2, 7, 30];
const DAY = 86400;

let dialog = null;
let current = null;
let onDone = null;

function dateText(unix) {
    return new Date(unix * 1000).toLocaleString(locale(), { day: 'numeric', month: 'long', hour: 'numeric', minute: '2-digit' });
}

/** Valeur de l'<input type="date"> : aujourd'hui + n jours. */
function dayInput(offsetDays) {
    const d = new Date(Date.now() + offsetDays * DAY * 1000);
    return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
}

function build() {
    const options = CHOICES.map((days) => el('label', { class: 'seed-time__option' },
        el('input', { type: 'radio', name: 'seed', value: days === null ? 'sans-fin' : String(days) }),
        el('span', { text: days === null ? t('seed.forever') : t(days === 1 ? 'seed.day' : 'seed.days', { n: days }) }),
        days === null ? el('small', { text: t('seed.default') }) : null));
    const date = el('input', { class: 'input seed-time__date', type: 'date', name: 'date', 'aria-label': t('seed.untilDate') });
    const until = el('label', { class: 'seed-time__option' },
        el('input', { type: 'radio', name: 'seed', value: 'date' }),
        el('span', { text: t('seed.until') }),
        date);
    date.addEventListener('focus', () => { until.querySelector('input').checked = true; });
    const form = el('form', { method: 'dialog' },
        el('div', { class: 'modal__head' },
            el('h2', { class: 'modal__title', id: 'seed-title', text: t('seed.title') })),
        el('div', { class: 'modal__body seed-time' },
            el('p', { class: 'break seed-time__name', 'data-seed-name': '' }),
            ...options,
            until,
            el('p', { class: 'field__help', text: t('seed.help') })),
        el('div', { class: 'modal__foot' },
            el('button', { class: 'btn btn--ghost', value: 'cancel', text: t('common.cancel') }),
            el('button', { class: 'btn btn--primary', value: 'confirm', text: t('common.apply') })));
    dialog = el('dialog', { class: 'modal', 'aria-labelledby': 'seed-title' }, form);
    dialog.addEventListener('close', save);
    document.body.append(dialog);
}

async function save() {
    if (dialog.returnValue !== 'confirm' || !current) return;
    const form = dialog.querySelector('form');
    const choice = form.elements.seed.value;
    let days = null;
    let until = null;
    if (choice === 'date') {
        const value = form.elements.date.value;
        if (!value) { toast(t('seed.pickDate'), 'error'); return; }
        // Fin de la journée choisie, heure de ce PC.
        until = Math.floor(new Date(`${value}T23:59:00`).getTime() / 1000);
    } else if (choice !== 'sans-fin') {
        days = Number(choice);
    }
    try {
        await api.torrentSeedTime(current.id, days, until);
        toast(days || until ? t('seed.saved') : t('seed.savedForever'), 'success');
        onDone?.();
    } catch (err) {
        toast(errorMessage(err), 'error');
    }
}

/** Ouvre le choix de la durée pour ce téléchargement. */
export function openSeedTime(item, refresh) {
    if (!dialog) build();
    current = item;
    onDone = refresh;
    const form = dialog.querySelector('form');
    dialog.querySelector('[data-seed-name]').textContent = item.name;
    const seed = item.seed;
    form.elements.date.min = dayInput(1);
    form.elements.date.max = dayInput(365);
    form.elements.date.value = seed?.until ? dayInput(Math.round((seed.until - Date.now() / 1000) / DAY)) : '';
    const value = !seed ? 'sans-fin' : seed.until ? 'date' : String(seed.days);
    const radio = [...form.elements.seed].find((r) => r.value === value) ?? form.elements.seed[0];
    radio.checked = true;
    dialog.returnValue = '';
    dialog.showModal();
}

/** Libellé court du bouton de la ligne. */
function buttonLabel(seed) {
    if (seed.until) return t('seed.buttonUntil', { date: new Date(seed.until * 1000).toLocaleDateString(locale(), { day: 'numeric', month: 'short' }) });
    return t(seed.days === 1 ? 'seed.buttonDay' : 'seed.buttonDays', { n: seed.days });
}

/** Bouton « Partager 7 jours » de la ligne d'un téléchargement. */
export function seedButton(item, refresh) {
    if (['metadonnees', 'erreur'].includes(item.state)) return null;
    if (!item.seed) {
        // Sans fin (par défaut) : une simple icône, pour ne pas charger la ligne.
        return el('button', {
            class: 'icon-btn', type: 'button', title: t('seed.title'), 'aria-label': t('seed.title'),
            onclick: () => openSeedTime(item, refresh),
        }, icon('clock'));
    }
    return el('button', {
        class: 'btn btn--ghost btn--sm seed-time__button seed-time__button--set',
        type: 'button',
        title: t('seed.title'),
        onclick: () => openSeedTime(item, refresh),
    }, icon('clock', 'icon--sm'), el('span', { text: buttonLabel(item.seed) }));
}

/** Ligne d'état : « s'arrêtera le… », « partage terminé », « Repartager ». */
export function seedLine(item, reshare) {
    const seed = item.seed;
    if (!seed) return null;
    const what = seed.until ? t('seed.lineUntil') : t(seed.days === 1 ? 'seed.lineDay' : 'seed.lineDays', { n: seed.days });
    if (seed.ended) {
        return el('div', { class: 'download__meta' },
            el('span', { class: 'seed-time__tag seed-time__tag--ended' }, icon('check-circle', 'icon--sm'),
                el('span', { text: t('seed.ended', { date: dateText(seed.deadline) }) })),
            el('button', { class: 'btn btn--ghost btn--sm', type: 'button', onclick: reshare },
                icon('refresh', 'icon--sm'), el('span', { text: t('seed.reshare') })));
    }
    const text = seed.deadline
        ? t('seed.stopsAt', { what, date: dateText(seed.deadline) })
        : t('seed.afterDownload', { what });
    return el('div', { class: 'download__meta' },
        el('span', { class: 'seed-time__tag' }, icon('clock', 'icon--sm'), el('span', { text })));
}
