/**
 * Startup: interface language, appearance, then the login screen
 * or the app depending on the session ("Remember me" included).
 */
import { api, WEB } from './api.js';
import { initAuth } from './auth.js';
import { initBackup } from './backup.js';
import { initCatalogue } from './catalogue.js';
import { initChannels } from './channels.js';
import { initLater } from './later.js';
import { initAlerts } from './alerts.js';
import { initLibrary } from './library.js';
import { initDownloads } from './downloads.js';
import { initHome } from './home.js';
import { initMessaging } from './messaging.js';
import { setLocale, t } from './i18n.js';
import { initOnboarding } from './onboarding.js';
import { initSettings } from './settings.js';
import { initShares } from './shares.js';
import { initShell } from './shell.js';
import { initUpdates } from './updates.js';
import { initWishes } from './wishes.js';
import { initWiki } from './wiki.js';
import { initScan } from './scan.js';
import { initMesh } from './mesh.js';
import { initCatalogueSync } from './catalogue-sync.js';
import { initScanStrip } from './scan-strip.js';
import { toast } from './ui.js';
import { initPlugins } from './plugins/mount.js';

const interfacePrefs = await api.interfacePrefs().catch(() => ({}));
setLocale(interfacePrefs.locale);
if (WEB) {
    await api.authState().catch(() => null);
    (await import('./web/page.js')).initWebPage();
}

const auth = initAuth(enterApp);
initBackup();
initOnboarding(interfacePrefs);
initCatalogue();
initChannels();
initLater();
initAlerts();
initLibrary();
const downloads = initDownloads();
const home = initHome();
const messaging = initMessaging();
initShares();
initWishes();
initWiki();
initMesh();
const settings = initSettings({
    onRenamed: (session) => shell.showSession(session),
    onDeleted: () => leaveApp(),
});
const shell = initShell({
    onLogout: leaveApp,
    onViewChange: (view) => {
        if (view === 'reglages') settings.open();
        if (view === 'accueil') home.shown();
    },
});

// Without waiting for the service: if it is still starting, the window is
// shown anyway (black screen otherwise), and the settings arrive as soon as it responds.
settings.load();
initScan();
initScanStrip();
initCatalogueSync();
const updates = initUpdates();
updates.start();

initPlugins();

function enterApp(session) {
    auth.close();
    shell.open(session);
    downloads.start();
    messaging.start();
    home.start();
    toast(t('auth.welcome', { pseudo: session.pseudo, fp: session.fingerprint }));
}

async function leaveApp() {
    shell.close();
    downloads.stop();
    messaging.stop();
    home.stop();
    const state = await api.authState();
    auth.open(state.profiles);
}

const state = await api.authState();
if (state.session) {
    shell.open(state.session);
    downloads.start();
    messaging.start();
    home.start();
} else {
    auth.open(state.profiles);
}
