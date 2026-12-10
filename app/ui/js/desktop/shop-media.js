/**
 * Shop files and thumbnails: base64 reading, 16/9 JPEG thumbnail
 * taken from an image, a video or a canvas.
 */

const THUMB_W = 480;
const THUMB_H = 270;
const QUALITY = 0.82;

/** Content of a file in base64 (without the `data:` header). */
export function readBase64(file) {
    return new Promise((resolve, reject) => {
        const reader = new FileReader();
        reader.onload = () => resolve(String(reader.result).split(',', 2)[1] ?? '');
        reader.onerror = () => reject(reader.error);
        reader.readAsDataURL(file);
    });
}

/** Thumbnail of an image or video already displayed. */
export async function sourcePreview(media) {
    if (!media) throw new Error('aperçu');
    if (media.tagName === 'VIDEO') await frameReady(media);
    else if (!media.complete) await new Promise((resolve, reject) => { media.onload = resolve; media.onerror = reject; });
    const w = media.videoWidth || media.naturalWidth;
    const h = media.videoHeight || media.naturalHeight;
    return draw((g) => cover(g, media, w, h));
}

/** Thumbnail of a canvas (animated scene). */
export function snapshot(canvas) {
    return draw((g) => cover(g, canvas, canvas.width, canvas.height));
}

/** Thumbnail of a software without a screenshot: its initial on the theme color. */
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
