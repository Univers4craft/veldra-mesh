//! Entry point of the graphical client.

// No black console behind the window on Windows in the published version.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod account;
mod app_log;
mod backup;
mod commands;
mod creator;
mod firewall;
mod fullscreen;
mod home;
mod instance;
mod keycheck;
mod keyhelper;
mod media;
mod messaging;
mod offline_catalogue;
mod plugins;
mod proxy;
mod reviews;
mod seedbox;
mod server;
mod service;
mod shop;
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

/// Main window, described in `tauri.conf.json` (`create: false`) and
/// opened here: the portable version also keeps the page data
/// (display preferences, cache) in its `donnees` folder.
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
    app_log::catch_panics();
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
    // Veldra already open (double click on veldra.exe, shortcut...): we bring
    // its window to the front instead of opening a second one on the
    // login screen.
    tray_notify::remember_launch();
    if instance::already_open() {
        app_log::write("window already open: brought to the front");
        return;
    }
    app_log::write(&format!(
        "window startup, version {}",
        veldra_core::release::VERSION
    ));
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(state::AppState::new())
        // Shop background files, read off the window thread.
        .register_asynchronous_uri_scheme_protocol("boutique", |_ctx, request, responder| {
            std::thread::spawn(move || responder.respond(shop::respond(&request)));
        })
        // Download files: closed viewer, playback along the way.
        .register_asynchronous_uri_scheme_protocol("media", |_ctx, request, responder| {
            std::thread::spawn(move || responder.respond(media::respond(&request)));
        })
        // Shop plugin files, for their isolated iframe.
        .register_asynchronous_uri_scheme_protocol("plugin", |_ctx, request, responder| {
            std::thread::spawn(move || responder.respond(plugins::respond(&request)));
        })
        // Download files: closed viewer, playback along the way.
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
        // Closing with an update pending: the service moves to the
        // new version, which will open next time. With the main window
        // closed, the tray icon takes over.
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::Resized(_) = event {
                fullscreen::on_resized(window);
            }
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if update_prompt::pending() {
                    update_prompt::restart_service_if_old();
                }
                if window.label() == "main" {
                    // The window disappears right away, but the process only
                    // stops once the tray icon is properly launched:
                    // otherwise (icon impossible), it stays hidden and a new
                    // launch brings the window back (see `instance`).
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
            proxy::catalogue_step,
            proxy::catalogue_remote_search,
            proxy::vpn_status,
            proxy::vpn_wireguard_import,
            proxy::vpn_wireguard_remove,
            proxy::catalogue_listing,
            proxy::catalogue_listing_recheck,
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
            server::server_get,
            server::server_save,
            server::server_delete,
            server::server_connect,
            server::server_disconnect,
            server::server_trust,
            server::server_firewall,
            server::server_install,
            server::server_uninstall,
            server::server_job,
            server::server_state,
            server::server_config,
            server::server_log,
            server::server_action,
            server::server_torznab,
            server::server_prepared_token,
            server::server_find,
            server::server_adopt,
            server::server_save_text,
            server::server_web_account,
            server::server_web_page,
            server::server_web_open,
            server::server_alerts,
            server::server_alerts_save,
            server::server_key_info,
            server::server_key_save,
            server::server_key_restore,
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
            proxy::update_status,
            proxy::update_check,
            proxy::update_set_source,
            proxy::update_set_auto,
            proxy::update_install,
            proxy::update_set_creator,
            proxy::update_forget_creator,
            proxy::update_countersign,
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
            messaging::listing_chat,
            messaging::listing_chat_send,
            messaging::chat_hidden,
            messaging::chat_hide,
            messaging::chat_unhide,
            creator::creator_write,
            creator::creator_inbox,
            shop::shop_list,
            shop::shop_preview,
            shop::shop_install,
            shop::shop_screenshots,
            shop::shop_auto,
            shop::shop_uninstall,
            shop::shop_hide,
            shop::shop_hide_author,
            shop::shop_publish,
            shop::shop_installed,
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
            reviews::listing_reviews,
            reviews::listing_review_write,
            reviews::listing_review_withdraw,
            plugins::plugins_list,
            plugins::plugin_test_load,
            plugins::plugin_test_remove,
            plugins::save_text_file,
        ])
        .run(context())
        .expect("failed to start the application");
}

/// Application configuration, with the embedded interface: generated in
/// a single place so as to include it only once in the executable.
pub(crate) fn context() -> tauri::Context<tauri::Wry> {
    tauri::generate_context!()
}

/// WebKitGTK (2.42 and later) displays the page through DMABUF buffers shared
/// with the compositor. With some drivers (Intel i915/Mesa, NVIDIA),
/// on X11 as on Wayland, the catalogue grid then flickers
/// while scrolling. Classic rendering does not have this defect.
/// A value already set by the user is respected.
#[cfg(target_os = "linux")]
fn linux_rendering_workaround() {
    const VAR: &str = "WEBKIT_DISABLE_DMABUF_RENDERER";
    if std::env::var_os(VAR).is_none() {
        // Called at the very beginning of `main`, before any thread.
        std::env::set_var(VAR, "1");
    }
}
