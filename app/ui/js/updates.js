/**
 * Mises à jour : source choisie (GitHub avec secours pair à pair, pair à pair
 * seul, ou désactivées), installation automatique ou non, état de la
 * version, bouton « Installer » quand une version vérifiée attend l'accord
 * de l'utilisateur, et partie « Créateur » (clé des lettres, contre-signature
 * de transition ; elle ne permet pas de publier).
 * Un bandeau propose de redémarrer quand le service a déjà été mis à jour.
 */
import { api } from './api.js';
import { locale, t } from './i18n.js';
import { el, errorMessage, setLoading, toast } from './ui.js';

const POLL = 5 * 60_000;
/** Vérification d'une nouvelle version installée, et délai après « Plus tard ». */
const PENDING_EVERY = 60_000;
const SNOOZE = 15 * 60_000;

/**
 * Nouvelle version installée pendant que la fenêtre tourne : on demande s'il
 * faut redémarrer, et on redemande toutes les 15 minutes après « Plus tard ».
 * Le bandeau reste affiché entre-temps.
 */
function watchPending(banner, restart) {
    const dialog = document.getElementById('update-dialog');
    let snoozedUntil = 0;
    dialog.querySelector('[data-update-now]').addEventListener('click', restart);
    dialog.querySelector('[data-update-later]').addEventListener('click', () => {
        snoozedUntil = Date.now() + SNOOZE;
        dialog.close();
    });
    // Échap vaut « Plus tard ».
    dialog.addEventListener('cancel', () => { snoozedUntil = Date.now() + SNOOZE; });

    async function check() {
        let state;
        try {
            state = await api.updatePending();
        } catch {
            return;
        }
        banner.hidden = !state.pending;
        if (state.pending && Date.now() >= snoozedUntil && !dialog.open) dialog.showModal();
    }
    setInterval(check, PENDING_EVERY);
    setTimeout(check, 5_000);
}

