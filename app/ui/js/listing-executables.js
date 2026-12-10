/**
 * Executables in a torrent (issue #25): alert in Downloads and
 * on the listing, and "Check the files" before downloading.
 * The service detects Windows, Linux, macOS and Android programs and scripts,
 * and files marked executable in the torrent
 * (`service/src/torrent/executables.rs`). Veldra Mesh never opens these
 * files; the alert is there so you do not open them yourself by mistake.
 */
import { api } from './api.js';
import { t } from './i18n.js';
import { el, errorMessage, icon, toast } from './ui.js';

/** Categories where an executable is normal (same rule as the service). */
const EXPECTED = ['logiciel', 'jeu'];
const POLL_MS = 1500;
const KNOWN_ERRORS = ['aucun_pair', 'prive', 'lien'];

/** List of the first names, and "… and N others". */
function namesList(found) {
    const more = found.total - found.names.length;
    return el('ul', { class: 'download__detail' },
        found.names.map((n) => el('li', { text: n.split(/[\\/]/).pop(), title: n })),
        more > 0 && el('li', { text: t('exe.more', { n: more }) }));
}

/**
 * Box of a download or a listing. `alert`: `executables` of a
 * download (`names`, `total`, `category`, `unexpected`, `auto_paused`).
 */
export function executablesBox(alert) {
    if (!alert || !alert.total) return null;
    if (!alert.unexpected) {
        return el('p', { class: 'muted download__detail', text: t('exe.expected', { n: alert.total }) });
    }
    const where = alert.category
        ? t('exe.inCategory', { category: t(`category.${alert.category}`) })
        : t('exe.noListing');
    return el('div', { class: 'alert alert--danger download__problem', role: 'status' },
        el('strong', { text: t('exe.title', { n: alert.total }) }),
        el('p', { text: `${where} ${t('exe.advice')}` }),
        alert.auto_paused && el('p', { text: t('exe.paused') }),
        namesList(alert));
}

/** Fingerprint of a magnet link, in lowercase. */
function hashOf(magnet) {
    return /xt=urn:btih:([0-9a-f]{40})/i.exec(magnet ?? '')?.[1]?.toLowerCase() ?? null;
}

/**
 * "Check the files" button (left column) and result area
 * (under the description), for the listing.
 * If this torrent is already in the downloads, the alert is displayed right
 * away.
 */
export function executablesCheck(f) {
    const result = el('div', { class: 'listing__exe' });
    const label = el('span', { text: t('exe.check') });
    const button = el('button', { class: 'btn btn--ghost btn--block', type: 'button', title: t('exe.checkHelp') },
        icon('shield', 'icon--sm'), label);
    if (!f.magnet) button.disabled = true;

    const show = (found, files) => {
        if (found.total === 0) {
            result.replaceChildren(el('p', { class: 'alert alert--success', text: t('exe.none', { n: files }) }));
            return;
        }
        result.replaceChildren(executablesBox({
            ...found, category: f.category, unexpected: !EXPECTED.includes(f.category), auto_paused: false,
        }));
    };

    const hash = hashOf(f.magnet);
    if (hash) {
        api.torrents().then((items) => {
            const alert = items.find((i) => i.id === hash)?.executables;
            if (alert && !result.firstChild) result.replaceChildren(executablesBox(alert));
        }).catch(() => {});
    }

    button.addEventListener('click', async () => {
        button.disabled = true;
        button.setAttribute('aria-busy', 'true');
        label.textContent = t('exe.checking');
        try {
            for (;;) {
                const r = await api.torrentContents(f.magnet);
                if (r.state === 'recherche') {
                    if (!button.isConnected) return;
                    await new Promise((resolve) => { setTimeout(resolve, POLL_MS); });
                    continue;
                }
                if (r.state === 'pret') show(r, r.files);
                else if (r.state === 'erreur') {
                    const known = KNOWN_ERRORS.includes(r.code);
                    toast(known ? t(`exe.error.${r.code}`) : t('exe.error.moteur', { detail: r.detail || '' }), 'error');
                }
                return;
            }
        } catch (err) {
            toast(errorMessage(err), 'error');
        } finally {
            button.disabled = false;
            button.removeAttribute('aria-busy');
            label.textContent = t('exe.check');
        }
    });
    return { button, result };
}
