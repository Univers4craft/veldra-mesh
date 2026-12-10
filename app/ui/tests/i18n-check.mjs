// Checks that every interface text exists in French and English,
// and that the other languages (es, de, it, pt) have no unknown key nor
// lost `{placeholder}`. A key they lack is displayed in English: it is
// only counted.
// Run: node app/ui/tests/i18n-check.mjs
import { readFileSync, readdirSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, join } from 'node:path';

const ui = join(dirname(fileURLToPath(import.meta.url)), '..');
const { fr: frBase } = await import(join(ui, 'js/locales/fr.js'));
const { en: enBase } = await import(join(ui, 'js/locales/en.js'));
const { frHome } = await import(join(ui, 'js/locales/fr-home.js'));
const { enHome } = await import(join(ui, 'js/locales/en-home.js'));
const { frServer } = await import(join(ui, 'js/locales/fr-server.js'));
const { enServer } = await import(join(ui, 'js/locales/en-server.js'));
const { frTorznab } = await import(join(ui, 'js/locales/fr-torznab.js'));
const { enTorznab } = await import(join(ui, 'js/locales/en-torznab.js'));
const { frDestination } = await import(join(ui, 'js/locales/fr-destination.js'));
const { enDestination } = await import(join(ui, 'js/locales/en-destination.js'));
const { frWiki } = await import(join(ui, 'js/locales/fr-wiki.js'));
const { enWiki } = await import(join(ui, 'js/locales/en-wiki.js'));
const fr = { ...frBase, ...frHome, ...frServer, ...frTorznab, ...frDestination, ...frWiki };
const en = { ...enBase, ...enHome, ...enServer, ...enTorznab, ...enDestination, ...enWiki };

const html = readFileSync(join(ui, 'index.html'), 'utf8');
const htmlKeys = [...html.matchAll(/data-i18n(?:-placeholder|-title)?="([^"]+)"/g)].map((m) => m[1]);

const jsKeys = readdirSync(join(ui, 'js'), { recursive: true })
    .filter((f) => f.endsWith('.js') && !f.startsWith('locales'))
    .flatMap((f) => [...readFileSync(join(ui, 'js', f), 'utf8').matchAll(/\bt\('([^'$]+)'/g)].map((m) => m[1]));

const missing = [
    ...htmlKeys.filter((k) => !(k in en)).map((k) => `en (html): ${k}`),
    ...jsKeys.filter((k) => !(k in fr)).map((k) => `fr (js): ${k}`),
    ...Object.keys(fr).filter((k) => !(k in en)).map((k) => `en: ${k}`),
];
// Wiki: each article exists in both languages, under the same identifier.
const { articles: wikiFr } = await import(join(ui, 'js/wiki/fr.js'));
const { articles: wikiEn } = await import(join(ui, 'js/wiki/en.js'));
const wikiIds = (list) => list.map((a) => a.id).join(',');
if (wikiIds(wikiFr) !== wikiIds(wikiEn)) missing.push(`wiki: fr (${wikiIds(wikiFr)}) ≠ en (${wikiIds(wikiEn)})`);

// Other languages: same keys as English (or fewer), same placeholders.
const marks = (text) => [...text.matchAll(/\{(\w+)\}/g)].map((m) => m[1]).sort().join(',');
const partial = [];
for (const code of ['es', 'de', 'it', 'pt']) {
    const dict = (await import(join(ui, `js/locales/${code}.js`)))[code];
    for (const [key, text] of Object.entries(dict)) {
        if (!(key in en)) missing.push(`${code}: unknown key ${key}`);
        else if (marks(text) !== marks(en[key])) missing.push(`${code}: different placeholders in ${key}`);
    }
    const absent = Object.keys(en).filter((k) => !(k in dict)).length;
    if (absent) partial.push(`${code}: ${absent} key(s) still in English`);
}

if (missing.length) {
    console.error(`Missing translations:\n  ${missing.join('\n  ')}`);
    process.exit(1);
}
console.log(`OK: ${new Set(htmlKeys).size} HTML keys, ${Object.keys(fr).length} JS keys, ${Object.keys(en).length} English keys.`);
if (partial.length) console.log(`To translate: ${partial.join(', ')}.`);
