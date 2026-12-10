/**
 * The scenes of the animated backgrounds (see `live-wallpaper.js`). Each scene
 * receives the size in CSS pixels and its palette [top background, bottom background,
 * links, upload, download], and returns `{ step(dt), draw(g) }`.
 */

const TAU = Math.PI * 2;
const rand = (a, b) => (b === undefined ? Math.random() * a : a + Math.random() * (b - a));
const pick = (list) => list[Math.floor(Math.random() * list.length)];
const clamp = (v, lo, hi) => Math.max(lo, Math.min(hi, v));

function background(g, w, h, c) {
    const grad = g.createLinearGradient(0, 0, w * 0.3, h);
    grad.addColorStop(0, c[0]);
    grad.addColorStop(1, c[1]);
    return (alpha = 1) => {
        g.globalAlpha = alpha;
        g.fillStyle = grad;
        g.fillRect(0, 0, w, h);
        g.globalAlpha = 1;
    };
}

function dot(g, x, y, r, color, alpha) {
    g.globalAlpha = alpha;
    g.fillStyle = color;
    g.beginPath();
    g.arc(x, y, r, 0, TAU);
    g.fill();
}

/** The swarm: peers that drift and send each other pieces. */
function essaim(w, h, c) {
    const n = clamp(Math.round((w * h) / 24_000), 16, 70);
    const reach = clamp(Math.sqrt((w * h) / n) * 1.6, 110, 230);
    const nodes = Array.from({ length: n }, () => ({
        x: rand(w), y: rand(h), vx: rand(-14, 14), vy: rand(-14, 14),
        r: rand(1.6, 3.4), glow: 0, seed: Math.random() < 0.3,
    }));
    const packets = [];
    let spawn = 0;
    let bg = null;
    const near = (a) => nodes.filter((b) => b !== a && Math.hypot(a.x - b.x, a.y - b.y) < reach);

    return {
        step(dt) {
            for (const p of nodes) {
                p.x += p.vx * dt;
                p.y += p.vy * dt;
                if (p.x < -20 || p.x > w + 20) p.vx *= -1;
                if (p.y < -20 || p.y > h + 20) p.vy *= -1;
                p.glow = Math.max(0, p.glow - dt * 1.2);
            }
            spawn -= dt;
            while (spawn < 0) {
                spawn += 0.05;
                if (packets.length > n * 1.5) break;
                const from = pick(nodes);
                const to = pick(near(from));
                if (to) packets.push({ from, to, t: 0, speed: rand(0.6, 1.2), color: from.seed ? c[3] : c[4] });
            }
            for (let i = packets.length - 1; i >= 0; i -= 1) {
                const p = packets[i];
                p.t += dt * p.speed;
                if (p.t < 1) continue;
                p.to.glow = 1;
                packets.splice(i, 1);
            }
        },
        draw(g) {
            bg ??= background(g, w, h, c);
            bg();
            g.strokeStyle = c[2];
            g.lineWidth = 1;
            for (let i = 0; i < n; i += 1) {
                for (let j = i + 1; j < n; j += 1) {
                    const a = nodes[i];
                    const b = nodes[j];
                    const d = Math.hypot(a.x - b.x, a.y - b.y);
                    if (d >= reach) continue;
                    g.globalAlpha = (1 - d / reach) * 0.35;
                    g.beginPath();
                    g.moveTo(a.x, a.y);
                    g.lineTo(b.x, b.y);
                    g.stroke();
                }
            }
            for (const p of packets) {
                const x = p.from.x + (p.to.x - p.from.x) * p.t;
                const y = p.from.y + (p.to.y - p.from.y) * p.t;
                dot(g, x, y, 7, p.color, 0.2);
                g.globalAlpha = 0.95;
                g.fillStyle = p.color;
                g.fillRect(x - 2, y - 2, 4, 4);
            }
            for (const p of nodes) {
                const color = p.seed ? c[3] : c[2];
                if (p.glow > 0) dot(g, p.x, p.y, p.r + 8 * p.glow, c[4], 0.25 * p.glow);
                dot(g, p.x, p.y, p.r, color, 0.9);
            }
            g.globalAlpha = 1;
        },
    };
}

