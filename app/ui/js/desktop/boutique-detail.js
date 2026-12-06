/**
 * Fiche d'un article de la Boutique : grand aperçu, auteur, description en
 * texte brut, et les actions (installer, appliquer, mettre à jour,
 * désinstaller, masquer). Un logiciel n'est que téléchargé : il n'y a
 * aucun bouton pour le lancer.
 */
import { api } from '../api.js';
import { t } from '../i18n.js';
import { el, errorMessage, formatBytes, formatDate, icon, toast } from '../ui.js';
import { fileUrl, formBadge, stateLabel, thumb } from './boutique-common.js';
import { parseScene, playScene } from './boutique-scene.js';
import { confirmPlugin, mountedPlugin, openButton, permissionList } from './boutique-plugins.js';

/** Remplace `root` par la fiche de `item` ; `back()` revient à la liste. */
export function buildDetail(root, item, { back, changed }) {
    const soft = item.form === 'logiciel';
    const plugin = item.form === 'plugin';
    const installed = item.etat === 'installe' || item.etat === 'maj';
    let stopScene = () => {};
    const leave = () => { stopScene(); back(); };

    const stage = el('div', { class: 'boutique-detail__stage' }, thumb(item, 'boutique-thumb--large'));
    if (installed && !soft && !plugin) showFile(stage);

    root.replaceChildren(el('article', { class: 'boutique-detail' },
        el('button', { class: 'btn btn--ghost btn--sm boutique-detail__back', type: 'button', onclick: leave },
            icon('chevron', 'icon--sm'), t('boutique.back')),
        stage,
        soft ? captures() : null,
        el('div', { class: 'boutique-detail__head' },
            el('h3', { class: 'boutique-detail__name', text: item.name }),
            formBadge(item.form),
            item.etat !== 'absent' && el('span', { class: `boutique-card__state boutique-card__state--${item.etat}`, text: stateLabel(item) })),
        el('p', { class: 'boutique-detail__by', text: t('boutique.byOn', { name: item.publisher_name, date: formatDate(item.published_at) }) }),
        facts(),
        item.description && el('p', { class: 'boutique-detail__desc', text: item.description }),
        item.tags?.length ? el('div', { class: 'boutique-detail__tags' }, item.tags.map((tag) => el('span', { class: 'boutique-tag', text: tag }))) : null,
        soft ? el('p', { class: 'boutique__warn boutique__warn--small' }, icon('shield', 'icon--sm'), t('boutique.soft.never')) : null,
        plugin && installed && item.revoked !== undefined ? el('p', { class: 'boutique__warn plugin-revoked' }, icon('shield', 'icon--sm'),
            t(item.revoked ? 'plugins.revoked' : 'plugins.revokedNoReason', { reason: item.revoked })) : null,
        plugin ? el('section', { class: 'boutique-detail__perms' },
            el('h4', { text: t('plugins.confirm.asks') }), permissionList(item.permissions),
            el('p', { class: 'boutique__warn boutique__warn--small' }, icon('shield', 'icon--sm'), t('plugins.reminder'))) : null,
        actions(),
        el('div', { class: 'boutique-detail__minor' },
            !soft && installed && autoToggle(),
            plugin && installed && item.etat === 'maj' && item.latest_revoked === undefined && el('span', { class: 'boutique-detail__note', text: t('plugins.updateNote') }),
            !item.mine && el('button', { class: 'btn btn--ghost btn--sm', type: 'button', text: t('boutique.hide'), onclick: () => run(api.boutiqueHide(item.id, true), leave) }),
            !item.mine && el('button', { class: 'btn btn--ghost btn--sm', type: 'button', text: t('boutique.hideAuthor', { name: item.publisher_name }), onclick: () => run(api.boutiqueHideAuthor(item.publisher, true), leave) }))));

    function facts() {
        const rows = [
            [t('boutique.fact.version'), (soft || plugin) && item.software_version ? `${item.software_version} (${item.version})` : String(item.version)],
            [t('boutique.fact.size'), soft ? null : formatBytes(item.package_size)],
            [t('boutique.fact.platforms'), soft && item.platforms?.length ? item.platforms.map((p) => t(`boutique.platform.${p}`)).join(', ') : null],
            [t('boutique.fact.sha'), soft ? item.content_sha256 : null],
        ].filter(([, value]) => value);
        return el('dl', { class: 'boutique-detail__facts' }, rows.flatMap(([k, v]) => [el('dt', { text: k }), el('dd', { class: k === t('boutique.fact.sha') ? 'boutique-detail__sha' : null, text: v })]));
    }

    function actions() {
        const bar = el('div', { class: 'boutique-detail__actions' });
        if (item.etat === 'telechargement') {
            bar.append(el('button', { class: 'btn btn--primary', type: 'button', disabled: true, text: t('boutique.state.downloading') }));
        } else if (!installed && item.latest_revoked !== undefined) {
            bar.append(el('button', { class: 'btn btn--primary', type: 'button', disabled: true, text: t('plugins.state.revoked') }));
        } else if (!installed) {
            bar.append(el('button', { class: 'btn btn--primary', type: 'button', onclick: () => install(false) },
                icon('download', 'icon--sm'), t(soft ? 'boutique.download' : 'boutique.install')));
        } else {
            if (item.etat === 'maj' && item.latest_revoked === undefined) bar.append(el('button', { class: 'btn btn--primary', type: 'button', text: t('boutique.update'), onclick: () => install(true) }));
            if (plugin && item.revoked === undefined) bar.append(openButton(mountedPlugin(item.id)) ?? '');
            if (!soft && !plugin) {
                bar.append(el('button', { class: `btn ${item.etat === 'maj' ? 'btn--ghost' : 'btn--primary'}`, type: 'button', onclick: apply },
                    icon('palette', 'icon--sm'), t('boutique.apply')));
            }
            if (!item.mine || plugin) {
                bar.append(el('button', { class: 'btn btn--ghost', type: 'button', onclick: () => run(api.boutiqueUninstall(item.id), () => { reloadPlugins(); changed(); }) },
                    icon('trash', 'icon--sm'), t(soft ? 'boutique.forget' : 'boutique.uninstall')));
            }
        }
        return bar;
    }

    /** Un plugin s'installe seulement après l'accord de l'utilisateur. */
    async function install(update) {
        if (plugin && !(await confirmPlugin(item, update))) return;
        run(api.boutiqueInstall(item.id), () => { reloadPlugins(); changed(); });
    }

    function reloadPlugins() {
        if (plugin) document.dispatchEvent(new CustomEvent('plugins:reload'));
    }

    function apply() {
        document.dispatchEvent(new CustomEvent('boutique:apply', { detail: item.id }));
        toast(t('boutique.applied', { name: item.name }));
    }

    /**
     * Mises à jour automatiques. Un plugin est en manuel par défaut ; s'il lit
     * vos données et parle à internet, il le reste toujours.
     */
    function autoToggle() {
        if (plugin && item.auto_locked) {
            return el('span', { class: 'boutique-detail__auto boutique-detail__auto--locked', title: t('plugins.autoLockedWhy') },
                icon('shield', 'icon--sm'), t('plugins.autoLocked'));
        }
        const box = el('input', { type: 'checkbox', checked: plugin ? item.auto === true : item.auto !== false });
        box.addEventListener('change', () => run(api.boutiqueAuto(item.id, box.checked), null, () => { box.checked = !box.checked; }));
        return el('label', { class: 'boutique-detail__auto', title: plugin ? t('plugins.autoWhy') : null }, box, el('span', { text: t('boutique.auto') }));
    }

    async function showFile(target) {
        if (item.form === 'scene') {
            const entry = (await api.boutiqueInstalled().catch(() => [])).find((i) => i.id === item.id);
            const spec = entry?.scene_json && parseScene(entry.scene_json);
            if (!spec) return;
            const canvas = el('canvas', { class: 'boutique-detail__media', 'aria-hidden': 'true' });
            target.replaceChildren(canvas);
            stopScene = playScene(canvas, spec, () => canvas.isConnected).stop;
            return;
        }
        const url = fileUrl(item.id);
        if (!url) return;
        const media = item.form === 'video'
            ? el('video', { class: 'boutique-detail__media', src: url, muted: true, loop: true, autoplay: true, playsinline: true })
            : el('img', { class: 'boutique-detail__media', src: url, alt: '' });
        if (media.tagName === 'VIDEO') media.muted = true;
        media.addEventListener('error', () => media.remove());
        target.replaceChildren(media);
    }

    function captures() {
        const count = item.screenshots?.length ?? 0;
        if (!count) return null;
        const strip = el('div', { class: 'boutique-detail__shots' });
        api.boutiqueCaptures(item.id).then(() => {
            for (let n = 0; n < count; n += 1) {
                const url = fileUrl(item.id, n);
                if (!url) continue;
                const img = el('img', { class: 'boutique-detail__shot', src: url, alt: t('boutique.shot', { n: n + 1 }), loading: 'lazy' });
                img.addEventListener('error', () => img.remove());
                strip.append(img);
            }
        }).catch(() => { /* captures pas encore reçues */ });
        return strip;
    }

    async function run(promise, after, failed) {
        try {
            await promise;
            after?.();
        } catch (err) {
            failed?.();
            toast(errorMessage(err), 'error');
        }
    }
}

