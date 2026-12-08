/**
 * PBKDF2-HMAC-SHA256 en JavaScript simple, pour la page web du serveur :
 * servie en HTTP sur le réseau local, elle n'a pas WebCrypto (réservé aux
 * pages sécurisées). Même calcul que `veldra_core::compte_web`.
 */
const K = new Uint32Array([
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
]);
const INIT = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
const W = new Uint32Array(64);

/** Une compression : `h` (8 mots) mis à jour avec le bloc `w16` (16 mots). */
function compress(h, w16) {
    for (let i = 0; i < 16; i += 1) W[i] = w16[i];
    for (let i = 16; i < 64; i += 1) {
        const a = W[i - 15];
        const b = W[i - 2];
        const s0 = ((a >>> 7) | (a << 25)) ^ ((a >>> 18) | (a << 14)) ^ (a >>> 3);
        const s1 = ((b >>> 17) | (b << 15)) ^ ((b >>> 19) | (b << 13)) ^ (b >>> 10);
        W[i] = (W[i - 16] + s0 + W[i - 7] + s1) | 0;
    }
    let [a, b, c, d, e, f, g, hh] = h;
    for (let i = 0; i < 64; i += 1) {
        const S1 = ((e >>> 6) | (e << 26)) ^ ((e >>> 11) | (e << 21)) ^ ((e >>> 25) | (e << 7));
        const t1 = (hh + S1 + ((e & f) ^ (~e & g)) + K[i] + W[i]) | 0;
        const S0 = ((a >>> 2) | (a << 30)) ^ ((a >>> 13) | (a << 19)) ^ ((a >>> 22) | (a << 10));
        const t2 = (S0 + ((a & b) ^ (a & c) ^ (b & c))) | 0;
        hh = g; g = f; f = e; e = (d + t1) | 0; d = c; c = b; b = a; a = (t1 + t2) | 0;
    }
    h[0] = (h[0] + a) | 0; h[1] = (h[1] + b) | 0; h[2] = (h[2] + c) | 0; h[3] = (h[3] + d) | 0;
    h[4] = (h[4] + e) | 0; h[5] = (h[5] + f) | 0; h[6] = (h[6] + g) | 0; h[7] = (h[7] + hh) | 0;
}

/** SHA-256 d'octets quelconques, en partant de l'état `start` déjà nourri de `done` octets. */
function sha256(bytes, start = INIT, done = 0) {
    const h = start.slice();
    const total = done + bytes.length;
    const padded = new Uint8Array(((bytes.length + 9 + 63) >> 6) << 6);
    padded.set(bytes);
    padded[bytes.length] = 0x80;
    const bits = total * 8;
    const view = new DataView(padded.buffer);
    view.setUint32(padded.length - 8, Math.floor(bits / 2 ** 32));
    view.setUint32(padded.length - 4, bits >>> 0);
    const block = new Uint32Array(16);
    for (let off = 0; off < padded.length; off += 64) {
        for (let i = 0; i < 16; i += 1) block[i] = view.getUint32(off + i * 4);
        compress(h, block);
    }
    return h;
}

const toBytes = (words) => {
    const out = new Uint8Array(words.length * 4);
    const view = new DataView(out.buffer);
    words.forEach((w, i) => view.setUint32(i * 4, w >>> 0));
    return out;
};

/** États SHA-256 après le bloc ipad et le bloc opad de la clé. */
function pads(key) {
    let k = key;
    if (k.length > 64) k = toBytes(sha256(k));
    const block = new Uint8Array(64);
    block.set(k);
    const state = (xor) => {
        const h = INIT.slice();
        const view = new DataView(block.map((b) => b ^ xor).buffer);
        const w = new Uint32Array(16);
        for (let i = 0; i < 16; i += 1) w[i] = view.getUint32(i * 4);
        compress(h, w);
        return h;
    };
    return [state(0x36), state(0x5c)];
}

export function hmac(key, message) {
    const [inner, outer] = pads(key);
    return toBytes(sha256(toBytes(sha256(message, inner, 64)), outer, 64));
}

/**
 * PBKDF2 (32 octets). Les itérations ne font que des messages de 32
 * octets : un seul bloc rempli d'avance, deux compressions par tour.
 */
export async function pbkdf2(password, salt, iterations, onProgress) {
    const [inner, outer] = pads(password);
    const first = new Uint8Array(salt.length + 4);
    first.set(salt);
    first[salt.length + 3] = 1;
    const u0 = sha256(toBytes(sha256(first, inner, 64)), outer, 64);
    const out = u0.slice();
    // Bloc d'un message de 32 octets après 64 octets déjà hachés : 96 octets en tout.
    const block = new Uint32Array(16);
    block[8] = 0x80000000;
    block[15] = 96 * 8;
    let u = u0;
    for (let i = 1; i < iterations; i += 1) {
        for (let j = 0; j < 8; j += 1) block[j] = u[j];
        const h1 = inner.slice();
        compress(h1, block);
        for (let j = 0; j < 8; j += 1) block[j] = h1[j];
        const h2 = outer.slice();
        compress(h2, block);
        u = h2;
        for (let j = 0; j < 8; j += 1) out[j] ^= u[j];
        if (i % 20000 === 0) {
            onProgress?.(i / iterations);
            await new Promise((r) => { setTimeout(r, 0); });
        }
    }
    return toBytes(out);
}

export const hex = (bytes) => Array.from(bytes, (b) => b.toString(16).padStart(2, '0')).join('');
export const fromHex = (text) => new Uint8Array((text.match(/../g) ?? []).map((h) => Number.parseInt(h, 16)));
export const utf8 = (text) => new TextEncoder().encode(text);
