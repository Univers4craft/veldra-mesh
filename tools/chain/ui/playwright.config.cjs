// Interface stage of the test chain: see tools/chain/ui.sh.
const fs = require('fs');
const path = require('path');
const { defineConfig } = require('@playwright/test');

// No reference yet (first run on a machine): this run makes them.
const first = !fs.existsSync(path.join(__dirname, 'baselines', '1-accueil.png'));

module.exports = defineConfig({
    testDir: '.',
    testMatch: 'ui.spec.cjs',
    timeout: 120_000,
    workers: 1,
    retries: 0,
    reporter: [['list']],
    // Reference screenshots: kept in the repository, made on the test
    // machine (fonts differ elsewhere). UI_UPDATE=1 remakes them.
    snapshotPathTemplate: '{testDir}/baselines/{arg}{ext}',
    updateSnapshots: process.env.UI_UPDATE === '1' || first ? 'all' : 'none',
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
