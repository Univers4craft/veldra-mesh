/**
 * Réglages › Sources : quand le catalogue des autres Veldra sera relevé
 * (« actualisation dans 3 min »), avec combien d'entre eux il est partagé.
 */
import { api } from './api.js';
import { t } from './i18n.js';

export function initCatalogueSync() {
    const line = document.querySelector('[data-catalogue-sync]');
    if (!line) return;
    let next = { at: 0, peers: 0 };
    let n = 0;
    // Une seule demande à la fois : un service lent n'en reçoit pas une de
    // plus toutes les 5 s.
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

    // Seulement quand la ligne est à l'écran : chaque seconde pour le
    // décompte, l'état du service relu toutes les 5 s.
    setInterval(async () => {
        if (!line.closest('section')?.offsetParent) return;
        if (n++ % 5 === 0 && !asking) {
            asking = true;
            try {
                const data = await api.scanStatus();
                next = { at: data.sync?.next ?? 0, peers: data.sync?.peers ?? 0 };
            } catch {
                /* service indisponible : nouvel essai au prochain tour */
            } finally {
                asking = false;
            }
        }
        tick();
    }, 1000);
}
