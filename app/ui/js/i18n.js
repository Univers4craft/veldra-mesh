/**
 * Traductions de l'interface.
 *
 * Le français écrit dans index.html sert de texte de référence ; les éléments
 * portent une clé (`data-i18n`, `data-i18n-placeholder`, `data-i18n-title`)
 * que les autres langues remplacent. Les textes produits en JavaScript passent
 * par `t()`. Une langue pas encore traduite s'affiche en anglais, comme
 * une clé absente d'es.js, de.js, it.js ou pt.js.
 */
import { fr as frBase } from './locales/fr.js';
import { en as enBase } from './locales/en.js';
import { frHome } from './locales/fr-home.js';
import { enHome } from './locales/en-home.js';
import { frServeur } from './locales/fr-serveur.js';
import { enServeur } from './locales/en-serveur.js';
import { frTorznab } from './locales/fr-torznab.js';
import { enTorznab } from './locales/en-torznab.js';
import { frDestination } from './locales/fr-destination.js';
import { enDestination } from './locales/en-destination.js';
import { frWiki } from './locales/fr-wiki.js';
import { enWiki } from './locales/en-wiki.js';
import { es as esBase } from './locales/es.js';
import { de as deBase } from './locales/de.js';
import { it as itBase } from './locales/it.js';
import { pt as ptBase } from './locales/pt.js';
import { TRANSLATED, chatRoom } from './languages.js';

// Accueil, suivi de séries et demandes : textes rangés à part.
const fr = { ...frBase, ...frHome, ...frServeur, ...frTorznab, ...frDestination, ...frWiki };
const en = { ...enBase, ...enHome, ...enServeur, ...enTorznab, ...enDestination, ...enWiki };
// Espagnol, allemand, italien, portugais : une clé pas encore traduite
// s'affiche en anglais.
const DICTIONARIES = {
    fr,
    en,
    es: { ...en, ...esBase },
    de: { ...en, ...deBase },
    it: { ...en, ...itBase },
    pt: { ...en, ...ptBase },
};

let current = 'fr-FR';
let dict = fr;

export function setLocale(code) {
    current = code || 'fr-FR';
    const lang = chatRoom(current);
    dict = DICTIONARIES[TRANSLATED.includes(lang) ? lang : 'en'];
    document.documentElement.lang = TRANSLATED.includes(lang) ? current : 'en';
    if (dict !== fr) applyI18n(document);
}

export const locale = () => current;

/** Langue des articles du wiki : 'fr', sinon 'en' (le wiki n'existe qu'en français et en anglais). */
export const uiLanguage = () => (dict === fr ? 'fr' : 'en');

/** Texte traduit ; `{nom}` est remplacé par `vars.nom`. */
export function t(key, vars = {}) {
    const text = dict[key] ?? fr[key] ?? key;
    return text.replace(/\{(\w+)\}/g, (_, name) => String(vars[name] ?? ''));
}

export function applyI18n(root) {
    root.querySelectorAll('[data-i18n]').forEach((el) => {
        const text = dict[el.dataset.i18n];
        if (text) el.textContent = text;
    });
    root.querySelectorAll('[data-i18n-placeholder]').forEach((el) => {
        const text = dict[el.dataset.i18nPlaceholder];
        if (text) el.placeholder = text;
    });
    root.querySelectorAll('[data-i18n-title]').forEach((el) => {
        const text = dict[el.dataset.i18nTitle];
        if (text) {
            el.title = text;
            el.setAttribute('aria-label', text);
        }
    });
}
