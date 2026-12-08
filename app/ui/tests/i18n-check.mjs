// Vérifie que chaque texte de l'interface existe en français et en anglais,
// et que les autres langues (es, de, it, pt) n'ont pas de clé inconnue ni de
// `{marqueur}` perdu. Une clé qui leur manque s'affiche en anglais : elle est
// seulement comptée.
// Lancement : node app/ui/tests/i18n-check.mjs
import { readFileSync, readdirSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, join } from 'node:path';

const ui = join(dirname(fileURLToPath(import.meta.url)), '..');
const { fr: frBase } = await import(join(ui, 'js/locales/fr.js'));
const { en: enBase } = await import(join(ui, 'js/locales/en.js'));
const { frHome } = await import(join(ui, 'js/locales/fr-home.js'));
const { enHome } = await import(join(ui, 'js/locales/en-home.js'));
const { frServeur } = await import(join(ui, 'js/locales/fr-serveur.js'));
const { enServeur } = await import(join(ui, 'js/locales/en-serveur.js'));
const { frTorznab } = await import(join(ui, 'js/locales/fr-torznab.js'));
const { enTorznab } = await import(join(ui, 'js/locales/en-torznab.js'));
const { frDestination } = await import(join(ui, 'js/locales/fr-destination.js'));
const { enDestination } = await import(join(ui, 'js/locales/en-destination.js'));
const { frWiki } = await import(join(ui, 'js/locales/fr-wiki.js'));
const { enWiki } = await import(join(ui, 'js/locales/en-wiki.js'));
const fr = { ...frBase, ...frHome, ...frServeur, ...frTorznab, ...frDestination, ...frWiki };
const en = { ...enBase, ...enHome, ...enServeur, ...enTorznab, ...enDestination, ...enWiki };

const html = readFileSync(join(ui, 'index.html'), 'utf8');
const htmlKeys = [...html.matchAll(/data-i18n(?:-placeholder|-title)?="([^"]+)"/g)].map((m) => m[1]);

const jsKeys = readdirSync(join(ui, 'js'), { recursive: true })
    .filter((f) => f.endsWith('.js') && !f.startsWith('locales'))
    .flatMap((f) => [...readFileSync(join(ui, 'js', f), 'utf8').matchAll(/\bt\('([^'$]+)'/g)].map((m) => m[1]));

const missing = [
    ...htmlKeys.filter((k) => !(k in en)).map((k) => `en (html) : ${k}`),
    ...jsKeys.filter((k) => !(k in fr)).map((k) => `fr (js) : ${k}`),
    ...Object.keys(fr).filter((k) => !(k in en)).map((k) => `en : ${k}`),
];
// Wiki : chaque article existe dans les deux langues, sous le même identifiant.
const { articles: wikiFr } = await import(join(ui, 'js/wiki/fr.js'));
const { articles: wikiEn } = await import(join(ui, 'js/wiki/en.js'));
const wikiIds = (list) => list.map((a) => a.id).join(',');
if (wikiIds(wikiFr) !== wikiIds(wikiEn)) missing.push(`wiki : fr (${wikiIds(wikiFr)}) ≠ en (${wikiIds(wikiEn)})`);

// Autres langues : mêmes clés que l'anglais (ou moins), mêmes marqueurs.
const marks = (text) => [...text.matchAll(/\{(\w+)\}/g)].map((m) => m[1]).sort().join(',');
const partial = [];
for (const code of ['es', 'de', 'it', 'pt']) {
    const dict = (await import(join(ui, `js/locales/${code}.js`)))[code];
    for (const [key, text] of Object.entries(dict)) {
        if (!(key in en)) missing.push(`${code} : clé inconnue ${key}`);
        else if (marks(text) !== marks(en[key])) missing.push(`${code} : marqueurs différents dans ${key}`);
    }
    const absent = Object.keys(en).filter((k) => !(k in dict)).length;
    if (absent) partial.push(`${code} : ${absent} clé(s) encore en anglais`);
}

if (missing.length) {
    console.error(`Traductions manquantes :\n  ${missing.join('\n  ')}`);
    process.exit(1);
}
console.log(`OK : ${new Set(htmlKeys).size} clés HTML, ${Object.keys(fr).length} clés JS, ${Object.keys(en).length} clés anglaises.`);
if (partial.length) console.log(`À traduire : ${partial.join(', ')}.`);
