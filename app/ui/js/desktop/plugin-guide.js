/**
 * « Comment créer mon plugin » : le guide complet dans la Boutique, et
 * son téléchargement en .txt pour le lire hors du logiciel.
 */
import { api } from '../api.js';
import { locale, t } from '../i18n.js';
import { el, errorMessage, icon, toast } from '../ui.js';
import { GUIDE_FR } from '../plugins/guide-fr.js';
import { GUIDE_EN } from '../plugins/guide-en.js';

export function guideText() {
    return locale().startsWith('fr') ? GUIDE_FR : GUIDE_EN;
}

const FILE_NAME = () => (locale().startsWith('fr') ? 'guide-plugins-veldra-mesh.txt' : 'veldra-mesh-plugin-guide.txt');

/** Remplace `root` par le guide ; `back()` revient à la Boutique. */
export function buildPluginGuide(root, { back }) {
    const text = guideText();
    root.replaceChildren(el('article', { class: 'plugin-guide' },
        el('button', { class: 'btn btn--ghost btn--sm shop-detail__back', type: 'button', onclick: back },
            icon('chevron', 'icon--sm'), t('shop.back')),
        el('h3', { text: t('plugins.guide.title') }),
        el('p', { class: 'plugin-guide__lead', text: t('plugins.guide.lead') }),
        el('div', { class: 'shop-detail__actions' },
            el('button', { class: 'btn btn--primary', type: 'button', onclick: () => download(text) },
                icon('download', 'icon--sm'), t('plugins.guide.download'))),
        el('pre', { class: 'plugin-guide__text', text })));
}

async function download(text) {
    // Hors de l'application (aperçu) : simple lien de téléchargement.
    if (!window.__TAURI__) {
        const link = el('a', { href: URL.createObjectURL(new Blob([text], { type: 'text/plain' })), download: FILE_NAME() });
        link.click();
        return;
    }
    try {
        if (await api.saveTextFile(FILE_NAME(), text)) toast(t('plugins.guide.saved'));
    } catch (err) {
        toast(errorMessage(err), 'error');
    }
}
