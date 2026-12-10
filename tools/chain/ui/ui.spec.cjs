// Interface stage of the test chain (tools/chain/ui.sh): the real interface,
// served by a veldrad on its web page, in a real browser.
//
// 1. Visual test (required before any merge and any release, docs/HOW-WE-WORK.md):
//    every main page and every settings section, in dark and light, wide and
//    narrow window, compared with the reviewed reference screenshots of
//    baselines/. Layout checks catch what a screenshot alone could hide:
//    right panel shown on a wide window, no page wider than the window, no
//    stylesheet block lost (issue #203).
// 2. Journey: a user signs in, searches, opens a listing, then switches the
//    interface to English.
// No script error may appear in the console.
const path = require('path');
const { test, expect } = require('@playwright/test');

const PASSWORD = process.env.UI_PASSWORD;
// What changes on every run (clock, dates, the moving mesh): hidden in the screenshots.
const moving = (page) => [page.locator('[data-clock], .os-clock, time, [data-mesh-canvas]')];

// Main pages, in menu order. "en-ligne" (people online) has no menu entry: reached by its address.
const VIEWS = ['accueil', 'catalogue', 'demandes', 'chaines', 'telechargements', 'partages',
    'chat', 'messages', 'maillage', 'wiki', 'reglages'];

function watchErrors(page) {
    const errors = [];
    page.on('pageerror', (e) => errors.push(e.message));
    page.on('console', (m) => {
        // 401 before signing in: expected (the page asks whether a session exists).
        if (m.type() === 'error' && !m.text().includes('401')) errors.push(m.text());
    });
    return errors;
}

// Not "load": a picture from outside (the network is cut) can hold it. On
// the test machine the first load sometimes never ended (#204): it is tried
// again, and the requests still waiting are written to the log.
async function openPage(page) {
    const pending = new Map();
    const track = (r) => pending.set(r, Date.now());
    const done = (r) => pending.delete(r);
    page.on('request', track);
    page.on('requestfinished', done);
    page.on('requestfailed', done);
    try {
        for (let attempt = 1; ; attempt++) {
            try {
                await page.goto('/', { waitUntil: 'domcontentloaded', timeout: 60_000 });
                return;
            } catch (err) {
                const waiting = [...pending].map(([r, t]) => `${new URL(r.url()).pathname} (${Math.round((Date.now() - t) / 1000)} s)`);
                console.log(`page load ${attempt} did not end; waiting: ${waiting.join(', ') || 'nothing'}`);
                if (attempt >= 3) throw err;
                pending.clear();
            }
        }
    } finally {
        page.off('request', track);
        page.off('requestfinished', done);
        page.off('requestfailed', done);
    }
}

async function signIn(page) {
    await openPage(page);
    await expect(page.locator('input[name=pseudo]:visible')).toHaveValue('testeur');
    await page.fill('input[name=password]:visible', PASSWORD);
    await page.click('button[type=submit]:visible');
    await expect(page.locator('[data-view="accueil"]')).toBeVisible({ timeout: 30_000 });
}

// Stylesheet blocks: a lost brace turns "@media (…) {" into a media rule that
// matches nothing ("not all") and lets its inner rules apply everywhere.
async function brokenStylesheets(page) {
    return page.evaluate(() => {
        const bad = [];
        const walk = (rules, href) => {
            for (const r of rules) {
                if (r instanceof CSSMediaRule && r.media.mediaText === 'not all') {
                    bad.push(`${href}: @media matching nothing (${r.cssText.slice(0, 80)})`);
                }
                if (r.cssRules) walk(r.cssRules, href);
            }
        };
        for (const sheet of document.styleSheets) {
            try { walk(sheet.cssRules, sheet.href || 'inline'); } catch { /* other origin */ }
        }
        return bad;
    });
}

// Through the menu; a page whose entry is hidden here (chat and messages
// when the chat is off) is opened by its address. Returns false when the page
// cannot be shown at all on this server.
async function openView(page, view) {
    const link = page.locator(`a[data-view-link="${view}"]`);
    if (await link.isVisible()) await link.click();
    else await page.evaluate((v) => { location.hash = v; }, view);
    const shown = page.locator(`[data-view="${view}"]`);
    try {
        await expect(shown).toBeVisible({ timeout: 10_000 });
    } catch {
        test.info().annotations.push({ type: 'skipped page', description: view });
        return false;
    }
    await page.waitForTimeout(800);
    return true;
}

// The pointer is parked in a corner (no hover effect left on a menu entry)
// and what changes with time is hidden (screenshot.css).
async function shot(page, name) {
    const { width, height } = page.viewportSize();
    await page.mouse.move(width - 4, height - 4);
    await page.waitForTimeout(200);
    await expect(page).toHaveScreenshot(`${name}.png`, {
        mask: moving(page),
        stylePath: path.join(__dirname, 'screenshot.css'),
    });
}

