//! Point d'entrée du client graphique.

// Pas de console noire derrière la fenêtre sous Windows en version publiée.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod account;
mod avis;
mod backup;
mod boutique;
mod commands;
mod creator;
mod firewall;
mod fullscreen;
mod home;
mod instance;
mod journal;
mod keycheck;
mod keyhelper;
mod media;
mod messaging;
mod offline_catalogue;
mod plugins;
mod proxy;
mod seedbox;
mod serveur;
mod service;
mod state;
mod system;
mod torrent_file;
mod torznab;
mod trackers;
mod trailer;
mod tray;
mod tray_notify;
mod tray_status;
mod tv;
mod update_prompt;
mod weather;

/// Fenêtre principale, décrite dans `tauri.conf.json` (`create: false`) et
/// ouverte ici : la version portable garde aussi les données de la page
/// (préférences d'affichage, cache) dans son dossier `donnees`.
fn open_main_window(app: &tauri::App) -> tauri::Result<()> {
    let Some(config) = app.config().app.windows.first().cloned() else {
        return Ok(());
    };
    let mut builder = tauri::WebviewWindowBuilder::from_config(app.handle(), &config)?;
    if let Some(dir) = veldra_core::paths::portable_dir() {
        builder = builder.data_directory(dir.join("webview"));
    }
    builder.build()?;
    Ok(())
}