/** The pieces: the map of a torrent filling up, piece by piece. */
function pieces(w, h, c) {
    const s = clamp(Math.min(w, h) / 20, 12, 30);
    const cols = Math.ceil(w / s);
    const rows = Math.ceil(h / s);
    const cells = Array.from({ length: cols * rows }, () => ({ owner: -1, lit: 0, wanted: false }));
    const colors = [c[3], c[4], c[2]];
    const peers = Array.from({ length: 6 }, (_, i) => {
        const side = i % 4;
        const at = rand(0.15, 0.85);
        return {
            x: side === 0 ? -s : side === 1 ? w + s : at * w,
            y: side === 2 ? -s : side === 3 ? h + s : at * h,
            color: i % colors.length,
        };
    });
    const flyers = [];
    const rate = (cols * rows) / 22;
    let filled = 0;
    let spawn = 0;
    let reset = -1;
    let bg = null;

    function center(i) {
        return { x: (i % cols) * s + s / 2, y: Math.floor(i / cols) * s + s / 2 };
    }

    return {
        step(dt) {
            for (const cell of cells) cell.lit = Math.max(0, cell.lit - dt * 0.8);
            if (reset >= 0) {
                reset += dt / 1.6;
                const edge = reset * (cols + rows);
                cells.forEach((cell, i) => {
                    if (cell.owner >= 0 && (i % cols) + Math.floor(i / cols) < edge) {
                        cell.owner = -1;
                        filled -= 1;
                    }
                });
                if (reset >= 1) reset = -1;
                return;
            }
            spawn -= dt;
            while (spawn < 0) {
                spawn += 1 / rate;
                for (let k = 0; k < 12; k += 1) {
                    const i = Math.floor(rand(cells.length));
                    if (cells[i].owner >= 0 || cells[i].wanted) continue;
                    const from = pick(peers);
                    cells[i].wanted = true;
                    flyers.push({ i, from, t: 0, speed: rand(0.7, 1.3) });
                    break;
                }
            }
            for (let k = flyers.length - 1; k >= 0; k -= 1) {
                const f = flyers[k];
                f.t += dt * f.speed;
                if (f.t < 1) continue;
                const cell = cells[f.i];
                cell.owner = f.from.color;
                cell.lit = 1;
                cell.wanted = false;
                filled += 1;
                flyers.splice(k, 1);
            }
            if (filled >= cells.length * 0.97 && flyers.length === 0) reset = 0;
        },
        draw(g) {
            bg ??= background(g, w, h, c);
            bg();
            const pad = Math.max(1.5, s * 0.12);
            cells.forEach((cell, i) => {
                const x = (i % cols) * s + pad;
                const y = Math.floor(i / cols) * s + pad;
                if (cell.owner < 0) {
                    g.globalAlpha = 0.07;
                    g.fillStyle = c[2];
                } else {
                    g.globalAlpha = 0.16 + 0.5 * cell.lit;
                    g.fillStyle = colors[cell.owner];
                }
                g.fillRect(x, y, s - 2 * pad, s - 2 * pad);
            });
            for (const f of flyers) {
                const to = center(f.i);
                const x = f.from.x + (to.x - f.from.x) * f.t;
                const y = f.from.y + (to.y - f.from.y) * f.t;
                const tail = Math.max(0, f.t - 0.08);
                g.globalAlpha = 0.5;
                g.strokeStyle = colors[f.from.color];
                g.lineWidth = 2;
                g.beginPath();
                g.moveTo(f.from.x + (to.x - f.from.x) * tail, f.from.y + (to.y - f.from.y) * tail);
                g.lineTo(x, y);
                g.stroke();
                g.globalAlpha = 0.95;
                g.fillStyle = colors[f.from.color];
                g.fillRect(x - s * 0.18, y - s * 0.18, s * 0.36, s * 0.36);
            }
            g.globalAlpha = 1;
        },
    };
}

