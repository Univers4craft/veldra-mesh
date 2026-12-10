/**
 * "Load more": during loading, the button gives way to an
 * animated panel that tells the current step. The first four steps are
 * those of the search on the service side (read by `api.catalogueStep`, see
 * `catalogue/steps.rs`); the fifth, the posters, is counted here.
 * Empty cards shimmer in place of the listings that are arriving.
 */
import { api } from './api.js';
import { locale, t } from './i18n.js';
import { el } from './ui.js';

/** Reading of the current step, every… */
const POLL_MS = 300;
/** Posters: the panel closes when nothing has arrived for… */
const IMAGES_IDLE_MS = 1500;
/** …or after at most (posters far from the screen will come on scroll). */
const IMAGES_MAX_MS = 8000;
const SVG = 'http://www.w3.org/2000/svg';
/** Nodes of the little mesh, one per step. */
const NODES = [[22, 6], [38, 16], [36, 34], [14, 38], [6, 20]];

function stepLabels() {
    return [
        t('cat.moreStep1'),
        t('cat.moreStep2'),
        t('cat.moreStep3'),
        t('cat.moreStep4'),
        t('cat.moreStep5'),
    ];
}

export function stepNow(index, page) {
    return [
        t('cat.moreNow1'),
        t('cat.moreNow2'),
        t('cat.moreNow3'),
        t('cat.moreNow4', { n: page }),
    ][index];
}

function meshIcon() {
    const svg = document.createElementNS(SVG, 'svg');
    svg.setAttribute('class', 'more-load__mesh');
    svg.setAttribute('viewBox', '0 0 44 44');
    svg.setAttribute('aria-hidden', 'true');
    const add = (name, attrs) => {
        const node = document.createElementNS(SVG, name);
        for (const [k, v] of Object.entries(attrs)) node.setAttribute(k, v);
        svg.append(node);
        return node;
    };
    const lines = NODES.map(([x1, y1], i) => {
        const [x2, y2] = NODES[(i + 1) % NODES.length];
        return add('line', { x1, y1, x2, y2 });
    });
    const dots = NODES.map(([cx, cy]) => add('circle', { cx, cy, r: 4.5 }));
    return { svg, lines, dots };
}

export const randomId = () => Array.from(crypto.getRandomValues(new Uint8Array(12)), (b) => b.toString(36).padStart(2, '0')).join('').slice(0, 20);

/**
 * `more`: the "Load more" button; `grid`: the card grid;
 * `onCancel`: called on cancel (the response will be ignored).
 */
