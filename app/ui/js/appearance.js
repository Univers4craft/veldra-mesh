/**
 * Applies the appearance settings on <html>: the CSS tokens do the rest
 * (tokens.css). "System" follows the system's light or dark theme.
 */
const dark = window.matchMedia('(prefers-color-scheme: dark)');
let current = null;

export function applyAppearance(appearance) {
    current = appearance;
    const root = document.documentElement;
    const theme = appearance.theme === 'systeme' ? (dark.matches ? 'sombre' : 'clair') : appearance.theme;
    root.dataset.theme = theme === 'clair' ? 'light' : 'dark';
    root.dataset.accent = appearance.accent;
    root.dataset.density = appearance.density;
    root.dataset.text = appearance.text_size;
    root.dataset.motion = appearance.animations ? 'on' : 'off';
}

dark.addEventListener('change', () => {
    if (current?.theme === 'systeme') applyAppearance(current);
});
