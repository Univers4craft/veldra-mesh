/**
 * Port fields (Settings › Network, Settings › Server).
 *
 * These are text fields, not `type="number"`: on Linux,
 * WebKitGTK crashed the app when a port was pasted into a
 * numeric field (feedback from a tester on Debian 13). The pasted text as
 * is is read here (spaces, line break, "host:port"…), and an
 * invalid port is never sent to the service.
 */

export const PORT_MIN = 1024;
export const PORT_MAX = 65535;

/**
 * Reads a typed or pasted port: "47813", "47 813", "47813⏎",
 * "192.168.1.10:47813"… Returns the number, or null if invalid
 * (empty, not a number, outside 1024–65535).
 */
export function parsePort(text) {
    let s = String(text ?? '').normalize('NFKC').replace(/[\s​-‍⁠﻿]/g, '');
    // Full pasted address ("host:port"): only the port matters.
    const colon = s.lastIndexOf(':');
    if (colon !== -1) s = s.slice(colon + 1);
    if (!/^\d{1,5}$/.test(s)) return null;
    const port = Number(s);
    return port >= PORT_MIN && port <= PORT_MAX ? port : null;
}

/** Attributes of a port field: text, numeric keyboard on touch. */
export const PORT_INPUT_ATTRS = {
    type: 'text',
    inputmode: 'numeric',
    autocomplete: 'off',
    spellcheck: 'false',
    maxlength: '64',
};

