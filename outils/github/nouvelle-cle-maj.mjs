// Crée une clé de publication des mises à jour (Ed25519), à faire une fois
// (ou pour changer de clé).
//
// - La clé publique s'affiche : elle va dans crates/veldra-core/signature-maj.pub.
// - La clé privée n'est jamais écrite sur le disque. Avec --gh, elle est
//   envoyée directement dans le secret CLE_SIGNATURE_MAJ de l'environnement
//   GitHub « CLE_SIGNATURE_MAJ » (gh connecté avec le droit d'écrire les secrets)
//   et ne s'affiche pas. Sans --gh, elle s'affiche une seule fois : la coller
//   dans GitHub (Settings › Environments › CLE_SIGNATURE_MAJ › Add secret), puis
//   fermer le terminal.
//
// Usage : node outils/github/nouvelle-cle-maj.mjs [--gh <propriétaire/dépôt>]
import { createPublicKey, createPrivateKey, randomBytes } from 'node:crypto';
import { spawnSync } from 'node:child_process';

const seed = randomBytes(32);
const der = Buffer.concat([Buffer.from('302e020100300506032b657004220420', 'hex'), seed]);
const spki = createPublicKey(createPrivateKey({ key: der, format: 'der', type: 'pkcs8' }))
    .export({ format: 'der', type: 'spki' });
const pub = spki.subarray(spki.length - 32).toString('hex');

console.log(`Clé publique (à ajouter dans crates/veldra-core/signature-maj.pub) :\n${pub}\n`);
const i = process.argv.indexOf('--gh');
if (i > 0) {
    const repo = process.argv[i + 1] ?? 'veldra-opensource/veldra-mesh';
    const r = spawnSync('gh', ['secret', 'set', 'CLE_SIGNATURE_MAJ', '--env', 'CLE_SIGNATURE_MAJ', '--repo', repo],
        { input: seed.toString('hex'), stdio: ['pipe', 'inherit', 'inherit'] });
    if (r.status !== 0) {
        console.error('gh a refusé : rien n’a été enregistré. Relancez sans --gh.');
        process.exit(1);
    }
    console.log('Clé privée enregistrée dans le secret CLE_SIGNATURE_MAJ (environnement « CLE_SIGNATURE_MAJ »).');
} else {
    console.log('Clé privée (secret CLE_SIGNATURE_MAJ, à coller dans GitHub puis à oublier) :');
    console.log(seed.toString('hex'));
}
seed.fill(0);