export function moreProgress({ more, grid, page, onCancel }) {
    const labels = stepLabels();
    const mesh = meshIcon();
    const title = el('div', { class: 'more-load__title' });
    const now = el('div', { class: 'more-load__now' });
    const clock = el('span', { class: 'more-load__time' });
    const bar = el('div', { class: 'more-load__bar', 'aria-hidden': 'true' }, labels.map(() => el('span')));
    const items = labels.map((label) => el('li', {},
        el('span', { class: 'more-load__ico', 'aria-hidden': 'true' }),
        el('span', { text: label }),
        el('span', { class: 'more-load__dur' })));
    const cancel = el('button', { class: 'btn btn--ghost btn--sm more-load__cancel', type: 'button', text: t('cat.moreCancel') });
    const panel = el('div', { class: 'more-load', role: 'status', 'aria-live': 'polite', hidden: true },
        el('div', { class: 'more-load__head' }, mesh.svg, el('div', {}, title, now), clock),
        bar, el('ul', { class: 'more-load__steps' }, items), cancel);
    more.after(panel);

    const number = new Intl.NumberFormat(locale(), { minimumFractionDigits: 1, maximumFractionDigits: 1 });
    let run = null;

    function draw() {
        if (!run) return;
        const { step, durations } = run;
        mesh.dots.forEach((dot, i) => dot.setAttribute('class', i < step ? 'is-done' : i === step ? 'is-now' : ''));
        mesh.lines.forEach((line, i) => line.setAttribute('class', i < step ? 'is-done' : ''));
        [...bar.children].forEach((seg, i) => {
            seg.className = i < step ? 'is-done' : i === step ? 'is-now' : '';
            seg.style.setProperty('--fill', i === step ? `${run.fill}%` : '0%');
        });
        items.forEach((li, i) => {
            li.className = i < step ? 'is-done' : i === step ? 'is-now' : 'is-todo';
            li.querySelector('.more-load__dur').textContent =
                i < step && durations[i] !== undefined ? t('cat.moreSeconds', { n: number.format(durations[i] / 1000) }) : '';
        });
        const text = step < 4 ? stepNow(step, page)
            : t('cat.moreNow5', { n: run.images.loaded, total: run.images.total });
        now.replaceChildren(t('cat.moreStepOf', { n: step + 1, total: labels.length }), ' · ', el('b', { text }));
        clock.textContent = t('cat.moreSeconds', { n: Math.floor((Date.now() - run.started) / 1000) });
    }

    async function poll(current) {
        while (run === current && current.step < 4) {
            try {
                const a = await api.catalogueStep(current.id);
                if (run !== current) return;
                if (Number.isInteger(a?.etape) && a.etape < 4 && a.etape >= current.step) {
                    if (a.etape > current.step) current.fill = 10;
                    current.step = a.etape;
                    current.durations = a.durees_ms ?? current.durations;
                }
            } catch {
                /* service busy: keep the displayed step */
            }
            // The bar of the current step moves forward gently, without ever finishing.
            current.fill = Math.min(90, current.fill + (90 - current.fill) * 0.15);
            draw();
            await new Promise((done) => setTimeout(done, POLL_MS));
        }
    }

    function skeletons() {
        const columns = getComputedStyle(grid).gridTemplateColumns.split(' ').filter(Boolean).length || 5;
        return Array.from({ length: Math.min(columns, page) }, (_, i) => el('div', { class: 'card-skeleton', 'aria-hidden': 'true', style: `--delay: ${i * 90}ms` },
            el('div', { class: 'card-skeleton__poster' }),
            el('div', { class: 'card-skeleton__line' }),
            el('div', { class: 'card-skeleton__line card-skeleton__line--short' })));
    }

    function clearSkeletons() {
        grid.querySelectorAll('.card-skeleton').forEach((node) => node.remove());
    }

    function end() {
        if (!run) return;
        clearInterval(run.timer);
        run = null;
        clearSkeletons();
        panel.hidden = true;
    }

    cancel.addEventListener('click', () => {
        end();
        onCancel();
    });

    return {
        get active() { return Boolean(run); },
        /** Start of loading: returns the tracking number to attach to the search. */
        begin() {
            end();
            const current = { id: randomId(), step: 0, fill: 10, durations: [], started: Date.now(), images: { loaded: 0, total: 0 } };
            current.timer = setInterval(draw, 1000);
            run = current;
            title.textContent = t('cat.moreTitle', { n: page });
            more.hidden = true;
            grid.append(...skeletons());
            panel.hidden = false;
            draw();
            poll(current);
            return current.id;
        },
        /** The listings have arrived: the empty cards give way. */
        clearSkeletons,
        /**
         * Last step: the posters of the new cards. Ends when
         * they are there, when nothing arrives anymore, or after `IMAGES_MAX_MS`.
         */
        async images(cards) {
            const current = run;
            if (!current) return;
            try {
                const a = await api.catalogueStep(current.id);
                if (Array.isArray(a?.durees_ms)) current.durations = a.durees_ms;
            } catch {
                /* unknown durations: only the checked steps */
            }
            if (run !== current) return;
            const posters = cards.map((c) => c.querySelector('.poster[data-listing-id]')).filter(Boolean);
            const imagesStart = Date.now();
            current.step = 4;
            current.fill = 0;
            current.images.total = posters.length;
            let lastChange = Date.now();
            while (run === current) {
                const loaded = posters.filter((p) => p.querySelector('.poster__img')).length;
                if (loaded !== current.images.loaded) lastChange = Date.now();
                current.images.loaded = loaded;
                current.fill = posters.length ? (loaded / posters.length) * 100 : 100;
                draw();
                if (loaded >= posters.length || Date.now() - lastChange > IMAGES_IDLE_MS
                    || Date.now() - imagesStart > IMAGES_MAX_MS) break;
                await new Promise((done) => setTimeout(done, 200));
            }
            if (run === current) end();
        },
        end,
    };
}
