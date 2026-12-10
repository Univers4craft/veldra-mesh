/**
 * Fichiers et vignettes de la Boutique : lecture en base64, vignette 16/9
 * en JPEG tirée d'une image, d'une vidéo ou d'un canvas.
 */

const THUMB_W = 480;
const THUMB_H = 270;
const QUALITY = 0.82;

/** Contenu d'un fichier en base64 (sans l'en-tête `data:`). */
export function readBase64(file) {
    return new Promise((resolve, reject) => {
        const reader = new FileReader();
        reader.onload = () => resolve(String(reader.result).split(',', 2)[1] ?? '');
        reader.onerror = () => reject(reader.error);
        reader.readAsDataURL(file);
    });
}

/** Vignette d'une image ou d'une vidéo déjà affichée. */
export async function sourcePreview(media) {
    if (!media) throw new Error('aperçu');
    if (media.tagName === 'VIDEO') await frameReady(media);
    else if (!media.complete) await new Promise((resolve, reject) => { media.onload = resolve; media.onerror = reject; });
    const w = media.videoWidth || media.naturalWidth;
    const h = media.videoHeight || media.naturalHeight;
    return draw((g) => cover(g, media, w, h));
}

/** Vignette d'un canvas (scène animée). */
export function snapshot(canvas) {
    return draw((g) => cover(g, canvas, canvas.width, canvas.height));
}

/** Vignette d'un logiciel sans capture : son initiale sur la couleur du thème. */
export function tilePreview(name, probe) {
    const style = getComputedStyle(probe);
    const bg = style.getPropertyValue('--color-primary').trim() || '#4a5bd4';
    const fg = style.getPropertyValue('--color-on-solid').trim() || '#ffffff';
    return draw((g) => {
        g.fillStyle = bg;
        g.fillRect(0, 0, THUMB_W, THUMB_H);
        g.fillStyle = fg;
        g.font = '600 120px system-ui, sans-serif';
        g.textAlign = 'center';
        g.textBaseline = 'middle';
        g.fillText((name.trim()[0] ?? '?').toUpperCase(), THUMB_W / 2, THUMB_H / 2);
    });
}

function draw(paint) {
    const canvas = document.createElement('canvas');
    canvas.width = THUMB_W;
    canvas.height = THUMB_H;
    paint(canvas.getContext('2d'));
    return canvas.toDataURL('image/jpeg', QUALITY).split(',', 2)[1];
}

function cover(g, source, w, h) {
    const scale = Math.max(THUMB_W / w, THUMB_H / h);
    const dw = w * scale;
    const dh = h * scale;
    g.drawImage(source, (THUMB_W - dw) / 2, (THUMB_H - dh) / 2, dw, dh);
}

function frameReady(video) {
    if (video.readyState >= 2) return Promise.resolve();
    return new Promise((resolve, reject) => {
        video.addEventListener('loadeddata', () => resolve(), { once: true });
        video.addEventListener('error', () => reject(video.error), { once: true });
    });
}
