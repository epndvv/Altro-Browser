mod commands;
mod diagnostics;
#[cfg(windows)]
mod page_controls;
mod error;
mod icon_fetch;
mod models;
mod shell_open;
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
    tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .manage(AppState::new())
        .setup(|app| {
            let state = app.state::<AppState>();
            state.load(app.handle())?;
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

            webview_tweaks::disable_browser_accelerators(&chrome);
            webview_tweaks::configure_context_menus(&chrome, None);
            webview_tweaks::track_download_progress(
                &chrome,
                state.inner().clone(),
                app.handle().clone(),
            );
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
            commands::snapshot,
            commands::suggest,
            commands::tab_new,
            commands::page_zoom,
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
            commands::ui_overlay,
            commands::ui_focus_tab,
            commands::history_clear,
            commands::bookmark_toggle,
            commands::bookmark_save,
            commands::bookmark_remove,
            commands::downloads_clear,
            commands::downloads_remove,
            commands::download_pause,
            commands::download_resume,
            commands::download_cancel,
            commands::download_delete,
            commands::download_open,
            commands::download_show,
        ])
        .run(tauri::generate_context!())
        .expect("failed to run Altro Browser");
}
