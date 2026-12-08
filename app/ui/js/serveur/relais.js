/**
 * Réglages › Serveur : état du relais, installation et mise à jour (avec
 * avancement), démarrage, arrêt, désinstallation et journal.
 */
import { api } from '../api.js';
import { t } from '../i18n.js';
import { el, errorMessage, formatBytes, formatCount, formatDuration, icon, setLoading, toast } from '../ui.js';

const JOB_POLL_MS = 1500;

export function relayPanel({ onChanged }) {
    const info = el('dl', { class: 'kv' });
    const notice = el('p', { class: 'section__text' });
    const progress = el('progress', { class: 'progress', max: '1', value: '0', hidden: true });
    const progressText = el('p', { class: 'field__help', hidden: true });
    const steps = el('ol', { class: 'srv-steps', hidden: true });
    const button = (key, iconName, kind = 'ghost') => el('button', { class: `btn btn--${kind} btn--sm`, type: 'button' },
        iconName && icon(iconName, 'icon--sm'), el('span', { text: t(key) }));
    const install = button('srv.install', 'download', 'primary');
    const update = button('srv.update', 'refresh', 'primary');
    const refresh = button('srv.refresh', 'refresh');
    const start = button('srv.start', 'play');
    const stop = button('srv.stop', 'pause');
    const restart = button('srv.restart', 'refresh');
    const uninstall = button('srv.uninstall', 'trash');
    const confirmBox = el('div', { class: 'alert alert--info srv-confirm', hidden: true },
        el('p', { text: t('srv.uninstallAsk') }),
        el('div', { class: 'row' },
            el('button', { class: 'btn btn--ghost btn--sm', type: 'button', text: t('srv.uninstallKeep'), onclick: () => runUninstall(false) }),
            el('button', { class: 'btn btn--danger btn--sm', type: 'button', text: t('srv.uninstallAll'), onclick: () => runUninstall(true) }),
            el('button', { class: 'btn btn--ghost btn--sm', type: 'button', text: t('srv.cancel'), onclick: () => { confirmBox.hidden = true; } })));
    const actions = el('div', { class: 'row' }, install, update, refresh, start, stop, restart, uninstall);
    const autoUpdate = el('p', { class: 'field__help', text: t('srv.autoUpdate'), hidden: true });
    const dockerUpdate = el('p', { class: 'field__help', text: t('srv.dockerUpdate'), hidden: true });
    const root = el('div', { class: 'section__group' },
        el('h3', { class: 'section__group-title', text: t('srv.relay') }),
        notice, info, autoUpdate, dockerUpdate, actions, confirmBox, progress, progressText, steps);

    let polling = null;

    install.addEventListener('click', () => startJob(install));
    update.addEventListener('click', () => startJob(update));
    refresh.addEventListener('click', () => onChanged());
    uninstall.addEventListener('click', () => { confirmBox.hidden = false; });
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
        [install, update, start, stop, restart, uninstall].forEach((b) => { b.disabled = busy; });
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

    /** Affiche l'état ; `state` vaut null quand le serveur n'a pas répondu. */
    function show(state, error) {
        const installed = Boolean(state?.installed);
        // Conteneur Docker : il se met à jour et s'arrête depuis le NAS.
        const docker = state?.mode === 'docker';
        install.hidden = !state || installed;
        for (const b of [update, start, stop, restart, uninstall]) b.hidden = !installed || (docker && b !== restart);
        // Un serveur récent se met à jour tout seul : le bloc « Mises à jour
        // du serveur » le dit ; ces deux lignes restent pour les anciens.
        const selfUpdating = Boolean(state?.maj?.relais);
        autoUpdate.hidden = !installed || docker || selfUpdating;
        dockerUpdate.hidden = !docker || selfUpdating;
        refresh.hidden = false;
        if (error) {
            notice.textContent = t('srv.unreachable', { error });
            info.replaceChildren();
            return;
        }
        if (!installed) {
            notice.textContent = `${t('srv.notInstalled')} ${t('srv.installHelp')}`;
            info.replaceChildren();
            return;
        }
        notice.textContent = '';
        const active = state.service === 'active';
        start.hidden = active || docker;
        stop.hidden = !active || docker;
        const st = state.status;
        const serverVersion = state.maj?.serveur_version;
        // Le serveur a ses propres versions : une appli plus récente n'est
        // plus une raison de le mettre à jour à la main (il se met à jour seul).
        const newer = !state.maj?.relais && state.local_build > state.build;
        const rss = st?.memory_bytes;
        const memLimit = state.config?.ressources?.memoire_mo;
        const rows = [
            [t('srv.state'), t(active ? 'srv.active' : state.service === 'failed' ? 'srv.failed' : 'srv.inactive')],
            [t('srv.version'), `${serverVersion ? t('srv.maj.server', { v: serverVersion }) : state.commit} · ${newer ? t(docker ? 'srv.dockerNewer' : 'srv.updateAvailable') : t('srv.upToDate')}`],
            [t('srv.mode'), docker ? t('srv.modeDocker') : state.mode === 'systeme' ? t('srv.modeSystem') : t('srv.modeUser', { user: state.user ?? '' })],
            st && [t('srv.uptime'), formatDuration(st.uptime_secs)],
            st && [t('srv.peers'), formatCount(st.peers)],
            st && [t('srv.nodes'), formatCount(st.dht_nodes)],
            st && [t('srv.reachable'), st.firewalled ? t('srv.no') : t('srv.yes')],
            [t('srv.fiches'), t('srv.fichesValue', { n: formatCount(state.fiches), peers: formatCount(state.fiches_pairs) })],
            rss > 0 && [t('srv.res.memoryRow'), memLimit
                ? t('srv.res.memoryOf', { used: formatBytes(rss), max: formatBytes(memLimit * 1024 * 1024) })
                : formatBytes(rss)],
            [t('srv.disk'), t('srv.diskValue', { used: formatBytes(state.data_bytes), free: formatBytes(state.disk_free ?? 0) })],
        ].filter(Boolean);
        info.replaceChildren(...rows.flatMap(([k, v]) => [el('dt', { text: k }), el('dd', { text: v })]));
        if (docker && state.folders) {
            const shared = state.config.shares?.length ?? 0;
            info.append(el('dt', { text: t('srv.shares') }), el('dd', { text: t('srv.sharesValue', { n: formatCount(shared), total: formatCount(state.folders.length) }) }));
        }
        update.classList.toggle('btn--primary', newer);
        update.classList.toggle('btn--ghost', !newer);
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

    return { root, show, hide, resumeJob };
}
