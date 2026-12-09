/**
 * Réglages › Serveur : bandeau du serveur piloté. Son nom, son état (en
 * marche, arrêté, injoignable, relais pas installé), sa version, et les
 * actions de tous les jours (ouvrir la page web, redémarrer, arrêter).
 * L'installation et la désinstallation passent aussi par ici, avec leur
 * avancement ; le bouton « Désinstaller » est rangé dans l'onglet Sécurité
 * (`uninstall`), à part.
 */
import { api } from '../api.js';
import { t } from '../i18n.js';
import { el, errorMessage, formatBytes, formatDuration, icon, setLoading, toast } from '../ui.js';

const JOB_POLL_MS = 1500;
export const TYPE_ICON = { linux: 'server', docker: 'package', nas: 'layers' };

export function relayHero({ onChanged, onEdit }) {
    const typeIcon = el('span', { class: 'srv-hero__icon' });
    const name = el('h3', { class: 'srv-hero__name' });
    const badges = el('span', { class: 'srv-hero__badges' });
    const sub = el('p', { class: 'srv-hero__sub' });
    const button = (key, iconName, kind = 'ghost') => el('button', { class: `btn btn--${kind} btn--sm`, type: 'button' },
        iconName && icon(iconName, 'icon--sm'), el('span', { text: t(key) }));
    const openWeb = button('srv.web.open', 'globe', 'primary');
    const update = button('srv.update', 'download');
    const start = button('srv.start', 'play');
    const stop = button('srv.stop', 'pause');
    const restart = button('srv.restart', 'refresh');
    const refresh = el('button', { class: 'btn btn--ghost btn--sm btn--icon', type: 'button', title: t('srv.refresh'), 'aria-label': t('srv.refresh') }, icon('refresh', 'icon--sm'));
    const edit = button('srv.edit', 'edit');
    const actions = el('div', { class: 'srv-hero__actions' }, openWeb, update, restart, start, stop, edit, refresh);

    const notice = el('p', { class: 'srv-hero__notice', hidden: true });
    const install = button('srv.install', 'download', 'primary');
    const installBox = el('div', { class: 'srv-hero__install', hidden: true },
        el('p', { class: 'field__help', text: t('srv.installHelp') }), el('div', { class: 'row' }, install));
    const progress = el('progress', { class: 'progress', max: '1', value: '0', hidden: true });
    const progressText = el('p', { class: 'field__help', hidden: true });
    const steps = el('ol', { class: 'srv-steps', hidden: true });
    const jobBox = el('div', { class: 'srv-hero__job', hidden: true }, progress, progressText, steps);

    const root = el('div', { class: 'srv-hero', hidden: true },
        el('div', { class: 'srv-hero__main' },
            typeIcon,
            el('div', { class: 'srv-hero__text' }, el('div', { class: 'srv-hero__title' }, name, badges), sub),
            actions),
        notice, installBox, jobBox);

    // Désinstallation, montrée dans l'onglet Sécurité.
    const uninstallButton = button('srv.uninstall', 'trash');
    uninstallButton.classList.add('btn--danger-ghost');
    const confirmBox = el('div', { class: 'alert alert--info srv-confirm', hidden: true },
        el('p', { text: t('srv.uninstallAsk') }),
        el('div', { class: 'row' },
            el('button', { class: 'btn btn--ghost btn--sm', type: 'button', text: t('srv.uninstallKeep'), onclick: () => runUninstall(false) }),
            el('button', { class: 'btn btn--danger btn--sm', type: 'button', text: t('srv.uninstallAll'), onclick: () => runUninstall(true) }),
            el('button', { class: 'btn btn--ghost btn--sm', type: 'button', text: t('srv.cancel'), onclick: () => { confirmBox.hidden = true; } })));
    const uninstall = el('div', { class: 'srv-danger__item' },
        el('div', { class: 'srv-danger__text' },
            el('strong', { text: t('srv.uninstallTitle') }),
            el('span', { text: t('srv.uninstallHelp') })),
        uninstallButton, confirmBox);

    let polling = null;
    let conn = null;

    install.addEventListener('click', () => startJob(install));
    update.addEventListener('click', () => startJob(update));
    refresh.addEventListener('click', () => onChanged());
    edit.addEventListener('click', () => onEdit?.(conn));
    uninstallButton.addEventListener('click', () => { confirmBox.hidden = false; });
    openWeb.addEventListener('click', async () => {
        setLoading(openWeb, true);
        try {
            await api.serveurWebOpen();
        } catch (err) {
            toast(errorMessage(err), 'error');
        } finally {
            setLoading(openWeb, false);
        }
    });
    for (const [b, action] of [[start, 'demarrer'], [stop, 'arreter'], [restart, 'redemarrer']]) {
        b.addEventListener('click', async () => {
            setLoading(b, true);
            try {
                await api.serveurAction(action);
                toast(t('srv.done'));
                onChanged();
            } catch (err) {
                toast(errorMessage(err), 'error');
            } finally {
                setLoading(b, false);
            }
        });
    }

    async function startJob(b) {
        setLoading(b, true);
        try {
            showJob((await api.serveurInstall()).job);
            watchJob();
        } catch (err) {
            toast(errorMessage(err), 'error');
        } finally {
            setLoading(b, false);
        }
    }

    async function runUninstall(withData) {
        confirmBox.hidden = true;
        try {
            showJob((await api.serveurUninstall(withData)).job);
            watchJob();
            root.scrollIntoView({ behavior: 'smooth', block: 'start' });
        } catch (err) {
            toast(errorMessage(err), 'error');
        }
    }

    function watchJob() {
        clearTimeout(polling);
        polling = setTimeout(async () => {
            let job = null;
            try {
                job = (await api.serveurJob()).job;
            } catch (err) {
                toast(errorMessage(err), 'error');
                return;
            }
            showJob(job);
            if (job?.running) {
                watchJob();
                return;
            }
            if (job?.ok) toast(t(job.kind === 'installation' ? 'srv.installed' : 'srv.uninstalled'));
            else if (job?.error) toast(t('srv.jobFailed', { error: job.error }), 'error');
            onChanged();
        }, JOB_POLL_MS);
    }

    function showJob(job) {
        const busy = Boolean(job?.running);
        [install, update, start, stop, restart, uninstallButton].forEach((b) => { b.disabled = busy; });
        jobBox.hidden = !job || (!busy && job.ok);
        steps.hidden = !job;
        if (!job) {
            progress.hidden = true;
            progressText.hidden = true;
            return;
        }
        const sending = busy && job.total > 0 && job.sent < job.total;
        progress.hidden = !sending;
        progressText.hidden = !sending;
        if (sending) {
            progress.value = job.sent / job.total;
            progressText.textContent = t('srv.sending', { sent: formatBytes(job.sent), total: formatBytes(job.total) });
        }
        const lines = job.steps.map((s) => el('li', { text: s }));
        if (job.error) lines.push(el('li', { class: 'srv-steps__error', text: job.error }));
        steps.replaceChildren(...lines);
    }

    const badge = (kind, text, dot = false) => el('span', { class: `badge badge--${kind}` },
        dot && el('span', { class: 'srv-dot' }), el('span', { text }));

    function where(c) {
        const host = c.host.includes(':') ? `[${c.host}]` : c.host;
        return c.kind === 'ssh'
            ? t('srv.whereSsh', { user: c.username, host, port: c.port })
            : t('srv.whereDirect', { host, port: c.port });
    }

    /**
     * `c` : connexion pilotée (ou null) ; `state` : état du relais, null
     * quand le serveur n'a pas répondu (`error`).
     */
    function show(c, state, error) {
        conn = c;
        root.hidden = !c;
        if (!c) return;
        root.dataset.type = c.type ?? 'linux';
        typeIcon.replaceChildren(icon(TYPE_ICON[c.type] ?? 'server'));
        name.textContent = c.name;
        const installed = Boolean(state?.installed);
        const docker = state?.mode === 'docker' || c.kind === 'direct';
        const active = state?.service === 'active';
        const st = state?.status;
        const parts = [];
        if (state?.platform) parts.push(state.platform);
        if (installed) {
            parts.push(docker ? t('srv.modeDocker') : state.mode === 'systeme' ? t('srv.modeSystem') : t('srv.modeUser', { user: state.user ?? c.username ?? '' }));
        }
        parts.push(where(c));
        if (st) parts.push(st.firewalled ? t('srv.reachNo') : t('srv.reachYes'));
        sub.textContent = parts.join(' · ');

        const list = [];
        if (error) list.push(badge('warning', t('srv.stateUnreachable')));
        else if (!state) list.push(badge('muted', t('srv.reading')));
        else if (!installed) list.push(badge('muted', t('srv.notInstalledShort')));
        else if (active) list.push(badge('success', st ? t('srv.runningFor', { time: formatDuration(st.uptime_secs) }) : t('srv.active'), true));
        else list.push(badge(state.service === 'failed' ? 'danger' : 'muted', t(state.service === 'failed' ? 'srv.failed' : 'srv.inactive')));
        const m = state?.maj;
        if (installed && (m?.serveur_version || state.commit)) {
            const version = m?.serveur_version ? t('srv.maj.server', { v: m.serveur_version }) : state.commit;
            const ready = m?.pending || (m?.serveur && m.serveur.build > m.build);
            list.push(badge(ready ? 'warning' : 'muted', `${version} · ${t(ready ? 'srv.maj.readyShort' : 'srv.upToDate')}`));
        }
        badges.replaceChildren(...list);

        notice.hidden = !error;
        notice.textContent = error ? t('srv.unreachable', { error }) : '';
        installBox.hidden = Boolean(error) || !state || installed;
        // Un serveur récent se met à jour tout seul (onglet Mises à jour) ;
        // « Mettre à jour » reste pour les anciens relais installés par SSH.
        const newer = !m?.relais && state?.local_build > state?.build;
        update.hidden = !installed || docker || Boolean(m?.relais) || !newer;
        openWeb.hidden = !installed || !state?.page_web;
        restart.hidden = !installed;
        start.hidden = !installed || active || docker;
        stop.hidden = !installed || !active || docker;
        edit.hidden = !error;
        uninstall.hidden = !installed || docker;
    }

    function hide() {
        clearTimeout(polling);
    }

    async function resumeJob() {
        try {
            const { job } = await api.serveurJob();
            showJob(job);
            if (job?.running) watchJob();
        } catch {
            // Rien en cours.
        }
    }

    return { root, uninstall, show, hide, resumeJob };
}
