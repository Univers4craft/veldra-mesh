// Veldra Mesh banner on a service's website ("Create my key"
// window). `window.VELDRA` (service, keys, texts, hand-off address) is set
// just before by the application. Nothing is sent anywhere: the keys only
// leave the page through the fictitious address intercepted by the application.
(() => {
    const cfg = window.VELDRA;
    if (!cfg) return;
    const host = location.hostname;
    if (host !== cfg.site && !host.endsWith(`.${cfg.site}`)) return;
    let refused = false;

    const textOf = (node) => (node.value || node.textContent || '').trim();

    /** Values next to a label ("Client ID", "API key"...). */
    function nearLabel(label, pattern) {
        const all = [...document.querySelectorAll('label, th, td, dt, dd, span, div, p, h2, h3, h4, strong, b')];
        for (const el of all) {
            if (el.children.length > 3 || !label.test(el.textContent || '')) continue;
            let scope = el;
            for (let up = 0; up < 4 && scope; up++, scope = scope.parentElement) {
                for (const candidate of scope.querySelectorAll('input, textarea, code, pre, td, dd, span, p, div')) {
                    const match = textOf(candidate).match(pattern);
                    if (match && match[0] === textOf(candidate)) return match[0];
                }
            }
        }
        return null;
    }

    /** "API key" column of a table (AcoustID applications page). */
    function tableColumn(header, pattern) {
        for (const table of document.querySelectorAll('table')) {
            const heads = [...table.querySelectorAll('th')];
            const col = heads.findIndex((th) => header.test(th.textContent || ''));
            if (col < 0) continue;
            for (const row of table.querySelectorAll('tbody tr')) {
                const cell = row.children[col];
                const match = cell && textOf(cell).match(pattern);
                if (match) return match[0];
            }
        }
        return null;
    }

    function firstMatch(pattern) {
        const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
        for (let node = walker.nextNode(); node; node = walker.nextNode()) {
            const match = node.nodeValue.match(pattern);
            if (match) return match[0];
        }
        for (const field of document.querySelectorAll('input, textarea')) {
            const match = (field.value || '').match(pattern);
            if (match) return match[0];
        }
        return null;
    }

    /** Keys visible on the page, by identifier. */
    const FINDERS = {
        tmdb: () => (location.pathname.startsWith('/settings/api')
            ? { tmdb: firstMatch(/\b[0-9a-f]{32}\b/) } : {}),
        acoustid: () => ({
            acoustid: tableColumn(/api\s*key|clé/i, /^[A-Za-z0-9]{6,40}$/)
                || nearLabel(/api\s*key/i, /^[A-Za-z0-9]{6,40}$/),
        }),
        igdb: () => ({
            igdb_client_id: nearLabel(/client\s*id|identifiant client/i, /^[a-z0-9]{20,64}$/),
            igdb_client_secret: nearLabel(/client\s*secret|secret client/i, /^[a-z0-9]{20,64}$/),
        }),
    };

    function build() {
        const style = document.createElement('style');
        style.textContent = cfg.style;
        const bar = document.createElement('div');
        bar.id = 'veldra-bandeau';
        const brand = document.createElement('span');
        brand.className = 'vb-marque';
        brand.textContent = cfg.texts.brand;
        const text = document.createElement('span');
        text.className = 'vb-texte';
        const goto = document.createElement('button');
        goto.className = 'vb-bouton';
        goto.type = 'button';
        goto.textContent = cfg.texts.goto;
        goto.onclick = () => { location.href = cfg.keyPage; };
        const fields = document.createElement('div');
        fields.className = 'vb-champs';
        const inputs = {};
        cfg.keys.forEach((key, i) => {
            const input = document.createElement('input');
            input.className = 'vb-champ';
            input.spellcheck = false;
            input.autocomplete = 'off';
            input.placeholder = i === 0 ? cfg.texts.paste : cfg.texts.secret;
            input.addEventListener('input', () => { input.dataset.edited = '1'; update(ui); });
            inputs[key] = input;
            fields.append(input);
        });
        const add = document.createElement('button');
        add.className = 'vb-bouton';
        add.type = 'button';
        add.textContent = cfg.texts.add;
        add.onclick = () => {
            const pairs = cfg.keys.map((k) => `${k}=${encodeURIComponent(inputs[k].value.trim())}`);
            location.href = cfg.handoff + pairs.join('&');
        };
        fields.append(add);
        bar.append(brand, text, goto, fields);
        document.documentElement.append(style, bar);
        const ui = { bar, text, goto, inputs, add };
        return ui;
    }

    function update(ui) {
        const found = (FINDERS[cfg.provider] || (() => ({})))();
        for (const key of cfg.keys) {
            const input = ui.inputs[key];
            if (found[key] && !input.dataset.edited) input.value = found[key];
        }
        const complete = cfg.keys.every((k) => ui.inputs[k].value.trim());
        const detected = cfg.keys.some((k) => found[k]);
        ui.add.disabled = !complete;
        ui.bar.dataset.etat = refused ? 'refusee' : complete ? 'trouvee' : 'attente';
        ui.text.textContent = refused ? cfg.texts.refused
            : detected ? cfg.texts.found
            : location.href.startsWith(cfg.keyPage) ? cfg.texts.request
            : cfg.texts.login;
        ui.goto.hidden = location.href.startsWith(cfg.keyPage);
    }

    function start() {
        const ui = build();
        window.veldraKeyRefused = () => { refused = true; update(ui); };
        update(ui);
        // The key page sometimes fills in after loading.
        setInterval(() => update(ui), 1500);
    }

    if (document.body) start();
    else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
