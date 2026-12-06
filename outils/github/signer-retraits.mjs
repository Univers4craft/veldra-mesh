// Signe la liste de retrait des plugins de la Boutique (lancé par le
// workflow « Retraits de plugins », dans l'étape protégée par la
// validation du créateur).
//
// Lit boutique/retraits.json ({ numero, plugins: [{ id, versions, raison }] }),
// la signe avec chaque clé privée donnée dans CLE_SIGNATURE_MAJ (les mêmes
// que pour les mises à jour) et écrit la liste signée. Chaque clé doit
// figurer dans signature-maj.pub, sinon rien n'est signé.
//
// Usage : CLE_SIGNATURE_MAJ=… node signer-retraits.mjs <retraits.json> <signature-maj.pub> <sortie>
//
// Les octets signés doivent être exactement ceux de serde_json côté Rust
// (crates/veldra-core/src/boutique/revocation.rs) : objets construits dans
// l'ordre des champs, JSON compact. Le test `signature_du_script_github`
// le vérifie.
import { createPrivateKey, createPublicKey, sign } from 'node:crypto';
import { readFileSync, writeFileSync } from 'node:fs';

const MAX_ENTRIES = 2000;
const MAX_REASON = 300;
const MAX_VERSIONS = 100;

const [input, pubFile, out] = process.argv.slice(2);
if (!input || !pubFile || !out) {
    console.error('usage : CLE_SIGNATURE_MAJ=… signer-retraits.mjs <retraits.json> <signature-maj.pub> <sortie>');
    process.exit(2);
}
const fail = (message) => {
    console.error(message);
    process.exit(1);
};

const isHex64 = (k) => /^[0-9a-fA-F]{64}$/.test(k);
const trusted = readFileSync(pubFile, 'utf8')
    .split('\n')
    .map((l) => l.split('#')[0].trim())
    .filter(isHex64)
    .map((k) => k.toLowerCase());
if (trusted.length === 0) fail(`${pubFile} : aucune clé de publication`);

const secrets = (process.env.CLE_SIGNATURE_MAJ ?? '').split(/\s+/).filter(Boolean);
if (secrets.length === 0) fail('CLE_SIGNATURE_MAJ vide : secret absent de l’environnement ?');

const keys = secrets.map((hex) => {
    if (!isHex64(hex)) fail('CLE_SIGNATURE_MAJ : clé mal formée');
    const der = Buffer.concat([Buffer.from('302e020100300506032b657004220420', 'hex'), Buffer.from(hex, 'hex')]);
    const privateKey = createPrivateKey({ key: der, format: 'der', type: 'pkcs8' });
    const spki = createPublicKey(privateKey).export({ format: 'der', type: 'spki' });
    const cle = spki.subarray(spki.length - 32).toString('hex');
    if (!trusted.includes(cle)) fail(`la clé ${cle} n'est pas dans ${pubFile}`);
    return { privateKey, cle };
});

const src = JSON.parse(readFileSync(input, 'utf8'));
if (!Number.isSafeInteger(src.numero) || src.numero < 1) fail('numero : entier positif attendu');
const list = src.plugins ?? [];
if (!Array.isArray(list) || list.length > MAX_ENTRIES) fail('plugins : liste attendue');

const body = {
    numero: src.numero,
    publiee_le: Number(process.env.DATE_PUBLICATION ?? Math.floor(Date.now() / 1000)),
    plugins: list.map((r, n) => {
        if (!/^[0-9a-f]{32}$/.test(r.id ?? '')) fail(`plugins[${n}].id : 32 caractères hexadécimaux en minuscules`);
        const versions = r.versions ?? [];
        if (!Array.isArray(versions) || versions.length > MAX_VERSIONS || !versions.every((v) => Number.isInteger(v) && v >= 0 && v <= 0xffffffff)) {
            fail(`plugins[${n}].versions : liste de numéros attendue`);
        }
        const raison = r.raison ?? '';
        if (typeof raison !== 'string' || Buffer.byteLength(raison) > MAX_REASON) fail(`plugins[${n}].raison : ${MAX_REASON} octets au plus`);
        return { id: r.id, versions, raison };
    }),
};
const bytes = Buffer.from(JSON.stringify(body), 'utf8');
const signatures = keys.map(({ privateKey, cle }) => ({ cle, sig: sign(null, bytes, privateKey).toString('hex') }));
writeFileSync(out, JSON.stringify({ body, signatures }, null, 2) + '\n');
console.log(`${out} : liste n° ${body.numero}, ${body.plugins.length} retrait(s), signée par ${signatures.map((s) => s.cle.slice(0, 12)).join(', ')}`);
