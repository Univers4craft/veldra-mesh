/**
 * Champs de port (Réglages › Réseau, Réglages › Serveur).
 *
 * Ce sont des champs texte, pas des `type="number"` : sous Linux,
 * WebKitGTK faisait planter l'application quand on collait un port dans un
 * champ numérique (retour d'un testeur sous Debian 13). Le texte collé tel
 * quel est lu ici (espaces, retour à la ligne, « hôte:port »…), et un port
 * invalide n'est jamais envoyé au service.
 */

export const PORT_MIN = 1024;
export const PORT_MAX = 65535;

/**
 * Lit un port tapé ou collé : « 47813 », « 47 813 », « 47813⏎ »,
 * « 192.168.1.10:47813 »… Renvoie le numéro, ou null s'il est invalide
 * (vide, pas un nombre, hors de 1024–65535).
 */
export function parsePort(text) {
    let s = String(text ?? '').normalize('NFKC').replace(/[\s​-‍⁠﻿]/g, '');
    // Adresse complète collée (« hôte:port ») : seul le port compte.
    const colon = s.lastIndexOf(':');
    if (colon !== -1) s = s.slice(colon + 1);
    if (!/^\d{1,5}$/.test(s)) return null;
    const port = Number(s);
    return port >= PORT_MIN && port <= PORT_MAX ? port : null;
}

/** Attributs d'un champ de port : texte, clavier numérique sur tactile. */
export const PORT_INPUT_ATTRS = {
    type: 'text',
    inputmode: 'numeric',
    autocomplete: 'off',
    spellcheck: 'false',
    maxlength: '64',
};

