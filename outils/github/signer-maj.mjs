// Signe la fiche de version des mises à jour (lancé par le workflow
// « Paquets », dans l'étape protégée par la validation du créateur).
//
// Lit les manifestes maj-<plateforme>.json écrits par manifeste-maj.mjs,
// en fait une seule fiche de version (même format que
// crates/veldra-core/src/release.rs), la signe avec chaque clé privée
// donnée dans CLE_SIGNATURE_MAJ (64 caractères hexadécimaux, séparées par
// des espaces) et écrit maj-signee.json. Chaque clé doit figurer dans
// signature-maj.pub, sinon rien n'est signé.
//
// Usage : CLE_SIGNATURE_MAJ=… node signer-maj.mjs <sortie> <signature-maj.pub>
//
// Les octets signés doivent être exactement ceux de serde_json côté Rust :
// objets construits dans l'ordre des champs de la structure, JSON compact.
// Le test `signature_du_script_github` (release.rs) le vérifie.
import { createPrivateKey, createPublicKey, sign } from 'node:crypto';
import { readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

const MAX_NOTES = 2000;
// Versions du serveur seul (workflow « Serveur ») : FICHE_SIGNEE=maj-serveur-signee.json.
const OUTPUT = process.env.FICHE_SIGNEE || 'maj-signee.json';
if (!/^maj-[a-z-]*signee\.json$/.test(OUTPUT)) {
    console.error(`FICHE_SIGNEE invalide : ${OUTPUT}`);
    process.exit(2);
}

const [out, pubFile] = process.argv.slice(2);
if (!out || !pubFile) {
    console.error('usage : CLE_SIGNATURE_MAJ=… signer-maj.mjs <sortie> <signature-maj.pub>');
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
if (secrets.length === 0) fail('CLE_SIGNATURE_MAJ vide : secret absent de l’environnement « publication » ?');

const keys = secrets.map((hex) => {
    if (!isHex64(hex)) fail('CLE_SIGNATURE_MAJ : clé mal formée');
    // Clé Ed25519 brute (32 octets) → PKCS#8.
    const der = Buffer.concat([Buffer.from('302e020100300506032b657004220420', 'hex'), Buffer.from(hex, 'hex')]);
    const privateKey = createPrivateKey({ key: der, format: 'der', type: 'pkcs8' });
    const spki = createPublicKey(privateKey).export({ format: 'der', type: 'spki' });
    const cle = spki.subarray(spki.length - 32).toString('hex');
    if (!trusted.includes(cle)) fail(`la clé ${cle} n'est pas dans ${pubFile}`);
    return { privateKey, cle };
});

const manifests = readdirSync(out)
    .filter((n) => /^maj-[a-z0-9_-]+\.json$/.test(n) && !n.endsWith('signee.json'))
    .sort()
    .map((n) => ({ platform: n.slice(4, -5), m: JSON.parse(readFileSync(join(out, n), 'utf8')) }));
if (manifests.length === 0) fail(`aucun manifeste maj-<plateforme>.json dans ${out}`);

const { build, commit, notes } = manifests[0].m;
for (const { platform, m } of manifests) {
    if (m.build !== build || m.commit !== commit) fail(`${platform} : version différente des autres`);
}

/** Coupe à `max` octets UTF-8 sans casser un caractère. */
function clip(text, max) {
    let s = text;
    while (Buffer.byteLength(s) > max) s = s.slice(0, -1);
    return s;
}

const body = {
    build,
    commit,
    published_at: Number(process.env.DATE_PUBLICATION ?? Math.floor(Date.now() / 1000)),
    notes: clip(notes ?? '', MAX_NOTES),
    packages: manifests.map(({ platform, m }) => ({
        platform,
        files: m.files.map((f) => ({ name: f.name, sha256: f.sha256, size: f.size })),
    })),
};
const bytes = Buffer.from(JSON.stringify(body), 'utf8');
const signatures = keys.map(({ privateKey, cle }) => ({ cle, sig: sign(null, bytes, privateKey).toString('hex') }));
const release = { body, signature: '', signatures };
writeFileSync(join(out, OUTPUT), JSON.stringify(release, null, 2) + '\n');
console.log(`${OUTPUT} : version ${build} (${commit}), ${body.packages.length} systèmes, signée par ${signatures.map((s) => s.cle.slice(0, 12)).join(', ')}`);