export function initUpdates() {
    const box = document.querySelector('[data-updates]');
    const banner = document.querySelector('[data-update-banner]');
    const restart = () => api.updateRestart().catch((err) => toast(errorMessage(err), 'error'));
    document.querySelector('[data-update-restart]').addEventListener('click', restart);
    watchPending(banner, restart);
    document.addEventListener('view:show', (e) => { if (e.detail === 'reglages') refresh(); });

    async function refresh() {
        let status;
        try {
            status = await api.updateStatus();
        } catch {
            return;
        }
        render(status);
    }

    function render(s) {
        const source = s.source ?? 'github';
        const latest = s.latest ?? s.github;
        // replaceChildren() écrirait « null » : on retire les parties absentes.
        box.replaceChildren(...[
            sourcePart(source),
            source === 'aucune' ? null : autoPart(s.auto),
            s.pending ? pendingPart(s.pending) : null,
            el('dl', { class: 'kv' },
                el('dt', { text: t('maj.current') }), el('dd', { text: versionLabel(s.build, s.commit) }),
                el('dt', { text: t('maj.latest') }), el('dd', { text: latest ? versionLabel(latest.build, latest.commit) : '—' }),
                !s.pending && latest?.notes ? el('dt', { text: t('maj.notes') }) : null,
                !s.pending && latest?.notes ? el('dd', { class: 'maj__latest-notes', text: latest.notes }) : null,
                el('dt', { text: t('maj.state') }), el('dd', { text: stateText(s) })),
            source === 'aucune' ? null : el('div', { class: 'row' }, button(t('maj.check'), async () => {
                await api.updateCheck();
                toast(t(source === 'github' ? 'maj.checkingGithub' : 'maj.checking'));
                setTimeout(refresh, 15_000);
            })),
            creatorPart(s),
        ].filter(Boolean));
    }

    /** Choix de la source : GitHub (par défaut, pair à pair en secours), pair à pair ou désactivées. */
    function sourcePart(current) {
        const choices = ['github', 'pair', 'aucune'].map((value) => {
            const input = el('input', { type: 'radio', name: 'maj-source', value });
            input.checked = value === current;
            input.addEventListener('change', async () => {
                try {
                    render(await api.updateSetSource(value));
                    if (value !== 'aucune') setTimeout(refresh, 15_000);
                } catch (err) {
                    toast(errorMessage(err), 'error');
                    refresh();
                }
            });
            return el('label', {}, input, el('span', { text: t(`maj.src.${value}`) }));
        });
        return el('div', { class: 'maj__source' },
            el('div', { class: 'setting' },
                el('span', { class: 'setting__label', text: t('maj.source') }),
                el('div', { class: 'segmented setting__control', role: 'radiogroup', 'aria-label': t('maj.source') }, ...choices)),
            el('p', { class: 'section__text', text: t(`maj.srcHelp.${current}`) }));
    }

    /** Installer sans demander : non par défaut. */
    function autoPart(auto) {
        const input = el('input', { type: 'checkbox' });
        input.checked = !!auto;
        input.addEventListener('change', async () => {
            try {
                render(await api.updateSetAuto(input.checked));
            } catch (err) {
                toast(errorMessage(err), 'error');
                refresh();
            }
        });
        return el('label', { class: 'field maj__auto' },
            el('span', { class: 'row' }, input, el('span', { class: 'field__label', text: t('maj.auto') })),
            el('span', { class: 'field__help', text: t('maj.autoHelp') }));
    }

    /** Version téléchargée et vérifiée qui attend le clic « Installer ». */
    function pendingPart(p) {
        return el('div', { class: 'card maj__pending' },
            el('h3', { class: 'section__title maj__title', text: t('maj.pendingTitle', { version: versionLabel(p.build, p.commit) }) }),
            p.notes ? el('p', { class: 'maj__latest-notes', text: p.notes }) : null,
            el('p', { class: 'section__text', text: t('maj.pendingHelp') }),
            el('div', { class: 'row' }, button(t('maj.install'), async () => {
                render(await api.updateInstall());
            }, 'btn--primary')));
    }

    function creatorPart(s) {
        const title = el('h3', { class: 'section__title maj__title', text: t('maj.creator') });
        if (s.creator) {
            const latest = s.latest;
            return el('div', { class: 'maj__creator' }, title,
                el('p', { class: 'section__text maj__ok', text: t('maj.youAreCreator') }),
                latest && !latest.legacy ? el('p', { class: 'section__text', text: t('maj.countersignHelp') }) : null,
                latest?.legacy ? el('p', { class: 'section__text', text: t('maj.countersigned') }) : null,
                el('div', { class: 'row' },
                    latest && !latest.legacy ? button(t('maj.countersign'), async () => {
                        render(await api.updateCountersign());
                        toast(t('maj.countersigned'));
                    }) : null,
                    button(t('maj.forget'), async () => { render(await api.updateForgetCreator()); })));
        }
        const input = el('input', { class: 'input', type: 'password', autocomplete: 'off', spellcheck: 'false', placeholder: t('maj.keyPlaceholder'), 'aria-label': t('maj.creator') });
        return el('div', { class: 'maj__creator' }, title,
            el('p', { class: 'section__text', text: t('maj.creatorHelp') }),
            el('div', { class: 'row' }, input, button(t('maj.iAmCreator'), async () => {
                const status = await api.updateSetCreator(input.value);
                input.value = '';
                toast(t('maj.recognized'));
                render(status);
            })));
    }

    return {
        start() {
            refresh();
            setInterval(refresh, POLL);
        },
    };
}

function button(label, action, kind = 'btn--ghost') {
    const b = el('button', { class: `btn ${kind} btn--sm`, type: 'button', text: label });
    b.addEventListener('click', async () => {
        setLoading(b, true);
        try {
            await action();
        } catch (err) {
            toast(errorMessage(err), 'error');
        } finally {
            setLoading(b, false);
        }
    });
    return b;
}

function versionLabel(build, commit) {
    if (!build) return t('maj.devBuild');
    const date = new Date(build * 1000).toLocaleString(locale(), { dateStyle: 'medium', timeStyle: 'short' });
    return commit ? `${date} · ${commit.slice(0, 7)}` : date;
}

function stateText(s) {
    if (s.source === 'aucune') return t('maj.disabled');
    if (!s.enabled) return t('maj.off');
    if (s.state === 'erreur') return `${t('maj.error')} ${s.message}`;
    if (s.state === 'telechargement' || s.state === 'installee' || s.state === 'prete') return s.message;
    if (!s.self_update) return t('maj.manual');
    return t('maj.upToDate');
}
