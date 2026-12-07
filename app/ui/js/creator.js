/**
 * « Un mot au créateur » : un message anonyme, avec jusqu'à trois images,
 * que seul le détenteur de la clé de mise à jour peut lire. Sur son PC, un
 * second bouton ouvre les lettres reçues.
 */
import { api } from './api.js';
import { prepare } from './attach.js';
import { t } from './i18n.js';
import { bindDialog, el, errorMessage, formatDate, toast } from './ui.js';

const MAX_IMAGES = 3;
const INBOX_EVERY = 5 * 60_000;
/** Identifiants des lettres déjà lues sur ce PC (la clé du créateur n'y vit qu'à un endroit). */
const READ_KEY = 'veldra.creator.read';

export function initCreator() {
    const dialog = document.getElementById('creator-dialog');
    const form = dialog.querySelector('[data-creator-form]');
    const list = dialog.querySelector('[data-creator-images]');
    const picker = dialog.querySelector('[data-creator-file]');
    const send = dialog.querySelector('[data-creator-send]');
    bindDialog(dialog);
    let images = [];

    const showImages = () => {
        list.replaceChildren(...images.map((img, i) => el('span', { class: 'creator__thumb' },
            el('img', { src: `data:${img.mime};base64,${img.data}`, alt: '' }),
            el('button', {
                class: 'icon-btn creator__remove', type: 'button', 'aria-label': t('attach.remove'), text: '×',
                onclick: () => { images.splice(i, 1); showImages(); },
            }))));
        picker.closest('label').hidden = images.length >= MAX_IMAGES;
    };

    document.querySelector('[data-creator-write]').addEventListener('click', () => {
        form.reset();
        images = [];
        showImages();
        dialog.showModal();
    });

    picker.addEventListener('change', async () => {
        for (const file of [...picker.files].slice(0, MAX_IMAGES - images.length)) {
            try {
                const ready = await prepare(file);
                if (ready.mime.startsWith('image/')) images.push(ready);
            } catch (err) {
                toast(errorMessage(err), 'error');
            }
        }
        picker.value = '';
        showImages();
    });

    form.addEventListener('submit', async (event) => {
        event.preventDefault();
        const text = form.elements.text.value.trim();
        if (!text && images.length === 0) {
            form.elements.text.focus();
            return;
        }
        send.disabled = true;
        try {
            await api.creatorWrite(text, images.map(({ name, mime, data }) => ({ name, mime, data })));
            dialog.close();
            toast(t('creator.sent'));
        } catch (err) {
            toast(errorMessage(err), 'error');
        } finally {
            send.disabled = false;
        }
    });

    initInbox();
}

/** Lettres reçues : visibles seulement là où se trouve la clé du créateur. */
function initInbox() {
    const button = document.querySelector('[data-creator-inbox]');
    const count = button.querySelector('[data-creator-count]');
    const dialog = document.getElementById('creator-inbox-dialog');
    const notes = dialog.querySelector('[data-creator-notes]');
    bindDialog(dialog);
    let last = [];
    let read = loadRead();

    function showCount() {
        const unread = last.filter((note) => !read.has(note.id)).length;
        count.textContent = String(unread);
        count.hidden = unread === 0;
    }

    async function refresh() {
        try {
            const inbox = await api.creatorInbox();
            button.hidden = !inbox.creator;
            last = inbox.notes ?? [];
            // Oublie les lettres expirées pour que la liste des lues reste petite.
            const present = new Set(last.map((note) => note.id));
            if ([...read].some((id) => !present.has(id))) {
                read = new Set([...read].filter((id) => present.has(id)));
                saveRead(read);
            }
            showCount();
        } catch {
            /* service indisponible : nouvel essai au prochain tour */
        }
    }

    button.addEventListener('click', () => {
        notes.replaceChildren(...last.map((note) => noteNode(note, !read.has(note.id))));
        dialog.querySelector('[data-creator-empty]').hidden = last.length > 0;
        dialog.showModal();
        // Ouvrir la liste vaut lecture : la pastille disparaît.
        last.forEach((note) => read.add(note.id));
        saveRead(read);
        showCount();
        refresh();
    });
    document.addEventListener('view:show', (e) => { if (e.detail === 'messages') refresh(); });
    setInterval(refresh, INBOX_EVERY);
    refresh();
}

function loadRead() {
    try {
        const ids = JSON.parse(localStorage.getItem(READ_KEY) ?? '[]');
        return new Set(Array.isArray(ids) ? ids.filter((id) => typeof id === 'string') : []);
    } catch {
        return new Set();
    }
}

function saveRead(read) {
    try {
        localStorage.setItem(READ_KEY, JSON.stringify([...read]));
    } catch {
        /* stockage plein ou interdit : la pastille reviendra au prochain lancement */
    }
}

function noteNode(note, unread = false) {
    return el('li', { class: `creator-note card${unread ? ' creator-note--new' : ''}` },
        el('p', { class: 'creator-note__meta muted', text: t('creator.meta', { date: formatDate(note.at), build: note.version || '?' }) }),
        note.text && el('p', { class: 'creator-note__text', text: note.text }),
        note.images?.length > 0 && el('div', { class: 'creator__images' }, note.images
            .filter((img) => img.data && /^image\/(webp|jpeg|png)$/.test(img.mime))
            .map((img) => el('a', { class: 'creator__thumb creator__thumb--big', href: `data:${img.mime};base64,${img.data}`, target: '_blank', rel: 'noopener' },
                el('img', { src: `data:${img.mime};base64,${img.data}`, alt: img.name })))));
}
