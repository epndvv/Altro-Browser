mod commands;
#[cfg(windows)]
mod download_engine;
#[cfg(windows)]
mod passwords;
mod migration;
mod diagnostics;
#[cfg(windows)]
mod page_controls;
#[cfg(windows)]
mod page_tools;
mod error;
mod icon_fetch;
mod models;
mod shell_open;
#[cfg(windows)]
mod shield;
mod state;
mod tab_sleep;
mod url;
mod webview_tweaks;

use state::AppState;
use tauri::{
    webview::WebviewBuilder, window::Color, LogicalPosition, LogicalSize, Manager, WebviewUrl,
    WindowBuilder,
};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let mut context = tauri::generate_context!();
    // Let installer smoke tests run the packaged executable without touching
    // the user's real store or migrating a legacy profile. No arbitrary paths.
    #[cfg(windows)]
    if let Ok(id) = std::env::var("ALTRO_QA_PROFILE") {
        if id.len() == 32 && id.bytes().all(|c| c.is_ascii_hexdigit()) {
            context.config_mut().identifier = format!("com.altro.altro-qa-{id}");
        }
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(AppState::new())
        .setup(|app| {
            let state = app.state::<AppState>();
            // Decode bundled filters alongside profile and chrome initialization.
            #[cfg(windows)]
            let shield = {
                let dir = app.path().app_data_dir()?;
                std::thread::spawn(move || shield::Shield::new(dir))
            };
            if let Err(error) = diagnostics::init(app.path().app_log_dir()?) {
                eprintln!("altro: diagnostics unavailable: {:?}", error.kind());
            }
            diagnostics::event("startup", serde_json::json!({"version": app.package_info().version.to_string(), "runtime": tauri::webview_version().ok(), "arch": std::env::consts::ARCH}));

            // Окно создаём без дефолтного WebView: хром и вкладки — отдельные child WebView.
            let window = WindowBuilder::new(app, "main")
                .title("Altro Browser")
                .inner_size(1280., 800.)
                .min_inner_size(720., 520.)
                .center()
                .resizable(true)
                // Вкладки идут сразу от верхней границы окна, как в Chrome.
                .decorations(false)
                // Тёмный фон окна: при ресайзе не мелькает белая подложка.
                .background_color(Color(15, 15, 15, 255))
                .build()?;

            state.load(app.handle())?;
            let size: LogicalSize<f64> = window.inner_size()?.to_logical(window.scale_factor()?);
            // Хром занимает всё окно: в нижней его части рисуются внутренние страницы.
            // WebView сайтов добавляются позже и ложатся поверх области ниже CHROME_H.
            let chrome = window.add_child(
                WebviewBuilder::new("chrome", WebviewUrl::App(Default::default()))
                    // Нижняя часть хрома прозрачна: сквозь неё видна вкладка,
                    // пока хром поднят над WebView сайтов ради меню или панели загрузок.
                    .transparent(true),
                LogicalPosition::new(0., 0.),
                LogicalSize::new(size.width, size.height),
            )?;

            // No site WebView may be created until blocking is ready.
            #[cfg(windows)]
            app.manage(shield.join().expect("Shield initialization failed"));
            webview_tweaks::disable_browser_accelerators(&chrome);
            webview_tweaks::track_accelerators(&chrome, app.handle().clone(), state.inner().clone());
            webview_tweaks::configure_context_menus(&chrome, None);
            webview_tweaks::track_download_progress(&chrome, state.inner().clone(), false);
            state.attach(window, chrome)?;
            // Сначала возвращаем вкладки из сессии, и только затем хром просит снимок.
            state.restore_session(app.handle().clone())?;
            let args: Vec<_> = std::env::args_os().skip(1).collect();
            if let [verb, operand] = args.as_slice() {
                if verb == "--open" {
                    if let Some(url) = shell_open::target(operand) {
                        state.open_shell_target(app.handle().clone(), url)?;
                    }
                }
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            #[cfg(windows)]
            shield::shield_status,
            #[cfg(windows)]
            passwords::password_list,
            #[cfg(windows)]
            passwords::password_save,
            #[cfg(windows)]
            passwords::password_read,
            #[cfg(windows)]
            passwords::password_delete,
            #[cfg(windows)]
            passwords::password_offer,
            #[cfg(windows)]
            passwords::password_action,
            #[cfg(windows)]
            passwords::password_reset_exceptions,
            commands::snapshot,
            commands::suggest,
            commands::tab_new,
            commands::tab_sidebar,
            commands::page_zoom,
            #[cfg(windows)]
            page_tools::page_find,
            #[cfg(windows)]
            page_tools::clear_site_cache,
            #[cfg(windows)]
            page_tools::browser_fullscreen,
            #[cfg(windows)]
            page_tools::page_action,
            #[cfg(windows)]
            page_tools::page_dock,
            #[cfg(windows)]
            page_tools::inspect_page,
            commands::update_diagnostic,
            commands::prepare_update,
            commands::update_target,
            commands::tab_close,
            commands::tab_close_force,
            commands::tab_pin,
            commands::tab_close_others,
            commands::tab_close_right,
            commands::tab_select,
            commands::tab_move,
            commands::nav_to,
            commands::nav_back,
            commands::nav_forward,
            commands::nav_reload,
            commands::nav_stop,
            commands::ui_overlay,
            commands::ui_focus_tab,
            commands::history_clear,
            commands::history_remove,
            commands::bookmark_toggle,
            commands::bookmark_save,
            commands::bookmarks_import,
            commands::set_search_engine,
            commands::set_ask_download_location,
            #[cfg(windows)]
            commands::choose_download_folder,
            #[cfg(windows)]
            commands::reset_download_folder,
            commands::clear_extension_names,
            migration::import_sources,
            migration::import_profile,
            migration::finish_welcome,
            commands::bookmark_remove,
            commands::downloads_clear,
            commands::downloads_remove,
            commands::download_pause,
            commands::download_resume,
            commands::download_cancel,
            commands::download_delete,
            commands::download_open,
            commands::download_show,
            commands::open_protection_history,
        ])
        .run(context)
        .expect("failed to run Altro Browser");
}
