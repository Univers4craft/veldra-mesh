// Interface stage of the test chain (tools/chain/ui.sh): the real interface,
// served by a veldrad on its web page, in a real browser. A user signs in,
// searches, opens a listing, then switches the interface to English. Each
// step is compared with a reference screenshot, and no script error may
// appear in the console.
const { test, expect } = require('@playwright/test');

const PASSWORD = process.env.UI_PASSWORD;
// What changes on every run (clock, dates): hidden in the screenshots.
const moving = (page) => [page.locator('[data-clock], .os-clock, time')];

test('sign in, search, listing, language', async ({ page }) => {
    const errors = [];
    page.on('pageerror', (e) => errors.push(e.message));
    page.on('console', (m) => {
        // 401 before signing in: expected (the page asks whether a session exists).
        if (m.type() === 'error' && !m.text().includes('401')) errors.push(m.text());
    });

    await test.step('sign in', async () => {
        await page.goto('/');
        await expect(page.locator('input[name=pseudo]:visible')).toHaveValue('testeur');
        await page.fill('input[name=password]:visible', PASSWORD);
        await page.click('button[type=submit]:visible');
        await expect(page.locator('[data-view="accueil"]')).toBeVisible({ timeout: 30_000 });
        await expect(page.locator('a[data-view-link="catalogue"]')).toContainText('Catalogue');
        await page.waitForTimeout(1500);
        await expect(page).toHaveScreenshot('1-accueil.png', { mask: moving(page) });
    });

    await test.step('search', async () => {
        await page.fill('[data-search]', 'lumière');
        await page.press('[data-search]', 'Enter');
        const cards = page.locator('[data-view="catalogue"] .poster-card');
        await expect(cards.first()).toBeVisible({ timeout: 30_000 });
        expect(await cards.count()).toBeGreaterThan(5);
        await expect(cards.first().locator('.poster-card__title')).toContainText('lumière');
        await page.waitForTimeout(1000);
        await expect(page).toHaveScreenshot('2-recherche.png', { mask: moving(page) });
    });

    await test.step('open a listing', async () => {
        const first = page.locator('[data-view="catalogue"] .poster-card').first();
        const title = (await first.locator('.poster-card__title').innerText()).trim();
        await first.click();
        const dialog = page.locator('#listing-dialog');
        await expect(dialog).toBeVisible({ timeout: 30_000 });
        await expect(dialog.locator('[data-listing-body]')).toContainText(title);
        await page.waitForTimeout(1000);
        await expect(page).toHaveScreenshot('3-fiche.png', { mask: moving(page) });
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
        await expect(page).toHaveScreenshot('4-anglais.png', { mask: moving(page) });
    });

    expect(errors, 'script errors in the console').toEqual([]);
});
