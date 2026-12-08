/**
 * Réglages > Clés d'API. Les clés vont dans le trousseau du système ; seuls
 * leurs quatre derniers caractères reviennent à l'interface.
 */
import { api, onAppEvent } from './api.js';
import { t } from './i18n.js';
import { el, errorMessage, setLoading, toast } from './ui.js';

/** Clés connues, avec l'adresse où chacun crée la sienne. */
const KEYS = [
    { id: 'tmdb', site: 'themoviedb.org/settings/api', provider: 'tmdb' },
    { id: 'acoustid', site: 'acoustid.org/new-application', provider: 'acoustid' },
    { id: 'igdb_client_id', site: 'dev.twitch.tv/console/apps', provider: 'igdb' },
    { id: 'igdb_client_secret', site: 'dev.twitch.tv/console/apps', provider: 'igdb' },
    { id: 'google_books', site: 'console.cloud.google.com/apis/library/books.googleapis.com', provider: 'openlibrary' },
    { id: 'opensubtitles', site: 'opensubtitles.com/consumers', provider: 'opensubtitles', helper: false },
];

/** Textes du bandeau posé sur le site de TMDB (fenêtre « Me créer ma clé »). */
const HELPER_TEXTS = ['brand', 'login', 'goto', 'request', 'found', 'add', 'refused', 'paste', 'secret'];

let listening = false;

export async function renderApiKeys(container) {
    if (!listening) {
        listening = true;
        onAppEvent('api-key-added', () => {
            toast(t('keys.helper.added'));
            api.catalogueEnrich().catch(() => {});
            renderApiKeys(container);
        });
    }
    let states = [];
    try {
        states = await api.apiKeys();
    } catch (err) {
        container.replaceChildren(el('p', { class: 'alert alert--danger', text: errorMessage(err) }));
        return;
    }
    const hint = new Map(states.map((s) => [s.id, s.hint]));
    container.replaceChildren(...KEYS.map((key) => keyBlock(key, hint.get(key.id), () => renderApiKeys(container))));
}

function keyBlock(key, hint, reload) {
    const input = el('input', {
        class: 'input', type: 'password', autocomplete: 'off', spellcheck: 'false',
        placeholder: hint ? `•••• ${hint}` : t('keys.empty'),
        'aria-label': t(`keys.${key.id}.name`),
    });
    const status = el('span', { class: 'field__help' });
    const setStatus = (message, ok) => {
        status.textContent = message;
        status.dataset.state = ok ? 'ok' : 'error';
    };

    const save = el('button', { class: 'btn btn--ghost btn--sm', type: 'button', text: t('common.save') });
    save.addEventListener('click', async () => {
        if (!input.value.trim()) return;
        setLoading(save, true);
        try {
            await api.setApiKey(key.id, input.value);
            // Les fiches sans affiche ni résumé sont complétées aussitôt.
            if (['tmdb', 'igdb', 'openlibrary'].includes(key.provider)) api.catalogueEnrich(key.provider).catch(() => {});
            toast(t('keys.saved'));
            reload();
        } catch (err) {
            setStatus(errorMessage(err), false);
        } finally {
            setLoading(save, false);
        }
    });

    const test = el('button', { class: 'btn btn--ghost btn--sm', type: 'button', text: t('keys.test'), disabled: !hint });
    test.addEventListener('click', async () => {
        setLoading(test, true);
        try {
            const ok = await api.testApiKey(key.id);
            setStatus(ok ? t('keys.valid') : t('keys.invalid'), ok);
        } catch (err) {
            setStatus(errorMessage(err), false);
        } finally {
            setLoading(test, false);
        }
    });

    const clear = el('button', { class: 'btn btn--ghost btn--sm', type: 'button', text: t('keys.clear'), disabled: !hint });
    clear.addEventListener('click', async () => {
        try {
            await api.setApiKey(key.id, '');
            toast(t('keys.cleared'));
            reload();
        } catch (err) {
            setStatus(errorMessage(err), false);
        }
    });

    return el('div', { class: 'api-key' },
        el('div', { class: 'api-key__head' },
            el('span', { class: 'api-key__name', text: t(`keys.${key.id}.name`) }),
            el('span', { class: `badge${hint ? '' : ' badge--muted'}`, text: hint ? t('keys.set') : t('keys.unset') }),
            // Seulement pour une clé absente : une clé enregistrée n'est plus à créer.
            hint || key.helper === false ? null : createButton(key.provider, setStatus)),
        el('p', { class: 'api-key__help' }, t(`keys.${key.id}.help`), ' ', el('code', { class: 'code', text: key.site })),
        el('div', { class: 'row' }, input, save, test, clear),
        status);
}

/** « Me créer ma clé » : ouvre le site du service dans une fenêtre guidée. */
function createButton(provider, setStatus) {
    const button = el('button', { class: 'btn btn--primary btn--sm api-key__create', type: 'button', text: t('keys.create') });
    button.addEventListener('click', async () => {
        const texts = Object.fromEntries(HELPER_TEXTS.map((k) => [k, t(`keys.helper.${k}`)]));
        try {
            await api.keyHelperOpen(provider, texts);
        } catch (err) {
            setStatus(errorMessage(err), false);
        }
    });
    return button;
}