fn main() {
    journal::catch_panics();
    #[cfg(target_os = "linux")]
    linux_rendering_workaround();
    if let Some(url) = trailer::requested() {
        trailer::run(url);
        return;
    }
    if tray::requested() {
        tray::run();
        return;
    }
    // Veldra déjà ouvert (double clic sur veldra.exe, raccourci…) : on ramène
    // sa fenêtre devant au lieu d'en ouvrir une seconde sur l'écran de
    // connexion.
    tray_notify::remember_launch();
    if instance::already_open() {
        journal::write("fenêtre déjà ouverte : ramenée devant");
        return;
    }
    journal::write(&format!(
        "démarrage de la fenêtre, version {}",
        veldra_core::release::VERSION
    ));
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(state::AppState::new())
        // Fichiers des fonds de la Boutique, lus hors du fil de la fenêtre.
        .register_asynchronous_uri_scheme_protocol("boutique", |_ctx, request, responder| {
            std::thread::spawn(move || responder.respond(boutique::respond(&request)));
        })
        // Fichiers des téléchargements : visionneuse close, lecture en cours de route.
        .register_asynchronous_uri_scheme_protocol("media", |_ctx, request, responder| {
            std::thread::spawn(move || responder.respond(media::respond(&request)));
        })
        // Fichiers des plugins de la Boutique, pour leur iframe isolée.
        .register_asynchronous_uri_scheme_protocol("plugin", |_ctx, request, responder| {
            std::thread::spawn(move || responder.respond(plugins::respond(&request)));
        })
        // Fichiers des téléchargements : visionneuse close, lecture en cours de route.
        .register_asynchronous_uri_scheme_protocol("media", |_ctx, request, responder| {
            std::thread::spawn(move || responder.respond(media::respond(&request)));
        })
        .setup(|app| {
            use tauri::Manager;
            app.state::<state::AppState>().service.ensure_running();
            open_main_window(app)?;
            fullscreen::init(app.handle());
            instance::serve_focus(app.handle().clone());
            Ok(())
        })
        // Fermeture avec une mise à jour en attente : le service passe sur la
        // nouvelle version, qui s'ouvrira la prochaine fois. La fenêtre
        // principale fermée, l'icône de la barre prend le relais.
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::Resized(_) = event {
                fullscreen::on_resized(window);
            }
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if update_prompt::pending() {
                    update_prompt::restart_service_if_old();
                }
                if window.label() == "main" {
                    // La fenêtre disparaît tout de suite, mais le processus ne
                    // s'arrête qu'une fois l'icône de la barre bien lancée :
                    // sinon (icône impossible), il reste caché et un nouveau
                    // lancement ramène la fenêtre (voir `instance`).
                    use tauri::Manager;
                    api.prevent_close();
                    let _ = window.hide();
                    tray::hand_over(window.app_handle().clone());
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            fullscreen::fullscreen_mode,
            fullscreen::fullscreen_leave,
            fullscreen::fullscreen_enter,
            commands::auth_state,
            commands::check_pseudo,
            commands::register,
            commands::login,
            commands::logout,
            commands::network_status,
            account::account_info,
            account::rename_pseudo,
            account::change_password,
            account::set_remember,
            account::delete_account,
            backup::backup_export,
            backup::backup_pick,
            backup::backup_restore,
            proxy::catalogue_search,
            proxy::catalogue_etape,
            proxy::catalogue_remote_search,
            proxy::vpn_status,
            proxy::vpn_wireguard_import,
            proxy::vpn_wireguard_remove,
            proxy::catalogue_fiche,
            proxy::catalogue_fiche_recheck,
            proxy::trailer_open,
            proxy::catalogue_torrent,
            proxy::catalogue_image,
            proxy::catalogue_sources,
            proxy::catalogue_import,
            proxy::catalogue_enrich,
            proxy::catalogue_proposals,
            proxy::catalogue_masked,
            proxy::catalogue_mask,
            proxy::catalogue_unmask,
            proxy::channels_list,
            proxy::channel_follow,
            proxy::channel_unfollow,
            proxy::channel_notify,
            proxy::channels_seen,
            proxy::shares_list,
            proxy::shares_torrents,
            proxy::shares_torrent_private,
            proxy::shares_folders,
            proxy::shares_analyse,
            proxy::shares_associate,
            seedbox::seedbox_get,
            seedbox::destination_get,
            seedbox::destination_save,
            seedbox::client_test,
            seedbox::client_send,
            system::open_magnet,
            seedbox::seedbox_save,
            seedbox::seedbox_forget,
            seedbox::seedbox_status,
            seedbox::seedbox_send,
            seedbox::seedbox_publish,
            seedbox::seedbox_unpublish,
            torznab::torznab_get,
            torznab::torznab_renew_key,
            torznab::torznab_set_lan,
            serveur::serveur_get,
            serveur::serveur_save,
            serveur::serveur_delete,
            serveur::serveur_connect,
            serveur::serveur_disconnect,
            serveur::serveur_trust,
            serveur::serveur_firewall,
            serveur::serveur_install,
            serveur::serveur_uninstall,
            serveur::serveur_job,
            serveur::serveur_state,
            serveur::serveur_config,
            serveur::serveur_journal,
            serveur::serveur_action,
            serveur::serveur_torznab,
            serveur::serveur_prepared_token,
            serveur::serveur_find,
            serveur::serveur_adopt,
            serveur::serveur_save_text,
            serveur::serveur_web_account,
            serveur::serveur_web_page,
            serveur::serveur_web_open,
            serveur::serveur_alerts,
            serveur::serveur_alerts_save,
            serveur::serveur_key_info,
            serveur::serveur_key_save,
            serveur::serveur_key_restore,
            proxy::service_restart,
            firewall::firewall_state,
            firewall::firewall_allow,
            proxy::torrents_list,
            proxy::torrents_health,
            proxy::torrent_add,
            proxy::torrent_contents,
            proxy::torrent_action,
            proxy::torrent_seed_time,
            proxy::subtitles_search,
            proxy::stats,
            proxy::library_get,
            proxy::library_set,
            proxy::library_preview,
            proxy::library_organize_all,
            proxy::library_test_server,
            proxy::catalogue_copies,
            proxy::alerts_list,
            proxy::alert_add,
            proxy::alert_update,
            proxy::alert_remove,
            proxy::alerts_seen,
            proxy::subtitles_download,
            torrent_file::torrent_file,
            media::torrent_files,
            media::torrent_detail,
            trackers::torrent_trackers,
            trackers::torrent_trackers_add,
            trackers::torrent_trackers_remove,
            trackers::torrent_trackers_check,
            media::compat_status,
            media::ffmpeg_status,
            tv::tv_list,
            tv::tv_search,
            tv::tv_send,
            tv::tv_control,
            proxy::settings_get,
            proxy::settings_put,
            proxy::scan_status,
            proxy::rescan_status,
            proxy::rescan_start,
            proxy::rescan_cancel,
            proxy::calendar_month,
            proxy::calendar_save,
            proxy::calendar_delete,
            weather::weather,
            update_prompt::update_pending,
            update_prompt::update_restart,
            proxy::maker_status,
            proxy::maker_start,
            system::pick_file,
            proxy::maj_status,
            proxy::maj_check,
            proxy::maj_set_source,
            proxy::maj_set_auto,
            proxy::maj_install,
            proxy::maj_set_creator,
            proxy::maj_forget_creator,
            proxy::maj_countersign,
            proxy::app_restart,
            system::pick_folder,
            system::pick_torrent_file,
            system::pick_torrent_files,
            system::open_folder,
            system::open_wireguard_download,
            system::set_autostart,
            system::interface_get,
            system::interface_set,
            system::api_keys,
            system::api_key_set,
            system::api_key_test,
            keyhelper::key_helper_open,
            messaging::messaging_heartbeat,
            messaging::messaging_people,
            messaging::mesh_relays,
            messaging::chat_messages,
            messaging::chat_send,
            messaging::direct_messages,
            messaging::direct_send,
            messaging::direct_forget,
            messaging::torrent_preview,
            messaging::fiche_chat,
            messaging::fiche_chat_send,
            messaging::chat_hidden,
            messaging::chat_hide,
            messaging::chat_unhide,
            creator::creator_write,
            creator::creator_inbox,
            boutique::boutique_list,
            boutique::boutique_preview,
            boutique::boutique_install,
            boutique::boutique_captures,
            boutique::boutique_auto,
            boutique::boutique_uninstall,
            boutique::boutique_hide,
            boutique::boutique_hide_author,
            boutique::boutique_publish,
            boutique::boutique_installed,
            home::notifications,
            home::notifications_read,
            home::notifications_remove,
            tray_notify::notif_link_take,
            home::follows_list,
            home::follow_add,
            home::follow_set,
            home::follow_remove,
            home::follows_seen,
            home::follows_seasons,
            home::follow_backdrop,
            home::goals_get,
            home::goals_set,
            home::goal_set,
            home::duplicates,
            home::duplicates_of,
            home::wishes_list,
            home::wishes_search,
            home::wish_add,
            home::wish_withdraw,
            avis::fiche_reviews,
            avis::fiche_review_write,
            avis::fiche_review_withdraw,
            plugins::plugins_list,
            plugins::plugin_test_load,
            plugins::plugin_test_remove,
            plugins::save_text_file,
        ])
        .run(context())
        .expect("impossible de démarrer l'application");
}

/// Configuration de l'application, avec l'interface embarquée : générée à
/// un seul endroit pour ne l'inclure qu'une fois dans l'exécutable.
pub(crate) fn context() -> tauri::Context<tauri::Wry> {
    tauri::generate_context!()
}

/// WebKitGTK (2.42 et suivants) affiche la page par tampons DMABUF partagés
/// avec le compositeur. Avec certains pilotes (Intel i915/Mesa, NVIDIA),
/// sous X11 comme sous Wayland, la grille du catalogue clignote alors
/// pendant le défilement. Le rendu classique ne présente pas ce défaut.
/// Une valeur déjà définie par l'utilisateur est respectée.
#[cfg(target_os = "linux")]
fn linux_rendering_workaround() {
    const VAR: &str = "WEBKIT_DISABLE_DMABUF_RENDERER";
    if std::env::var_os(VAR).is_none() {
        // Appelé au tout début de `main`, avant le moindre thread.
        std::env::set_var(VAR, "1");
    }
}
