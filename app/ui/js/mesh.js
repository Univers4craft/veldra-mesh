/**
 * Page « Maillage » : la toile animée des Veldra connectés en ce moment.
 * Rien d'identifiant n'est affiché : chaque personne n'est qu'un point.
 * Les relais (Veldra installés sur un serveur, sans personne derrière) sont
 * des losanges, identifiés seulement par un numéro anonyme.
 * Un Veldra joint seulement par un relais Iroh (box fermée, CGNAT) est un
 * anneau : il est bien là, mais on ne le joint pas en direct.
 * Les liens relient chaque point à ses voisins les plus proches au sens de la
 * DHT (distance XOR des identifiants), comme le réseau le fait lui-même.
 * Disposition par d3-force (licence ISC) ; dessin sur un canvas.
 */
import { api } from './api.js';
import { t } from './i18n.js';
import { forceSimulation, forceLink, forceManyBody, forceCenter, forceCollide, forceX, forceY } from './vendor/d3-force.js';

const EVERY = 10_000;
const PICK = 14;
const calm = window.matchMedia('(prefers-reduced-motion: reduce)');

export function initMesh() {
    const view = document.querySelector('[data-view="maillage"]');
    const box = view.querySelector('[data-mesh-box]');
    const canvas = view.querySelector('[data-mesh-canvas]');
    const count = view.querySelector('[data-mesh-count]');
    const alone = view.querySelector('[data-mesh-alone]');
    const ctx = canvas.getContext('2d');
    const byId = new Map();
    let nodes = [];
    let links = [];
    let colors = {};
    let size = { w: 0, h: 0 };
    let timer = null;
    let frame = 0;
    let dragged = null;

    const sim = forceSimulation()
        .force('charge', forceManyBody().strength(-70).distanceMax(400))
        .force('link', forceLink().id((n) => n.id).distance(60).strength(0.25))
        .force('collide', forceCollide(9))
        .force('center', forceCenter())
        .force('x', forceX().strength(0.05))
        .force('y', forceY().strength(0.07))
        .alphaDecay(0.02)
        .stop();

    function readColors() {
        const css = getComputedStyle(view);
        const get = (name) => css.getPropertyValue(name).trim();
        colors = { node: get('--mesh-node'), me: get('--mesh-me'), relay: get('--mesh-relay'), link: get('--mesh-link'), pulse: get('--mesh-pulse') };
    }

    function resize() {
        const rect = box.getBoundingClientRect();
        const ratio = window.devicePixelRatio || 1;
        size = { w: rect.width, h: rect.height };
        canvas.width = Math.round(rect.width * ratio);
        canvas.height = Math.round(rect.height * ratio);
        ctx.setTransform(ratio, 0, 0, ratio, 0, 0);
        sim.force('center').x(size.w / 2).y(size.h / 2);
        sim.force('x').x(size.w / 2);
        sim.force('y').y(size.h / 2);
        sim.alpha(Math.max(sim.alpha(), 0.3));
    }

    /**
     * Les k voisins XOR les plus proches de chaque point, plus un anneau dans
     * l'ordre des identifiants pour que la toile reste d'un seul tenant.
     */
    function weave(list) {
        const k = list.length > 300 ? 1 : 2;
        const key = (id) => parseInt(id.replace(/^r/, '').slice(0, 8), 16) >>> 0;
        const seen = new Set();
        const out = [];
        const tie = (a, b) => {
            const pair = a.id < b.id ? `${a.id}|${b.id}` : `${b.id}|${a.id}`;
            if (a === b || seen.has(pair)) return;
            seen.add(pair);
            out.push({ source: a.id, target: b.id, phase: Math.random() });
        };
        const ring = [...list].sort((a, b) => key(a.id) - key(b.id));
        if (ring.length > 2) ring.forEach((a, i) => tie(a, ring[(i + 1) % ring.length]));
        else if (ring.length === 2) tie(ring[0], ring[1]);
        for (const a of list) {
            const near = list.filter((b) => b !== a)
                .map((b) => ({ b, d: (key(a.id) ^ key(b.id)) >>> 0 }))
                .sort((x, y) => x.d - y.d)
                .slice(0, k);
            for (const { b } of near) tie(a, b);
        }
        return out;
    }

    function update(ids, me, relays = new Set(), behind = new Set(), local = new Set()) {
        const next = [];
        for (const id of ids) {
            let node = byId.get(id);
            if (!node) {
                const angle = Math.random() * Math.PI * 2;
                node = { id, x: size.w / 2 + Math.cos(angle) * 40, y: size.h / 2 + Math.sin(angle) * 40, born: performance.now() };
                byId.set(id, node);
            }
            node.me = id === me;
            node.relay = relays.has(id);
            node.behind = behind.has(id);
            node.local = local.has(id);
            next.push(node);
        }
        const keep = new Set(ids);
        for (const id of byId.keys()) if (!keep.has(id)) byId.delete(id);
        const changed = next.length !== nodes.length || next.some((n, i) => n !== nodes[i]);
        nodes = next;
        if (changed) {
            links = weave(nodes);
            sim.nodes(nodes);
            sim.force('link').links(links);
            sim.alpha(0.6);
        }
        // Même nombre que « Veldra en ligne » (en-tête, Réseau) : les personnes
        // d'autres PC plus soi-même ; les relais (serveurs) à part.
        const relayCount = nodes.filter((n) => n.relay).length;
        const people = 1 + nodes.filter((n) => !n.me && !n.relay && !n.local).length;
        count.textContent = relayCount ? t('mesh.countRelays', { n: people, relays: relayCount }) : String(people);
        alone.hidden = nodes.length > 1;
    }

    async function refresh() {
        try {
            const me = (await api.messagingHeartbeat(true))?.me ?? 'me';
            const people = (await api.messagingPeople()).filter((p) => p.online && p.user !== me);
            const ids = people.map((p) => p.user);
            const behind = new Set(people.filter((p) => p.relayed).map((p) => p.user));
            const local = new Set(people.filter((p) => p.local).map((p) => p.user));
            // Relais : identifiants anonymes à part (préfixés pour ne jamais croiser un utilisateur).
            const relays = ((await api.meshRelays().catch(() => null))?.relais ?? []).map((id) => `r${id}`);
            readColors();
            update([me, ...new Set(ids), ...relays], me, new Set(relays), behind, local);
        } catch {
            /* service indisponible : nouvel essai au prochain tour */
        }
    }

    function draw(now) {
        sim.alphaTarget(calm.matches || dragged ? (dragged ? 0.3 : 0) : 0.015);
        if (sim.alpha() > sim.alphaMin() || dragged) sim.tick();
        ctx.clearRect(0, 0, size.w, size.h);
        ctx.lineWidth = 1;
        ctx.strokeStyle = colors.link;
        ctx.globalAlpha = 0.55;
        ctx.beginPath();
        for (const l of links) {
            ctx.moveTo(l.source.x, l.source.y);
            ctx.lineTo(l.target.x, l.target.y);
        }
        ctx.stroke();
        if (!calm.matches) {
            ctx.globalAlpha = 0.9;
            ctx.fillStyle = colors.pulse;
            for (const l of links) {
                const p = (now / 2600 + l.phase) % 1;
                dot(l.source.x + (l.target.x - l.source.x) * p, l.source.y + (l.target.y - l.source.y) * p, 1.6);
            }
        }
        for (const n of nodes) {
            const grow = Math.min((now - n.born) / 500, 1);
            const beat = calm.matches ? 0 : Math.sin(now / 700 + n.x / 50) * 0.6;
            const r = (n.me ? 8 : n.relay ? 7 : 5 + beat) * grow;
            ctx.fillStyle = n.me ? colors.me : n.relay ? colors.relay : colors.node;
            const shape = n.relay ? diamond : dot;
            ctx.globalAlpha = 0.18;
            shape(n.x, n.y, r * 2.4);
            ctx.globalAlpha = 1;
            if (n.behind && !n.me && !n.relay) ring(n.x, n.y, r);
            else shape(n.x, n.y, r);
        }
        ctx.globalAlpha = 1;
        frame = requestAnimationFrame(draw);
    }

    function dot(x, y, r) {
        ctx.beginPath();
        ctx.arc(x, y, Math.max(r, 0), 0, Math.PI * 2);
        ctx.fill();
    }

    function ring(x, y, r) {
        ctx.beginPath();
        ctx.arc(x, y, Math.max(r - 1, 0), 0, Math.PI * 2);
        ctx.lineWidth = 2;
        ctx.strokeStyle = ctx.fillStyle;
        ctx.stroke();
        ctx.lineWidth = 1;
    }

    function diamond(x, y, r) {
        const s = Math.max(r, 0) * 1.25;
        ctx.beginPath();
        ctx.moveTo(x, y - s);
        ctx.lineTo(x + s, y);
        ctx.lineTo(x, y + s);
        ctx.lineTo(x - s, y);
        ctx.closePath();
        ctx.fill();
    }

    function pointAt(event) {
        const rect = canvas.getBoundingClientRect();
        return { x: event.clientX - rect.left, y: event.clientY - rect.top };
    }

    function nodeAt({ x, y }) {
        let best = null;
        let bestD = PICK * PICK;
        for (const n of nodes) {
            const d = (n.x - x) ** 2 + (n.y - y) ** 2;
            if (d < bestD) { best = n; bestD = d; }
        }
        return best;
    }

    canvas.addEventListener('pointerdown', (event) => {
        dragged = nodeAt(pointAt(event));
        if (!dragged) return;
        canvas.setPointerCapture(event.pointerId);
        canvas.dataset.dragging = 'true';
        Object.assign(dragged, { fx: dragged.x, fy: dragged.y });
    });
    canvas.addEventListener('pointermove', (event) => {
        const p = pointAt(event);
        if (dragged) Object.assign(dragged, { fx: p.x, fy: p.y });
        else canvas.dataset.hover = nodeAt(p) ? 'true' : 'false';
    });
    const release = () => {
        if (!dragged) return;
        Object.assign(dragged, { fx: null, fy: null });
        dragged = null;
        delete canvas.dataset.dragging;
    };
    canvas.addEventListener('pointerup', release);
    canvas.addEventListener('pointercancel', release);

    new ResizeObserver(() => { if (!view.hidden) resize(); }).observe(box);

    document.addEventListener('view:show', (event) => {
        clearInterval(timer);
        cancelAnimationFrame(frame);
        if (event.detail !== 'maillage') return;
        readColors();
        resize();
        refresh();
        timer = setInterval(refresh, EVERY);
        frame = requestAnimationFrame(draw);
    });
}
