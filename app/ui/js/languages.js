/**
 * Continents et langues proposés au premier lancement.
 *
 * Le salon de discussion ne dépend que de la langue, pas du pays : le
 * français de France, du Canada ou de Belgique partage un salon, l'anglais
 * britannique et américain aussi (règle reprise côté Rust : `chat_room`).
 */
export const CONTINENTS = ['europe', 'amerique_nord', 'amerique_sud', 'afrique', 'asie', 'oceanie'];

/** `native` : nom de la langue dans la langue elle-même. */
export const LANGUAGES = [
    { code: 'fr-FR', native: 'Français (France)', continents: ['europe'] },
    { code: 'fr-BE', native: 'Français (Belgique)', continents: ['europe'] },
    { code: 'fr-CH', native: 'Français (Suisse)', continents: ['europe'] },
    { code: 'en-GB', native: 'English (United Kingdom)', continents: ['europe'] },
    { code: 'en-IE', native: 'English (Ireland)', continents: ['europe'] },
    { code: 'de-DE', native: 'Deutsch', continents: ['europe'] },
    { code: 'es-ES', native: 'Español (España)', continents: ['europe'] },
    { code: 'it-IT', native: 'Italiano', continents: ['europe'] },
    { code: 'pt-PT', native: 'Português (Portugal)', continents: ['europe'] },
    { code: 'nl-NL', native: 'Nederlands', continents: ['europe'] },
    { code: 'pl-PL', native: 'Polski', continents: ['europe'] },
    { code: 'ro-RO', native: 'Română', continents: ['europe'] },
    { code: 'sv-SE', native: 'Svenska', continents: ['europe'] },
    { code: 'cs-CZ', native: 'Čeština', continents: ['europe'] },
    { code: 'el-GR', native: 'Ελληνικά', continents: ['europe'] },
    { code: 'uk-UA', native: 'Українська', continents: ['europe'] },
    { code: 'ru-RU', native: 'Русский', continents: ['europe', 'asie'] },
    { code: 'tr-TR', native: 'Türkçe', continents: ['europe', 'asie'] },
    { code: 'en-US', native: 'English (United States)', continents: ['amerique_nord'] },
    { code: 'en-CA', native: 'English (Canada)', continents: ['amerique_nord'] },
    { code: 'fr-CA', native: 'Français (Canada)', continents: ['amerique_nord'] },
    { code: 'es-MX', native: 'Español (México)', continents: ['amerique_nord'] },
    { code: 'es-419', native: 'Español (Latinoamérica)', continents: ['amerique_sud'] },
    { code: 'pt-BR', native: 'Português (Brasil)', continents: ['amerique_sud'] },
    { code: 'fr-SN', native: 'Français (Afrique)', continents: ['afrique'] },
    { code: 'en-ZA', native: 'English (Africa)', continents: ['afrique'] },
    { code: 'ar', native: 'العربية', continents: ['afrique', 'asie'] },
    { code: 'pt-AO', native: 'Português (África)', continents: ['afrique'] },
    { code: 'sw', native: 'Kiswahili', continents: ['afrique'] },
    { code: 'zh-CN', native: '中文（简体）', continents: ['asie'] },
    { code: 'zh-TW', native: '中文（繁體）', continents: ['asie'] },
    { code: 'ja-JP', native: '日本語', continents: ['asie'] },
    { code: 'ko-KR', native: '한국어', continents: ['asie'] },
    { code: 'hi-IN', native: 'हिन्दी', continents: ['asie'] },
    { code: 'id-ID', native: 'Bahasa Indonesia', continents: ['asie'] },
    { code: 'vi-VN', native: 'Tiếng Việt', continents: ['asie'] },
    { code: 'th-TH', native: 'ไทย', continents: ['asie'] },
    { code: 'en-AU', native: 'English (Australia)', continents: ['oceanie'] },
    { code: 'en-NZ', native: 'English (New Zealand)', continents: ['oceanie'] },
    { code: 'fr-NC', native: 'Français (Océanie)', continents: ['oceanie'] },
];

/** Langues dont l'interface est entièrement traduite. */
export const TRANSLATED = ['fr', 'en', 'es', 'de', 'it', 'pt'];

export const chatRoom = (code) => code.split('-')[0].toLowerCase();

export const languagesOf = (continent) => LANGUAGES.filter((l) => l.continents.includes(continent));

export const findLanguage = (code) => LANGUAGES.find((l) => l.code === code);

/** Nom du salon de discussion d'une langue, dans la langue de l'interface. */
export function roomName(code) {
    try {
        const names = new Intl.DisplayNames([document.documentElement.lang || 'fr'], { type: 'language' });
        return names.of(chatRoom(code)) ?? code;
    } catch {
        return chatRoom(code);
    }
}
