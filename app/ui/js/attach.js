/**
 * Attachments: preparation before sending and display in messages.
 *
 * An image is redrawn (1600 px at most) then recompressed as WebP or
 * JPEG: it falls under the allowed size and loses its metadata (location
 * of the shot, camera). A .torrent is checked by the service before
 * sending. Encryption is then done on the Rust side, with the message.
 */
import { api } from './api.js';
import { t } from './i18n.js';
import { el, errorMessage, formatBytes, icon, toast } from './ui.js';

const MAX_IMAGE = 400 * 1024;
const MAX_TORRENT = 512 * 1024;
const MAX_SIDE = 1600;
const TORRENT = 'application/x-bittorrent';

export function toBase64(bytes) {
    let binary = '';
    for (let i = 0; i < bytes.length; i += 0x8000) {
        binary += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
    }
    return btoa(binary);
}

/** Chosen file → { name, mime, data } ready to attach (or a readable error). */
export async function prepare(file) {
    if (file.name.toLowerCase().endsWith('.torrent') || file.type === TORRENT) {
        if (file.size > MAX_TORRENT) throw t('attach.torrentTooBig');
        const data = toBase64(new Uint8Array(await file.arrayBuffer()));
        const info = await api.torrentPreview(data);
        return { name: file.name, mime: TORRENT, data, label: `${info.name} · ${formatBytes(info.size)}` };
    }
    if (!file.type.startsWith('image/')) throw t('attach.badType');
    const blob = await shrink(file);
    const data = toBase64(new Uint8Array(await blob.arrayBuffer()));
    return { name: file.name.replace(/\.[^.]+$/, ''), mime: blob.type, data, label: `${file.name} · ${formatBytes(blob.size)}` };
}

async function shrink(file) {
    let bitmap;
    try {
        bitmap = await createImageBitmap(file);
    } catch {
        throw t('attach.badImage');
    }
    let side = MAX_SIDE;
    for (let attempt = 0; attempt < 6; attempt += 1) {
        const scale = Math.min(1, side / Math.max(bitmap.width, bitmap.height));
        const canvas = document.createElement('canvas');
        canvas.width = Math.max(1, Math.round(bitmap.width * scale));
        canvas.height = Math.max(1, Math.round(bitmap.height * scale));
        canvas.getContext('2d').drawImage(bitmap, 0, 0, canvas.width, canvas.height);
        for (const quality of [0.85, 0.7, 0.55]) {
            const blob = await encode(canvas, 'image/webp', quality) ?? await encode(canvas, 'image/jpeg', quality);
            const allowed = blob && ['image/webp', 'image/jpeg'].includes(blob.type);
            if (allowed && blob.size <= MAX_IMAGE) return blob;
            if (blob && !allowed) {
                const jpeg = await encode(canvas, 'image/jpeg', quality);
                if (jpeg && jpeg.size <= MAX_IMAGE) return jpeg;
            }
        }
        side = Math.round(side * 0.7);
    }
    throw t('attach.imageTooBig');
}

const encode = (canvas, type, quality) => new Promise((resolve) => canvas.toBlob(resolve, type, quality));

/** Already built elements, to avoid decoding an image again on every refresh. */
const built = new Map();

/** Display of a received attachment (already checked on the Rust side). */
export function attachmentNode(message) {
    const a = message.attachment;
    const key = `${message.id}:${a.data ? 'plein' : 'vide'}`;
    if (built.has(key)) return built.get(key);
    const node = a.kind === 'image' ? imageNode(a) : torrentNode(a);
    built.set(key, node);
    return node;
}

function imageNode(a) {
    if (!a.data) return el('p', { class: 'msg__file muted', text: t('attach.imageGone') });
    const img = el('img', { class: 'msg__image', src: `data:${a.mime};base64,${a.data}`, alt: a.name });
    img.addEventListener('click', () => img.classList.toggle('msg__image--large'));
    img.addEventListener('load', () => {
        const list = img.closest('.talk__list');
        if (list?.dataset.stick === 'true') list.scrollTop = list.scrollHeight;
    });
    return img;
}

function torrentNode(a) {
    const meta = el('span', { class: 'msg__file-meta', text: formatBytes(a.size) });
    const button = el('button', { class: 'btn btn--primary btn--sm', type: 'button', disabled: !a.data },
        icon('download', 'icon--sm'), el('span', { text: t('attach.download') }));
    const card = el('div', { class: 'msg__file' },
        icon('download', 'msg__file-icon'),
        el('span', { class: 'msg__file-name' }, el('strong', { text: a.name }), meta),
        button);
    if (!a.data) {
        meta.textContent = t('attach.torrentGone');
        return card;
    }
    let info = null;
    api.torrentPreview(a.data).then((i) => {
        info = i;
        meta.textContent = t('attach.torrentInfo', { name: i.name, size: formatBytes(i.size), files: i.files });
    }).catch((err) => {
        meta.textContent = errorMessage(err);
        button.disabled = true;
    });
    button.addEventListener('click', async () => {
        try {
            info ??= await api.torrentPreview(a.data);
            await api.torrentAdd(info.magnet);
            toast(t('dl.addedShort'));
            button.disabled = true;
        } catch (err) {
            toast(errorMessage(err), 'error');
        }
    });
    return card;
}
