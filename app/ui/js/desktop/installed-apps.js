/**
 * Optional desktop apps (installed from the Shop):
 * reading the list and install or removal requests. The desktop
 * (home.js) listens to `desktop:install-app` and `desktop:remove-app` (detail:
 * the identifier), updates its state then emits `desktop:apps-changed`
 * (detail: the new list). The apps' data (notes,
 * events…) is never erased on removal.
 */
import { OPTIONAL_APPS } from './apps.js';
import { loadState } from './state.js';

export { OPTIONAL_APPS };

/** Identifiers of the optional apps installed on this PC. */
export function installedApps() {
    return [...loadState().installedApps];
}

export function installApp(id) {
    document.dispatchEvent(new CustomEvent('desktop:install-app', { detail: id }));
}

export function removeApp(id) {
    document.dispatchEvent(new CustomEvent('desktop:remove-app', { detail: id }));
}
