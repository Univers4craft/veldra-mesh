/**
 * Health block of the listing with the "Check" button: checks the
 * torrent on the DHT right away. If it still has no source, the listing leaves
 * the catalogue (it stays openable here); it comes back as soon as it is
 * seen alive again. See `catalogue::health` on the service side.
 */
import { api } from './api.js';
import { healthBlock, healthCheckable, healthPill, needsLocalCheck } from './listing-parts.js';
import { locale, t } from './i18n.js';
import { el, errorMessage, icon, toast } from './ui.js';

export function healthWithRecheck(f, note = null) {
    const block = healthBlock(f);
    if (!block || !healthCheckable(f)) return block;
    const label = el('span', { text: t('listing.recheck') });
    const button = el('button', { class: 'btn btn--ghost btn--sm fp-recheck', type: 'button', title: t('listing.recheckHelp') },
        icon('refresh', 'icon--sm'), label);
    // `auto`: check launched on its own when opening a listing that this PC has
    // never measured (nothing, or only the number announced by another
    // Veldra). An empty result does not remove it from the catalogue (see the service).
    const run = async (auto) => {
        button.disabled = true;
        button.classList.add('is-busy');
        label.textContent = t('listing.rechecking');
        try {
            const r = await api.catalogueListingRecheck(f.id, auto);
            const next = { ...f, health: r.health ?? f.health };
            const peers = r.health?.peers ?? 0;
            let text = t(auto ? 'listing.recheckAutoNone' : 'listing.recheckKept');
            if (peers > 0) text = t('listing.recheckAlive', { n: peers.toLocaleString(locale()) });
            else if (r.hidden && !auto) text = t('listing.recheckHidden');
            if (!block.isConnected) return;
            block.replaceWith(healthWithRecheck(next, { text, tone: peers > 0 ? 'ok' : 'bad' }));
            const pill = block.ownerDocument.querySelector('.fb-head__tags .fp-pill');
            const nextPill = healthPill(next);
            if (pill && nextPill) pill.replaceWith(nextPill);
            if (!auto || peers > 0) document.dispatchEvent(new Event('catalogue:reload'));
        } catch (err) {
            // Automatic check failed (DHT not ready…): we leave the button.
            if (!auto) toast(errorMessage(err), 'error');
            button.disabled = false;
            button.classList.remove('is-busy');
            label.textContent = t('listing.recheck');
        }
    };
    button.addEventListener('click', () => run(false));
    block.querySelector('.fp-health__head')?.append(button);
    if (note) {
        block.append(el('p', { class: `fp-recheck__note fp-recheck__note--${note.tone}`, role: 'status' },
            icon(note.tone === 'ok' ? 'check-circle' : 'info', 'icon--sm'), el('span', { text: note.text })));
    } else if (needsLocalCheck(f)) {
        queueMicrotask(() => run(true));
    }
    return block;
}
