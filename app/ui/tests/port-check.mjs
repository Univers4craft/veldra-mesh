// Checks the reading of typed or pasted ports (Settings › Network and Server).
// Run: node app/ui/tests/port-check.mjs
import assert from 'node:assert/strict';
import { fileURLToPath } from 'node:url';
import { dirname, join } from 'node:path';

const ui = join(dirname(fileURLToPath(import.meta.url)), '..');
const { parsePort } = await import(join(ui, 'js/port-field.js'));

const ok = {
    '47813': 47813,
    ' 47813 ': 47813,
    '47813\n': 47813,
    '47813\r\n': 47813,
    '\t50000\t': 50000,
    '47 813': 47813,
    '47 813': 47813, // non-breaking space (copied from a web page)
    '47 813': 47813, // narrow non-breaking space (French-style numbers)
    '﻿47813': 47813, // byte order mark
    '４７８１３': 47813, // full-width digits
    '192.168.1.10:47813': 47813,
    '[::1]:50001': 50001,
    '1024': 1024,
    '65535': 65535,
    '01024': 1024,
};
for (const [text, port] of Object.entries(ok)) {
    assert.equal(parsePort(text), port, JSON.stringify(text));
}

const refused = ['', '   ', 'abc', '1023', '0', '-5', '65536', '70000', '99999999999999999999',
    '47813abc', '47.813', '47,813', '1e4', '0x1F90', 'NaN', 'Infinity', null, undefined];
for (const text of refused) {
    assert.equal(parsePort(text), null, JSON.stringify(text));
}

// Both pages no longer use a numeric field for the ports.
const { readFileSync } = await import('node:fs');
const html = readFileSync(join(ui, 'index.html'), 'utf8');
for (const name of ['torrent_port', 'fiche_port', 'dht_port']) {
    const tag = html.match(new RegExp(`<input[^>]*name="${name}"[^>]*>`))?.[0];
    assert.ok(tag, `field ${name} not found`);
    assert.ok(!tag.includes('type="number"'), `${name} must not be type="number"`);
}
const server = readFileSync(join(ui, 'js/server/config.js'), 'utf8');
assert.ok(!/max: '65535'/.test(server), 'Settings › Server: port is still a number field');

console.log('Ports: pasted values are read correctly.');
