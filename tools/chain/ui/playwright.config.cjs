// Interface stage of the test chain: see tools/chain/ui.sh.
const { defineConfig } = require('@playwright/test');

module.exports = defineConfig({
    testDir: '.',
    testMatch: 'ui.spec.cjs',
    timeout: 120_000,
    workers: 1,
    retries: 0,
    reporter: [['list']],
    // Reference screenshots: kept in the repository, made on the test
    // machine (fonts differ elsewhere) and looked at by a person before they
    // are committed. A missing reference fails the run: it is never made
    // silently from a possibly broken interface. UI_UPDATE=1 remakes them.
    snapshotPathTemplate: '{testDir}/baselines/{arg}{ext}',
    updateSnapshots: process.env.UI_UPDATE === '1' ? 'all' : 'none',
    expect: {
        toHaveScreenshot: { maxDiffPixelRatio: 0.02, animations: 'disabled', caret: 'hide' },
    },
    use: {
        baseURL: process.env.UI_URL,
        viewport: { width: 1400, height: 900 },
        locale: 'fr-FR',
        timezoneId: 'Europe/Paris',
        colorScheme: 'dark',
        screenshot: 'only-on-failure',
        trace: 'off',
    },
    outputDir: process.env.UI_OUT || 'resultats',
});