/** The DHT: the ring of nodes, and searches that close in on their target. */
function dht(w, h, c) {
    const cx = w / 2;
    const cy = h / 2;
    const radius = Math.min(w, h) * 0.36;
    const angles = Array.from({ length: 72 }, () => rand(TAU)).sort((a, b) => a - b);
    const glow = angles.map(() => 0);
    const stars = Array.from({ length: clamp(Math.round((w * h) / 9000), 20, 160) }, () => ({ x: rand(w), y: rand(h), r: rand(0.4, 1.2) }));
    const lookups = [];
    let turn = 0;
    let spawn = 0;
    let bg = null;
    const gap = (a, b) => Math.abs(Math.atan2(Math.sin(a - b), Math.cos(a - b)));
    const at = (i) => ({ x: cx + Math.cos(angles[i] + turn) * radius, y: cy + Math.sin(angles[i] + turn) * radius });

    function route(target) {
        const path = [Math.floor(rand(angles.length))];
        for (let hop = 0; hop < 6; hop += 1) {
            const here = gap(angles[path.at(-1)], target);
            let best = -1;
            let score = Infinity;
            angles.forEach((a, i) => {
                const d = gap(a, target);
                const s = Math.abs(d - here / 3) + (d >= here ? Infinity : 0);
                if (s < score) { score = s; best = i; }
            });
            if (best < 0) break;
            path.push(best);
            if (gap(angles[best], target) < 0.06) break;
        }
        return path;
    }

    return {
        step(dt) {
            turn += dt * 0.025;
            glow.forEach((v, i) => { glow[i] = Math.max(0, v - dt * 0.9); });
            spawn -= dt;
            if (spawn < 0 && lookups.length < 4) {
                spawn = rand(0.8, 1.6);
                lookups.push({ path: route(rand(TAU)), hop: 0, t: 0, color: Math.random() < 0.5 ? c[3] : c[4], fade: 1 });
            }
            for (let k = lookups.length - 1; k >= 0; k -= 1) {
                const l = lookups[k];
                if (l.hop >= l.path.length - 1) {
                    l.fade -= dt * 0.8;
                    if (l.fade <= 0) lookups.splice(k, 1);
                    continue;
                }
                l.t += dt * 1.8;
                if (l.t < 1) continue;
                l.t = 0;
                l.hop += 1;
                glow[l.path[l.hop]] = 1;
            }
        },
        draw(g) {
            bg ??= background(g, w, h, c);
            bg();
            for (const s of stars) dot(g, s.x, s.y, s.r, c[2], 0.35);
            g.strokeStyle = c[2];
            g.lineWidth = 1;
            for (const k of [1, 0.66, 0.33]) {
                g.globalAlpha = 0.08;
                g.beginPath();
                g.arc(cx, cy, radius * k, 0, TAU);
                g.stroke();
            }
            for (const l of lookups) {
                g.strokeStyle = l.color;
                g.lineWidth = 1.5;
                const last = Math.min(l.hop + 1, l.path.length - 1);
                for (let i = 0; i < last; i += 1) {
                    const a = at(l.path[i]);
                    const b = at(l.path[i + 1]);
                    const part = i < l.hop ? 1 : l.t;
                    const mx = (a.x + b.x) / 2 * 0.6 + cx * 0.4;
                    const my = (a.y + b.y) / 2 * 0.6 + cy * 0.4;
                    g.globalAlpha = 0.6 * l.fade;
                    g.beginPath();
                    g.moveTo(a.x, a.y);
                    for (let t = 0.1; t <= part + 1e-6; t += 0.1) {
                        const u = 1 - t;
                        g.lineTo(u * u * a.x + 2 * u * t * mx + t * t * b.x, u * u * a.y + 2 * u * t * my + t * t * b.y);
                    }
                    g.stroke();
                }
            }
            angles.forEach((_, i) => {
                const p = at(i);
                if (glow[i] > 0) dot(g, p.x, p.y, 3 + 9 * glow[i], c[3], 0.3 * glow[i]);
                dot(g, p.x, p.y, 2.2, c[2], 0.85);
            });
            g.globalAlpha = 1;
        },
    };
}

/** The flows: pieces that leave and arrive, as light trails. */
function flux(w, h, c) {
    const lanes = Array.from({ length: 9 }, (_, i) => ({
        y0: h * ((i + 0.5) / 9) + rand(-h * 0.05, h * 0.05),
        y1: rand(h * 0.1, h * 0.9),
        phase: rand(TAU),
        swing: rand(0.08, 0.22) * h,
    }));
    const count = clamp(Math.round((w * h) / 5500), 60, 320);
    const parts = Array.from({ length: count }, () => ({
        lane: pick(lanes), t: rand(1), speed: rand(0.05, 0.13), up: Math.random() < 0.5, r: rand(0.8, 2),
    }));
    let time = 0;
    let bg = null;
    let first = true;

    function point(lane, t) {
        const sway = Math.sin(time * 0.4 + lane.phase) * lane.swing;
        const x0 = -40;
        const x3 = w + 40;
        const c1 = { x: w * 0.35, y: lane.y0 + sway };
        const c2 = { x: w * 0.65, y: lane.y1 - sway };
        const u = 1 - t;
        return {
            x: u * u * u * x0 + 3 * u * u * t * c1.x + 3 * u * t * t * c2.x + t * t * t * x3,
            y: u * u * u * lane.y0 + 3 * u * u * t * c1.y + 3 * u * t * t * c2.y + t * t * t * lane.y1,
        };
    }

    return {
        trails: true,
        step(dt) {
            time += dt;
            for (const p of parts) {
                p.t += dt * p.speed;
                if (p.t > 1) {
                    p.t -= 1;
                    p.lane = pick(lanes);
                }
            }
        },
        draw(g) {
            bg ??= background(g, w, h, c);
            bg(first ? 1 : 0.2);
            first = false;
            for (const p of parts) {
                const q = point(p.lane, p.up ? p.t : 1 - p.t);
                dot(g, q.x, q.y, p.r, p.up ? c[3] : c[4], 0.85);
            }
            g.globalAlpha = 1;
        },
    };
}

export const SCENES = { essaim, pieces, dht, flux };
