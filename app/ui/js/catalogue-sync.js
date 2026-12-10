/**
 * Settings › Sources: when the catalogue of the other Veldra will be fetched
 * ("refresh in 3 min"), and how many of them it is shared with.
 */
import { api } from './api.js';
import { t } from './i18n.js';

export function initCatalogueSync() {
    const line = document.querySelector('[data-catalogue-sync]');
    if (!line) return;
    let next = { at: 0, peers: 0 };
    let n = 0;
    // One request at a time: a slow service does not receive one
    // more every 5 s.
    let asking = false;

    function tick() {
        if (!next.at) {
            line.hidden = true;
            return;
        }
        const left = Math.max(0, next.at - Math.floor(Date.now() / 1000));
        const when = left <= 0 ? t('sync.now') : left < 60 ? t('sync.inSec', { n: left }) : t('sync.inMin', { n: Math.ceil(left / 60) });
        const who = next.peers ? t('sync.peers', { n: next.peers }) : t('sync.noPeer');
        line.textContent = `${who} · ${when}`;
        line.hidden = false;
    }

    // Only when the row is on screen: every second for the
    // countdown, the service state reread every 5 s.
    setInterval(async () => {
        if (!line.closest('section')?.offsetParent) return;
        if (n++ % 5 === 0 && !asking) {
            asking = true;
            try {
                const data = await api.scanStatus();
                next = { at: data.sync?.next ?? 0, peers: data.sync?.peers ?? 0 };
            } catch {
                /* service unavailable: retry on the next tick */
            } finally {
                asking = false;
            }
        }
        tick();
    }, 1000);
}