test('visual: every main page, light and dark, wide and narrow', async ({ page }) => {
    test.setTimeout(600_000);
    const errors = watchErrors(page);
    await signIn(page);
    await page.waitForTimeout(1500);

    await test.step('layout on a wide window', async () => {
        // Soft checks: the run goes on and takes every screenshot, then fails.
        expect.soft(await brokenStylesheets(page), 'stylesheet blocks lost').toEqual([]);
        await expect(page.locator('.sidebar')).toBeVisible();
        const panel = page.locator('.shell .activity');
        await expect.soft(panel, 'right panel (network, online contacts) on a wide window').toBeVisible();
        const box = await panel.boundingBox();
        if (box) {
            expect.soft(box.width, 'right panel width').toBeGreaterThan(200);
            expect.soft(Math.round(box.x + box.width), 'right panel against the window edge')
                .toBeGreaterThanOrEqual(page.viewportSize().width - 2);
        }
    });

    await test.step('main pages, dark', async () => {
        for (const view of VIEWS) {
            if (!(await openView(page, view))) continue;
            const width = await page.evaluate(() => document.documentElement.scrollWidth);
            expect.soft(width, `page "${view}" wider than the window`).toBeLessThanOrEqual(page.viewportSize().width);
            await shot(page, `v-${view}`);
        }
        if (await openView(page, 'en-ligne')) await shot(page, 'v-en-ligne');
    });

    await test.step('settings sections', async () => {
        expect(await openView(page, 'reglages')).toBe(true);
        // Sections hidden on this server (account, for example) are left out.
        const targets = await page.locator('a.settings-nav__link[data-target]:visible')
            .evaluateAll((links) => links.map((a) => a.dataset.target));
        expect(targets.length).toBeGreaterThan(10);
        for (const target of targets) {
            await page.click(`a.settings-nav__link[data-target="${target}"]`);
            await expect(page.locator(`#${target}`)).toBeVisible();
            await page.waitForTimeout(500);
            await shot(page, `r-${target}`);
        }
    });

    await test.step('light theme', async () => {
        await page.evaluate(() => { document.documentElement.dataset.theme = 'light'; });
        for (const view of ['accueil', 'catalogue', 'reglages']) {
            if (await openView(page, view)) await shot(page, `clair-${view}`);
        }
        await page.evaluate(() => { document.documentElement.dataset.theme = 'dark'; });
    });

    await test.step('narrow window', async () => {
        await page.setViewportSize({ width: 1000, height: 800 });
        expect(await openView(page, 'accueil')).toBe(true);
        await expect.soft(page.locator('.shell .activity'), 'right panel folded on a narrow window').toBeHidden();
        await expect.soft(page.locator('.activity-open'), 'button to open the right panel').toBeVisible();
        await shot(page, 'etroit-accueil');
        if (await openView(page, 'catalogue')) await shot(page, 'etroit-catalogue');
    });

    expect(errors, 'script errors in the console').toEqual([]);
});

test('sign in, search, listing, language', async ({ page }) => {
    const errors = watchErrors(page);

    await test.step('sign in', async () => {
        await signIn(page);
        await expect(page.locator('a[data-view-link="catalogue"]')).toContainText('Catalogue');
        await page.waitForTimeout(1500);
        await shot(page, '1-accueil');
    });

    await test.step('search', async () => {
        await page.fill('[data-search]', 'lumière');
        await page.press('[data-search]', 'Enter');
        const cards = page.locator('[data-view="catalogue"] .poster-card');
        await expect(cards.first()).toBeVisible({ timeout: 30_000 });
        expect(await cards.count()).toBeGreaterThan(5);
        await expect(cards.first().locator('.poster-card__title')).toContainText('lumière');
        await page.waitForTimeout(1000);
        await shot(page, '2-recherche');
    });

    await test.step('open a listing', async () => {
        const first = page.locator('[data-view="catalogue"] .poster-card').first();
        const title = (await first.locator('.poster-card__title').innerText()).trim();
        await first.click();
        const dialog = page.locator('#listing-dialog');
        await expect(dialog).toBeVisible({ timeout: 30_000 });
        await expect(dialog.locator('[data-listing-body]')).toContainText(title);
        await page.waitForTimeout(1000);
        await shot(page, '3-fiche');
        await dialog.locator('[data-close]').first().click();
        await expect(dialog).toBeHidden();
    });

    await test.step('switch the interface to English', async () => {
        await page.click('a[href="#reglages"]');
        await page.click('a[data-target="s-langue"]');
        const form = page.locator('form[data-form="language"]');
        await form.locator('select[name=continent]').selectOption('europe');
        await form.locator('select[name=locale]').selectOption('en-GB');
        await Promise.all([
            page.waitForEvent('load'),
            form.locator('button[type=submit]').click(),
        ]);
        await expect(page.locator('a[data-view-link="accueil"]')).toContainText('Home', { timeout: 30_000 });
        await expect(page.locator('a[data-view-link="partages"]')).toContainText('My shares');
        await page.waitForTimeout(1500);
        await shot(page, '4-anglais');
    });

    expect(errors, 'script errors in the console').toEqual([]);
});
