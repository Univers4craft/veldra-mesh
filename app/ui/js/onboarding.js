/**
 * "Region and language" tab of the welcome screen. On first launch it
 * opens by itself: you choose a continent, then the language in a window.
 * The choice sets the interface language and the discussion room.
 */
import { api } from './api.js';
import { t } from './i18n.js';
import { CONTINENTS, TRANSLATED, chatRoom, findLanguage, languagesOf, roomName } from './languages.js';
import { bindDialog, el, errorMessage, toast } from './ui.js';

export function initOnboarding(prefs) {
    const auth = document.getElementById('auth');
    const tab = auth.querySelector('[data-region-tab]');
    const panel = auth.querySelector('[data-region-panel]');
    const forms = auth.querySelector('[data-auth-forms]');
    const dialog = document.getElementById('language-dialog');
    bindDialog(dialog);
    let chosen = { ...prefs };

    function showPanel(open) {
        panel.hidden = !open;
        forms.hidden = open;
        tab.setAttribute('aria-selected', String(open));
    }

    function showValue() {
        const lang = chosen.locale && findLanguage(chosen.locale);
        auth.querySelector('[data-region-value]').textContent = lang
            ? `${t(`continent.${chosen.continent}`)} · ${lang.native}`
            : t('region.none');
    }

    const continents = panel.querySelector('[data-continents]');
    continents.replaceChildren(...CONTINENTS.map((c) => el('button', {
        class: 'continent', type: 'button', 'aria-pressed': String(c === chosen.continent),
        onclick: () => openLanguages(c),
    },
    el('span', { class: 'continent__name', text: t(`continent.${c}`) }),
    el('span', { class: 'continent__langs', text: [...new Set(languagesOf(c).map((l) => l.native.split(/ \(|（/)[0]))].slice(0, 4).join(', ') }))));

    function openLanguages(continent) {
        continents.querySelectorAll('.continent').forEach((b, i) => b.setAttribute('aria-pressed', String(CONTINENTS[i] === continent)));
        const list = dialog.querySelector('[data-languages]');
        list.replaceChildren(...languagesOf(continent).map((lang) => el('li', {},
            el('button', { class: 'language', type: 'button', onclick: () => choose(continent, lang.code) },
                el('span', { class: 'language__native', text: lang.native }),
                el('span', { class: 'language__note', text: [t('region.room', { room: roomName(lang.code) }), !TRANSLATED.includes(chatRoom(lang.code)) && t('region.soon')].filter(Boolean).join(' · ') })))));
        dialog.showModal();
    }

    async function choose(continent, code) {
        try {
            chosen = await api.saveInterfacePrefs({ continent, locale: code });
        } catch (err) {
            toast(errorMessage(err), 'error');
            return;
        }
        dialog.close();
        // The interface language changes: we reload in the right language.
        if (dictionaryOf(code) !== dictionaryOf(prefs.locale ?? 'fr')) {
            location.reload();
            return;
        }
        showValue();
        showPanel(false);
    }

    tab.addEventListener('click', () => showPanel(panel.hidden));
    showValue();
    showPanel(!prefs.locale);
}

const dictionaryOf = (code) => (TRANSLATED.includes(chatRoom(code)) ? chatRoom(code) : 'en');
