/**
 * Réglages › Serveur : réglages du relais (place des fiches, débit, contenu
 * X, sources, ports, ressources, veille, mises à jour, et dossiers partagés
 * pour un conteneur Docker). Ils sont rangés dans plusieurs onglets
 * (`parts`), mais partent ensemble : la barre « N réglages modifiés ·
 * Appliquer au serveur » les envoie, et le serveur redémarre le relais.
 */
import { api } from '../api.js';
import { fillCategories } from '../catalogue.js';
import { t } from '../i18n.js';
import { el, errorMessage, formatBytes, icon, setLoading, toast } from '../ui.js';
import { field } from './connection.js';
import { diskSleepBlock } from './disk-sleep.js';
import { PORT_INPUT_ATTRS, PORT_MAX, PORT_MIN, parsePort } from '../port-field.js';

const GB = 1024;

export function relayConfigForm({ onApplied, onDirty }) {
    const cache = el('input', { class: 'input', type: 'number', min: '1', step: '1', inputmode: 'numeric' });
    const cacheHelp = el('span', { class: 'field__help' });
    const upload = el('input', { class: 'input', type: 'number', min: '0', step: '1', inputmode: 'numeric' });
    const toggle = () => el('input', { type: 'checkbox' });
    const adult = toggle();
    const archive = toggle();
    const peers = toggle();
    const upnp = toggle();
    const refresh = el('select', { class: 'input select' },
        ...['jour', 'semaine', 'mois'].map((v) => new Option(t(`srv.every.${v}`), v)));
    const port = () => el('input', { class: 'input', ...PORT_INPUT_ATTRS });
    const listingPort = port();
    const torrentPort = port();
    const dhtPort = port();
    const portsList = el('p', { class: 'field__help break' });
    const customList = el('ul', { class: 'source-list' });
    const customEmpty = el('p', { class: 'field__help', text: t('srv.customEmpty') });
    const newKind = el('select', { class: 'input select' },
        new Option(t('srv.kind.archive'), 'archive'), new Option(t('srv.kind.rss'), 'rss'));
    const newName = el('input', { class: 'input', placeholder: t('srv.customName') });
    const newValue = el('input', { class: 'input', placeholder: t('srv.customValue'), spellcheck: 'false' });
    const newCategory = el('select', { class: 'input select' });
    fillCategories(newCategory);
    const add = el('button', { class: 'btn btn--ghost btn--sm', type: 'button' }, icon('plus', 'icon--sm'), el('span', { text: t('srv.customAdd') }));
    // Conteneur Docker : sous-dossiers de /partages, à cocher.
    const sharesList = el('ul', { class: 'source-list' });
    const sharesEmpty = el('p', { class: 'field__help', text: t('srv.sharesEmpty') });
    const sharesBox = el('div', { class: 'srv-auth', hidden: true },
        el('h4', { class: 'srv-subtitle', text: t('srv.sharesTitle') }),
        el('p', { class: 'field__help', text: t('srv.sharesHelp') }),
        sharesList, sharesEmpty);
    const veille = diskSleepBlock();
    veille.now.addEventListener('click', async () => {
        try {
            await api.serverAction('seance');
            toast(t('srv.diskSleep.started'));
        } catch (err) {
            toast(errorMessage(err), 'error');
        }
    });
    // Mises à jour du serveur : automatiques (la nuit, ou dès qu'elles sortent).
    const updateAuto = el('input', { type: 'checkbox' });
    const updateWhen = el('select', { class: 'input select' },
        new Option(t('srv.update.night'), 'nuit'), new Option(t('srv.update.asap'), 'aussitot'));
    updateAuto.addEventListener('change', () => { updateWhen.disabled = !updateAuto.checked; });
    // Ressources : profil, ou valeurs choisies à la main (« perso »).
    const PROFILES = ['petit', 'normal', 'libre', 'perso'];
    const profile = el('div', { class: 'srv-options srv-options--4', role: 'radiogroup', 'aria-label': t('srv.res.title') },
        ...PROFILES.map((p) => el('label', { class: 'srv-option' },
            el('input', { type: 'radio', name: 'srv-res-profil', value: p }),
            el('span', { class: 'srv-option__title', text: t(`srv.res.${p}`) }),
            el('span', { class: 'srv-option__help', text: t(`srv.res.${p}Help`) }))));
    const numInput = (min, max) => el('input', { class: 'input', type: 'number', min: String(min), max: String(max), step: '1', inputmode: 'numeric' });
    const resMemory = numInput(0, 65536);
    const resCores = numInput(0, 64);
    const resTorrents = numInput(1, 50);
    const resPeers = numInput(20, 2000);
    const resUsage = el('p', { class: 'field__help' });
    const PRESETS = { petit: [512, 1, 3, 60], normal: [2048, 2, 8, 300], libre: [0, 0, 20, 1000] };
    const resInputs = [resMemory, resCores, resTorrents, resPeers];
    const chosenProfile = () => profile.querySelector('input:checked')?.value ?? 'normal';
    function showProfile() {
        const p = chosenProfile();
        const preset = PRESETS[p];
        resInputs.forEach((input, i) => {
            input.disabled = p !== 'perso';
            if (preset) input.value = String(preset[i]);
        });
    }
    profile.addEventListener('change', showProfile);
    const switchRow = (label, input, help) => el('label', { class: 'setting switch' },
        el('span', { class: 'setting__label', text: label }),
        help && el('span', { class: 'setting__help', text: help }),
        el('span', { class: 'setting__control' }, input));

    // Les réglages sont rangés dans plusieurs onglets ; ils partent ensemble
    // au serveur (« Appliquer », dans la barre des modifications).
    const parts = {
        garde: el('div', { class: 'srv-part' },
            el('div', { class: 'form form--inline' },
                el('label', { class: 'field' }, el('span', { class: 'field__label', text: `${t('srv.cache')} (${t('srv.gb')})` }), cache, cacheHelp),
                field(t('srv.upload'), upload)),
            switchRow(t('srv.peersSource'), peers, t('srv.peersHelp')),
            switchRow(t('srv.adult'), adult, t('srv.adultHelp'))),
        sources: el('div', { class: 'srv-part' },
            switchRow(t('srv.archive'), archive),
            el('div', { class: 'form form--inline' }, field(t('srv.refreshEvery'), refresh)),
            el('p', { class: 'field__label', text: t('srv.custom') }),
            customList, customEmpty,
            el('div', { class: 'form form--inline srv-new-source' }, newKind, newName, newValue, newCategory, add)),
        dossiers: sharesBox,
        ports: el('div', { class: 'srv-part' },
            switchRow(t('srv.upnp'), upnp, t('srv.upnpHelp')),
            el('div', { class: 'form form--inline' },
                field(t('srv.portListing'), listingPort), field(t('srv.portTorrent'), torrentPort), field(t('srv.portDht'), dhtPort)),
            portsList),
        ressources: el('div', { class: 'srv-part' },
            el('p', { class: 'field__help', text: t('srv.res.help') }),
            profile,
            el('div', { class: 'form form--inline srv-res__values' },
                field(t('srv.res.memory'), resMemory), field(t('srv.res.cores'), resCores),
                field(t('srv.res.torrents'), resTorrents), field(t('srv.res.peers'), resPeers)),
            resUsage),
        veille: veille.root,
        maj: el('div', { class: 'srv-part' },
            switchRow(t('srv.update.auto'), updateAuto, t('srv.update.autoHelp')),
            el('div', { class: 'form form--inline' }, field(t('srv.update.when'), updateWhen))),
    };

    let custom = [];
    /** Dossiers du conteneur : `{ folder, share, checkbox, category }`, ou null hors Docker. */
    let folders = null;

    function drawShares(state) {
        const existing = new Map((state.config.shares ?? []).map((sh) => [sh.path, sh]));
        folders = state.folders.map((folder) => {
            const share = existing.get(folder.path);
            const checkbox = el('input', { type: 'checkbox', checked: Boolean(share), 'aria-label': folder.name });
            const category = el('select', { class: 'input select', 'aria-label': t('srv.sharesCategory') });
            fillCategories(category, share?.category ?? 'film');
            return { folder, share, checkbox, category };
        });
        sharesEmpty.hidden = folders.length > 0;
        sharesList.replaceChildren(...folders.map(({ folder, checkbox, category }) => el('li', { class: 'source' },
            el('span', { class: 'source__name', text: folder.name }),
            el('span', { class: 'source__meta', text: folder.path }),
            el('span', { class: 'source__actions' }, category, el('label', { class: 'switch' }, checkbox)))));
    }

    const chosenShares = () => folders
        .filter((f) => f.checkbox.checked)
        .map((f) => ({ ...(f.share ?? { path: f.folder.path }), category: f.category.value }));

    function drawCustom() {
        customEmpty.hidden = custom.length > 0;
        customList.replaceChildren(...custom.map((s) => el('li', { class: 'source' },
            el('span', { class: 'source__name', text: s.name }),
            el('span', { class: 'source__meta', text: `${t(`srv.kind.${s.kind}`)} · ${s.value}` }),
            el('span', { class: 'source__actions' },
                el('label', { class: 'switch' }, el('input', {
                    type: 'checkbox', checked: s.enabled, 'aria-label': s.name,
                    onchange: (e) => { s.enabled = e.target.checked; },
                })),
                el('button', {
                    class: 'btn btn--ghost btn--sm', type: 'button', title: t('srv.remove'), 'aria-label': t('srv.remove'),
                    onclick: () => { custom = custom.filter((c) => c !== s); drawCustom(); },
                }, icon('trash', 'icon--sm'))))));
    }

    add.addEventListener('click', () => {
        const value = newValue.value.trim();
        if (!value) return;
        const used = new Set(custom.map((s) => s.id));
        let i = 1;
        while (used.has(`src${i}`)) i += 1;
        custom.push({
            id: `src${i}`, kind: newKind.value, name: newName.value.trim() || value, value,
            category: newCategory.value, enabled: true, shared: false, pseudo: '',
        });
        newName.value = '';
        newValue.value = '';
        drawCustom();
    });

    const showPorts = () => {
        portsList.textContent = t('srv.portsList', { list: `${listingPort.value}/tcp, ${torrentPort.value}/tcp, ${dhtPort.value}/udp` });
    };
    [listingPort, torrentPort, dhtPort].forEach((p) => p.addEventListener('input', showPorts));

    /** Réglages tels qu'à l'écran, ou null si un port est invalide. */
    function collect(strict) {
        const num = (input, def) => Number.parseInt(input.value, 10) || def;
        const ports = [listingPort, torrentPort, dhtPort].map((input) => {
            const p = parsePort(input.value);
            input.setAttribute('aria-invalid', String(p === null));
            if (p !== null) input.value = String(p);
            return p;
        });
        if (ports.includes(null)) {
            if (strict) toast(t('set.portInvalid', { min: PORT_MIN, max: PORT_MAX }), 'error');
            return null;
        }
        const [fiche, torrent, dht] = ports;
        return {
            cache_limit_mb: Math.max(1, num(cache, 1)) * GB,
            upload_limit_kib: Math.max(0, num(upload, 0)),
            keep_adult: adult.checked,
            archive_org: archive.checked,
            peers: peers.checked,
            refresh: refresh.value,
            custom: custom.map((c) => ({ ...c })),
            upnp: upnp.checked,
            fiche_port: fiche,
            torrent_port: torrent,
            dht_port: dht,
            veille: veille.value(),
            maj: { auto: updateAuto.checked, nuit: updateWhen.value === 'nuit' },
            ressources: {
                profil: chosenProfile(),
                memoire_mo: Math.max(0, num(resMemory, 0)),
                coeurs: Math.max(0, num(resCores, 0)),
                torrents: Math.max(1, num(resTorrents, 3)),
                connexions: Math.max(20, num(resPeers, 60)),
            },
            ...(folders ? { shares: chosenShares() } : {}),
        };
    }

    /** Nombre de réglages changés depuis le dernier remplissage. */
    function changes() {
        if (!saved) return 0;
        const now = collect(false);
        if (!now) return 1;
        return Object.keys(now).filter((k) => JSON.stringify(now[k]) !== JSON.stringify(saved[k])).length;
    }

    let saved = null;
    const notify = () => onDirty?.(changes());
    for (const part of Object.values(parts)) {
        part.addEventListener('input', notify);
        part.addEventListener('change', notify);
        part.addEventListener('click', (e) => { if (e.target.closest('button')) setTimeout(notify); });
    }

    async function apply(button) {
        const config = collect(true);
        if (!config) return false;
        setLoading(button, true);
        try {
            await api.serverConfig(config);
            saved = config;
            toast(t('srv.applied'));
            notify();
            onApplied();
            return true;
        } catch (err) {
            toast(errorMessage(err), 'error');
            return false;
        } finally {
            setLoading(button, false);
        }
    }

    /** `force` : remplace aussi les modifications pas encore appliquées. */
    function fill(state, force = false) {
        if (!force && changes() > 0) return;
        const c = state.config;
        cache.value = String(Math.max(1, Math.round(c.cache_limit_mb / GB)));
        cache.max = String(Math.max(1, Math.floor(state.cache_ceiling_mb / GB)));
        cacheHelp.textContent = t('srv.cacheHelp', { max: formatBytes(state.cache_ceiling_mb * 1024 * 1024) });
        upload.value = String(c.upload_limit_kib);
        adult.checked = c.keep_adult;
        archive.checked = c.archive_org;
        peers.checked = c.peers;
        refresh.value = c.refresh;
        upnp.checked = c.upnp;
        listingPort.value = String(c.fiche_port);
        torrentPort.value = String(c.torrent_port);
        dhtPort.value = String(c.dht_port);
        custom = c.custom.map((s) => ({ ...s }));
        drawCustom();
        sharesBox.hidden = !state.folders;
        if (state.folders) drawShares(state);
        else folders = null;
        veille.fill(c.veille, state.veille);
        const maj = c.maj ?? { auto: true, nuit: true };
        updateAuto.checked = maj.auto;
        updateWhen.value = maj.nuit ? 'nuit' : 'aussitot';
        updateWhen.disabled = !maj.auto;
        const r = c.ressources ?? { profil: 'normal', memoire_mo: 2048, coeurs: 2, torrents: 8, connexions: 300 };
        const radio = profile.querySelector(`input[value="${r.profil}"]`);
        if (radio) radio.checked = true;
        [resMemory.value, resCores.value, resTorrents.value, resPeers.value] = [r.memoire_mo, r.coeurs, r.torrents, r.connexions].map(String);
        showProfile();
        const rss = state.status?.memory_bytes;
        resUsage.hidden = !rss;
        if (rss) {
            resUsage.textContent = t('srv.res.usage', {
                used: formatBytes(rss),
                arch: state.platform ?? '',
            });
        }
        showPorts();
        saved = collect(false);
        notify();
    }

    let last = null;
    return {
        parts,
        apply,
        changes,
        fill: (state, force) => { last = state; fill(state, force); },
        reset: () => { if (last) fill(last, true); },
    };
}
