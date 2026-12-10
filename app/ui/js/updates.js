/**
 * Updates: chosen source (GitHub with peer-to-peer fallback, peer-to-peer
 * only, or disabled), automatic installation or not, version
 * state, "Install" button when a verified version is waiting for the
 * user's approval, and "Creator" part (letters key, transition
 * countersignature; it does not allow publishing).
 * A banner offers to restart when the service has already been updated.
 */
import { api } from './api.js';
import { locale, t } from './i18n.js';
import { el, errorMessage, icon, setLoading, toast } from './ui.js';

const POLL = 5 * 60_000;
/** During a search, the state is reread every second. */
const CHECK_POLL = 1_000;
/** Beyond that (service silent), the search is considered failed. */
const CHECK_GIVE_UP = 3 * 60_000;
/** Check for a newly installed version, and delay after "Later". */
const PENDING_EVERY = 60_000;
const SNOOZE = 15 * 60_000;

/**
 * New version installed while the window is running: we ask whether
 * to restart, and ask again every 15 minutes after "Later".
 * The banner stays displayed in the meantime.
 */
function watchPending(banner, restart) {
    const dialog = document.getElementById('update-dialog');
    let snoozedUntil = 0;
    dialog.querySelector('[data-update-now]').addEventListener('click', restart);
    dialog.querySelector('[data-update-later]').addEventListener('click', () => {
        snoozedUntil = Date.now() + SNOOZE;
        dialog.close();
    });
    // Esc counts as "Later".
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

    /**
     * Search launched from this window: the result (up to date, new
     * version, error) is displayed in the status card as soon as it finishes.
     * `fresh` keeps this result highlighted for a few seconds.
     */
    let watching = null;
    let fresh = 0;
    let last = null;

    async function refresh() {
        let status;
        try {
            status = await api.updateStatus();
        } catch {
            return;
        }
        render(status);
        // Automatic search in progress on opening: we follow it too.
        if (status.checking && !watching) follow(status.checks);
    }

    /** Rereads the state every second until the end of the search `> since`. */
    function follow(since) {
        const started = Date.now();
        watching = setInterval(async () => {
            let s;
            try {
                s = await api.updateStatus();
            } catch {
                s = null;
            }
            const done = s && !s.checking && s.checks > since;
            const late = Date.now() - started > CHECK_GIVE_UP && s?.state !== 'telechargement';
            if (done || late) {
                clearInterval(watching);
                watching = null;
                fresh = Date.now();
                if (late && !done) s = { ...(s ?? last), checking: false, state: 'erreur', message: t('update.noAnswer') };
            }
            if (s) render(s);
        }, CHECK_POLL);
    }

    async function checkNow() {
        if (watching) return;
        const s = await api.updateCheck();
        // If the service has not yet counted the launched search, `checks`
        // is the old total: we wait for it to increase.
        render({ ...s, checking: true });
        follow(s.checks ?? 0);
    }

    function render(s) {
        last = s;
        const source = s.source ?? 'github';
        const latest = s.latest ?? s.github;
        // replaceChildren() would write "null": we remove the absent parts.
        box.replaceChildren(...[
            sourcePart(source),
            source === 'aucune' ? null : autoPart(s.auto),
            statusCard(s),
            el('dl', { class: 'kv' },
                el('dt', { text: t('update.current') }), el('dd', { text: versionLabel(s.build, s.commit) }),
                el('dt', { text: t('update.latest') }), el('dd', { text: latest ? versionLabel(latest.build, latest.commit) : '—' }),
                !s.pending && latest?.notes ? el('dt', { text: t('update.notes') }) : null,
                !s.pending && latest?.notes ? el('dd', { class: 'update__latest-notes', text: latest.notes }) : null),
            creatorPart(s),
        ].filter(Boolean));
    }

    /**
     * Status card: an icon, a clear sentence, a detail and the matching
     * action (search, retry, install). During the search,
     * the button spins and the card says what is happening.
     */
    function statusCard(s) {
        const view = cardView(s);
        const justDone = Date.now() - fresh < 6_000 && !s.checking;
        const card = el('div', {
            class: `update__status${justDone ? ' update__status--fresh' : ''}`,
            dataset: { tone: view.tone },
            role: 'status',
            'aria-live': 'polite',
        },
        el('span', { class: 'update__status-icon' }, view.spin ? el('span', { class: 'update__spinner' }) : icon(view.icon)),
        el('div', { class: 'update__status-text' },
            el('strong', { class: 'update__status-title', text: view.title }),
            view.detail ? el('span', { class: 'update__status-detail', text: view.detail }) : null,
            view.notes ? el('span', { class: 'update__status-notes update__latest-notes', text: view.notes }) : null));
        if (view.action) {
            const b = button(view.action.label, view.action.run, view.action.primary ? 'btn--primary' : 'btn--ghost');
            b.classList.add('update__status-action');
            if (view.spin) setLoading(b, true);
            card.append(b);
        }
        return card;
    }

    function cardView(s) {
        const source = s.source ?? 'github';
        const check = { label: t('update.check'), run: checkNow };
        if (source === 'aucune') return { tone: 'muted', icon: 'pause', title: t('update.disabled'), detail: t('update.srcHelp.aucune') };
        if (!s.enabled) return { tone: 'muted', icon: 'info', title: t('update.off') };
        if (s.state === 'installee') return { tone: 'accent', spin: true, title: s.message };
        if (s.state === 'telechargement') {
            return { tone: 'accent', spin: true, title: t('update.downloading'), detail: s.message, action: { label: t('update.checkingShort'), run: checkNow } };
        }
        if (s.checking) {
            const where = source === 'github' && !paused(s) ? 'update.checkingGithub' : 'update.checking';
            return { tone: 'accent', spin: true, title: t('update.checkingTitle'), detail: t(where), action: { label: t('update.checkingShort'), run: checkNow } };
        }
        if (s.pending) {
            return {
                tone: 'new',
                icon: 'download',
                title: t('update.newTitle'),
                detail: t('update.newDetail', { version: versionLabel(s.pending.build, s.pending.commit) }),
                notes: s.pending.notes,
                action: { label: t('update.install'), primary: true, run: async () => render(await api.updateInstall()) },
            };
        }
        if (s.state === 'erreur') {
            // GitHub silent but the other Veldra answered: it is only a warning.
            if (s.via === 'pair') {
                return { tone: 'warn', icon: 'alert', title: t('update.upToDateTitle'), detail: pauseText(s) || `${s.message} ${t('update.peersAnswered')}`, action: check };
            }
            return { tone: 'danger', icon: 'alert', title: t('update.failed'), detail: [s.message, pauseText(s)].filter(Boolean).join(' '), action: { label: t('update.retry'), run: checkNow } };
        }
        if (!s.self_update) return { tone: 'muted', icon: 'info', title: t('update.manualTitle'), detail: t('update.manual'), action: check };
        if (paused(s)) {
            return { tone: 'warn', icon: 'clock', title: t('update.upToDateTitle'), detail: pauseText(s), action: check };
        }
        return {
            tone: 'ok',
            icon: 'check-circle',
            title: t('update.upToDateTitle'),
            detail: s.checked_at ? t(viaKey(s), { when: ago(s.checked_at) }) : t('update.notChecked'),
            action: check,
        };
    }

    /** Source choice: GitHub (default, peer-to-peer as fallback), peer-to-peer or disabled. */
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
            return el('label', {}, input, el('span', { text: t(`update.src.${value}`) }));
        });
        return el('div', { class: 'update__source' },
            el('div', { class: 'setting' },
                el('span', { class: 'setting__label', text: t('update.source') }),
                el('div', { class: 'segmented setting__control', role: 'radiogroup', 'aria-label': t('update.source') }, ...choices)),
            el('p', { class: 'section__text', text: t(`update.srcHelp.${current}`) }));
    }

    /** Install without asking: no by default. */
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
        return el('label', { class: 'field update__auto' },
            el('span', { class: 'row' }, input, el('span', { class: 'field__label', text: t('update.auto') })),
            el('span', { class: 'field__help', text: t('update.autoHelp') }));
    }

    function creatorPart(s) {
        const title = el('h3', { class: 'section__title update__title', text: t('update.creator') });
        if (s.creator) {
            const latest = s.latest;
            return el('div', { class: 'update__creator' }, title,
                el('p', { class: 'section__text update__ok', text: t('update.youAreCreator') }),
                latest && !latest.legacy ? el('p', { class: 'section__text', text: t('update.countersignHelp') }) : null,
                latest?.legacy ? el('p', { class: 'section__text', text: t('update.countersigned') }) : null,
                el('div', { class: 'row' },
                    latest && !latest.legacy ? button(t('update.countersign'), async () => {
                        render(await api.updateCountersign());
                        toast(t('update.countersigned'));
                    }) : null,
                    button(t('update.forget'), async () => { render(await api.updateForgetCreator()); })));
        }
        const input = el('input', { class: 'input', type: 'password', autocomplete: 'off', spellcheck: 'false', placeholder: t('update.keyPlaceholder'), 'aria-label': t('update.creator') });
        return el('div', { class: 'update__creator' }, title,
            el('p', { class: 'section__text', text: t('update.creatorHelp') }),
            el('div', { class: 'row' }, input, button(t('update.iAmCreator'), async () => {
                const status = await api.updateSetCreator(input.value);
                input.value = '';
                toast(t('update.recognized'));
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
    if (!build) return t('update.devBuild');
    const date = new Date(build * 1000).toLocaleString(locale(), { dateStyle: 'medium', timeStyle: 'short' });
    return commit ? `${date} · ${commit.slice(0, 7)}` : date;
}

function paused(s) {
    return s.source === 'github' && s.github_pause_until > Date.now() / 1000;
}

/** "GitHub was not responding: automatic retry tomorrow at 11:20." */
function pauseText(s) {
    if (!paused(s)) return '';
    const at = new Date(s.github_pause_until * 1000);
    const sameDay = at.toDateString() === new Date().toDateString();
    const time = at.toLocaleTimeString(locale(), { hour: '2-digit', minute: '2-digit' });
    return t(sameDay ? 'update.pausedToday' : 'update.pausedTomorrow', { time });
}

function viaKey(s) {
    if (s.via === 'pair') return 'update.checkedPeers';
    if (s.via === 'github') return 'update.checkedGithub';
    return 'update.checkedAt';
}

/** "just now", "4 min ago", "2 h ago". */
function ago(at) {
    const secs = Math.max(0, Math.round(Date.now() / 1000 - at));
    if (secs < 60) return t('update.justNow');
    const rtf = new Intl.RelativeTimeFormat(locale(), { numeric: 'auto', style: 'short' });
    if (secs < 3600) return rtf.format(-Math.round(secs / 60), 'minute');
    if (secs < 86_400) return rtf.format(-Math.round(secs / 3600), 'hour');
    return rtf.format(-Math.round(secs / 86_400), 'day');
}
