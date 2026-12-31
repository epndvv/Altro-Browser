use crate::{
    error::{AppError, AppResult},
    models::{BrowserSnapshot, Suggestion},
    state::AppState,
    webview_tweaks::{self, DownloadAction},
};
use std::{ffi::OsStr, path::Path, process::Command, sync::mpsc, time::Duration};
#[cfg(target_os = "windows")]
use std::{ffi::OsString, os::windows::process::CommandExt};
use tauri::{AppHandle, State, Webview};

#[tauri::command]
pub fn tab_sidebar(webview: Webview, state: State<'_, AppState>, visible: bool) -> AppResult<()> {
    if webview.label() != "chrome" {
        return Err(AppError::new("Только интерфейс Altro может менять раскладку"));
    }
    state.set_tab_sidebar(visible)
}

#[derive(Clone, Copy)]
enum OpenMode {
    File,
    Folder,
}

/// Открывает файл системной программой или показывает его в папке.
fn open_download(path: &Path, mode: OpenMode) -> AppResult<()> {
    #[cfg(target_os = "windows")]
    {
        match mode {
            OpenMode::File => {
                Command::new("explorer.exe").arg(path).spawn()?;
            }
            OpenMode::Folder => {
                Command::new("explorer.exe")
                    .raw_arg(OsString::from(format!("/select,\"{}\"", path.display())))
                    .spawn()?;
            }
        }
    }

    #[cfg(target_os = "macos")]
    {
        match mode {
            OpenMode::File => {
                Command::new("open").arg(path).spawn()?;
            }
            OpenMode::Folder => {
                Command::new("open").arg("-R").arg(path).spawn()?;
            }
        }
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        match mode {
            OpenMode::File => {
                Command::new("xdg-open").arg(path).spawn()?;
            }
            OpenMode::Folder => {
                Command::new("xdg-open")
                    .arg(path.parent().unwrap_or(path))
                    .spawn()?;
            }
        }
    }

    Ok(())
}

/// Расширения, которые могут выполнить код при открытии файла.
pub(crate) fn is_risky_download(path: &Path) -> bool {
    let extension = path
        .extension()
        .and_then(OsStr::to_str)
        .unwrap_or_default()
        .to_ascii_lowercase();
    matches!(
        extension.as_str(),
        "exe"
            | "msi"
            | "msp"
            | "bat"
            | "cmd"
            | "com"
            | "ps1"
            | "vbs"
            | "vbe"
            | "js"
            | "jse"
            | "scr"
            | "lnk"
            | "cpl"
            | "hta"
            | "msc"
            | "pif"
            | "reg"
            | "sct"
            | "shs"
            | "wsf"
            | "wsh"
            | "jar"
            | "msix"
            | "msixbundle"
            | "appx"
            | "appxbundle"
            | "appref-ms"
            | "application"
            | "url"
            | "scf"
            | "py"
            | "pyw"
            | "chm"
            | "iso"
            | "img"
            | "vhd"
            | "vhdx"
    )
}

#[cfg(windows)]
fn confirm_risky_download(path: &Path) -> bool {
    if !is_risky_download(path) {
        return true;
    }

    use windows::{
        core::PCWSTR,
        Win32::UI::WindowsAndMessaging::{
            MessageBoxW, IDYES, MB_DEFBUTTON2, MB_ICONWARNING, MB_YESNO,
        },
    };

    fn wide(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(std::iter::once(0)).collect()
    }

    let text = wide(&format!(
        "Файл «{}» может запустить код на компьютере.\n\nОткрыть всё равно?",
        path.display()
    ));
    let caption = wide("Altro Browser — предупреждение");
    let answer = unsafe {
        MessageBoxW(
            None,
            PCWSTR(text.as_ptr()),
            PCWSTR(caption.as_ptr()),
            MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
        )
    };
    answer == IDYES
}

#[cfg(not(windows))]
fn confirm_risky_download(_path: &Path) -> bool {
    true
}

/// Удаление только через системную корзину: файл можно восстановить.
#[cfg(windows)]
fn move_to_recycle_bin(path: &Path) -> AppResult<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::{
        core::PCWSTR,
        Win32::UI::Shell::{
            SHFileOperationW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT,
            FO_DELETE, SHFILEOPSTRUCTW,
        },
    };

    // pFrom — список путей с двойным NUL в конце.
    let mut from: Vec<u16> = path.as_os_str().encode_wide().collect();
    from.extend_from_slice(&[0, 0]);

    let flags = FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT;
    let mut operation = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: PCWSTR(from.as_ptr()),
        fFlags: flags.0 as u16,
        ..Default::default()
    };
    let result = unsafe { SHFileOperationW(&mut operation) };
    if result != 0 || operation.fAnyOperationsAborted.as_bool() {
        return Err(AppError::new("Не удалось переместить файл в корзину"));
    }
    Ok(())
}

#[cfg(not(windows))]
fn move_to_recycle_bin(path: &Path) -> AppResult<()> {
    // На остальных платформах системной корзины под рукой нет — удаляем файл.
    std::fs::remove_file(path)?;
    Ok(())
}

/// Pause/Resume/Cancel должны выполняться на UI-потоке WebView2.
fn run_download_action(app: &AppHandle, path: &str, action: DownloadAction) -> bool {
    let (sender, receiver) = mpsc::channel();
    let path = path.to_string();
    if app
        .run_on_main_thread(move || {
            let _ = sender.send(webview_tweaks::control_download(&path, action));
        })
        .is_err()
    {
        return false;
    }
    receiver
        .recv_timeout(Duration::from_millis(2000))
        .unwrap_or(false)
}

/// Команды — тонкий слой: валидация + вызов сервиса, без бизнес-логики.
#[tauri::command]
pub async fn snapshot(state: State<'_, AppState>) -> AppResult<BrowserSnapshot> {
    state.snapshot()
}

#[tauri::command]
pub async fn page_zoom(state: State<'_, AppState>, id: String, direction: i8) -> AppResult<()> {
    state.page_zoom(&id, direction)
}

#[tauri::command]
pub fn update_target() -> String {
    let channel = if option_env!("VITE_ALTRO_INSTALLER") == Some("msi") { "wizard" } else { "nsis" };
    format!("windows-{}-{channel}", std::env::consts::ARCH)
}

#[tauri::command]
pub async fn prepare_update(state: State<'_, AppState>) -> AppResult<()> {
    state.save_store()
}

#[tauri::command]
pub fn update_diagnostic(stage: String, code: String, version: String) {
    // Narrow vocabulary from the trusted chrome. Never log raw plugin exceptions.
    if matches!(stage.as_str(), "check" | "download" | "install" | "restart") &&
        code.len() <= 36 && code.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-') &&
        version.len() <= 32 && version.bytes().all(|c| c.is_ascii_digit() || c == b'.') {
        crate::diagnostics::event("update", serde_json::json!({"operation":stage,"code":code,"version":version}));
    }
}

/// До шести подсказок по истории и закладкам. Сортировка — в Rust.
#[tauri::command]
pub async fn suggest(state: State<'_, AppState>, query: String) -> AppResult<Vec<Suggestion>> {
    state.suggest(&query, 6)
}

#[tauri::command]
pub async fn tab_new(
    favicon_revision: Option<u64>,
    records_revision: Option<u64>,
    state: State<'_, AppState>,
    app: AppHandle,
    private: Option<bool>,
    input: Option<String>,
    pinned: Option<bool>,
) -> AppResult<BrowserSnapshot> {
    let tab = if private.unwrap_or(false) {
        state.create_private_tab()?
    } else {
        state.create_tab()?
    };
    // Активная вкладка может смениться во время создания WebView2.
    if let Some(input) = input {
        state.navigate(app, &tab.id, &input)?;
    }
    if pinned == Some(true) {
        state.set_pinned(&tab.id, true)?;
    }
    state.snapshot_for_tab(favicon_revision, records_revision)
}

#[tauri::command]
pub async fn tab_close(
    favicon_revision: Option<u64>,
    records_revision: Option<u64>,
    state: State<'_, AppState>,
    app: AppHandle,
    id: String,
) -> AppResult<BrowserSnapshot> {
    state.close_tab_loaded(app, &id, false)?;
    state.snapshot_for_tab(favicon_revision, records_revision)
}

/// Пункт «Закрыть» в контекстном меню может закрыть и закреплённую вкладку.
#[tauri::command]
pub async fn tab_close_force(
    favicon_revision: Option<u64>,
    records_revision: Option<u64>,
    state: State<'_, AppState>,
    app: AppHandle,
    id: String,
) -> AppResult<BrowserSnapshot> {
    state.close_tab_loaded(app, &id, true)?;
    state.snapshot_for_tab(favicon_revision, records_revision)
}

#[tauri::command]
pub async fn tab_pin(
    favicon_revision: Option<u64>,
    records_revision: Option<u64>,
    state: State<'_, AppState>,
    id: String,
    pinned: bool,
) -> AppResult<BrowserSnapshot> {
    state.set_pinned(&id, pinned)?;
    state.snapshot_for_tab(favicon_revision, records_revision)
}

#[tauri::command]
pub async fn tab_close_others(
    favicon_revision: Option<u64>,
    records_revision: Option<u64>,
    state: State<'_, AppState>,
    app: AppHandle,
    id: String,
) -> AppResult<BrowserSnapshot> {
    if state.close_other_tabs(&id)? {
        state.load_pending_webview(app, &id)?;
    }
    state.snapshot_for_tab(favicon_revision, records_revision)
}

#[tauri::command]
pub async fn tab_close_right(
    favicon_revision: Option<u64>,
    records_revision: Option<u64>,
    state: State<'_, AppState>,
    app: AppHandle,
    id: String,
) -> AppResult<BrowserSnapshot> {
    if state.close_tabs_to_right(&id)? {
        state.load_pending_webview(app, &id)?;
    }
    state.snapshot_for_tab(favicon_revision, records_revision)
}

#[tauri::command]
pub async fn tab_select(
    favicon_revision: Option<u64>,
    records_revision: Option<u64>,
    state: State<'_, AppState>,
    app: AppHandle,
    id: String,
) -> AppResult<BrowserSnapshot> {
    state.select_tab_loaded(app, &id)?;
    state.snapshot_for_tab(favicon_revision, records_revision)
}

/// Меняет только порядок вкладок. WebView не пересоздаётся и не перезагружается.
#[tauri::command]
pub async fn tab_move(
    favicon_revision: Option<u64>,
    records_revision: Option<u64>,
    state: State<'_, AppState>,
    id: String,
    to_index: usize,
) -> AppResult<BrowserSnapshot> {
    state.move_tab(&id, to_index)?;
    state.snapshot_for_tab(favicon_revision, records_revision)
}

#[tauri::command]
pub async fn nav_to(
    favicon_revision: Option<u64>,
    records_revision: Option<u64>,
    state: State<'_, AppState>,
    app: AppHandle,
    id: String,
    input: String,
) -> AppResult<BrowserSnapshot> {
    state.navigate(app, &id, &input)?;
    state.snapshot_for_tab(favicon_revision, records_revision)
}

#[tauri::command]
pub async fn nav_back(
    favicon_revision: Option<u64>,
    records_revision: Option<u64>,
    state: State<'_, AppState>,
    id: String,
) -> AppResult<BrowserSnapshot> {
    state.back(&id)?;
    state.snapshot_for_tab(favicon_revision, records_revision)
}

#[tauri::command]
pub async fn nav_forward(
    favicon_revision: Option<u64>,
    records_revision: Option<u64>,
    state: State<'_, AppState>,
    id: String,
) -> AppResult<BrowserSnapshot> {
    state.forward(&id)?;
    state.snapshot_for_tab(favicon_revision, records_revision)
}

#[tauri::command]
pub async fn nav_reload(
    favicon_revision: Option<u64>,
    records_revision: Option<u64>,
    state: State<'_, AppState>,
    id: String,
) -> AppResult<BrowserSnapshot> {
    state.reload(&id)?;
    state.snapshot_for_tab(favicon_revision, records_revision)
}

#[tauri::command]
pub async fn nav_stop(
    favicon_revision: Option<u64>,
    records_revision: Option<u64>,
    state: State<'_, AppState>,
    id: String,
) -> AppResult<BrowserSnapshot> {
    state.stop_loading(&id)?;
    state.snapshot_for_tab(favicon_revision, records_revision)
}

#[tauri::command]
pub async fn ui_overlay(state: State<'_, AppState>, active: bool) -> AppResult<()> {
    state.set_overlay(active)
}

/// Палитра закрылась — клавиатура снова должна работать в активной вкладке.
#[tauri::command]
pub async fn ui_focus_tab(state: State<'_, AppState>) -> AppResult<()> {
    state.focus_active_tab()
}

#[tauri::command]
pub async fn history_clear(
    favicon_revision: Option<u64>,
    records_revision: Option<u64>,
    state: State<'_, AppState>,
) -> AppResult<BrowserSnapshot> {
    state.clear_history()?;
    state.snapshot_for_tab(favicon_revision, records_revision)
}

#[tauri::command]
pub async fn history_remove(
    favicon_revision: Option<u64>,
    records_revision: Option<u64>,
    state: State<'_, AppState>,
    id: String,
) -> AppResult<BrowserSnapshot> {
    state.remove_history_entry(&id)?;
    state.snapshot_for_tab(favicon_revision, records_revision)
}

#[tauri::command]
pub async fn bookmark_toggle(
    favicon_revision: Option<u64>,
    records_revision: Option<u64>,
    state: State<'_, AppState>,
    id: String,
) -> AppResult<BrowserSnapshot> {
    state.toggle_bookmark(&id)?;
    state.snapshot_for_tab(favicon_revision, records_revision)
}

/// Добавить или изменить закладку. Валидация адреса — только в Rust.
#[tauri::command]
pub async fn bookmark_save(
    favicon_revision: Option<u64>,
    records_revision: Option<u64>,
    state: State<'_, AppState>,
    id: Option<String>,
    title: String,
    url: String,
) -> AppResult<BrowserSnapshot> {
    let url = state.save_bookmark(id.as_deref(), &title, &url)?;
    state.maybe_refresh_bookmark_icon(&url);
    state.snapshot_for_tab(favicon_revision, records_revision)
}

#[tauri::command]
pub async fn bookmarks_import(
    state: State<'_, AppState>,
    entries: Vec<crate::migration::Link>,
    as_tabs: bool,
) -> AppResult<(BrowserSnapshot, usize)> {
    let added = state.import_links(entries, as_tabs)?;
    Ok((state.snapshot()?, added))
}

#[cfg(windows)]
#[tauri::command]
pub async fn choose_download_folder(app: AppHandle, webview: Webview, state: State<'_, AppState>) -> AppResult<BrowserSnapshot> {
    if webview.label() != "chrome" { return Err(AppError::new("Только интерфейс Altro может менять папку загрузок")); }
    let initial = state.download_folder();
    let (sender, receiver) = mpsc::channel();
    let app_for_dialog = app.clone();
    app.run_on_main_thread(move || {
        let _ = webview_tweaks::queue_download_folder_dialog(&app_for_dialog, initial, sender);
    })?;
    let selected = tauri::async_runtime::spawn_blocking(move || receiver.recv())
        .await.map_err(|_| AppError::new("Ошибка окна выбора папки"))?
        .map_err(|_| AppError::new("Окно выбора папки недоступно"))??;
    if let Some(folder) = selected { state.set_download_folder(Some(folder))?; }
    state.snapshot()
}

#[cfg(windows)]
#[tauri::command]
pub async fn reset_download_folder(webview: Webview, state: State<'_, AppState>) -> AppResult<BrowserSnapshot> {
    if webview.label() != "chrome" { return Err(AppError::new("Только интерфейс Altro может менять папку загрузок")); }
    state.set_download_folder(None)?;
    state.snapshot()
}

#[tauri::command]
pub async fn set_ask_download_location(state: State<'_, AppState>, enabled: bool) -> AppResult<BrowserSnapshot> {
    state.set_ask_download_location(enabled)?;
    state.snapshot()
}

#[tauri::command]
pub async fn set_search_engine(
    state: State<'_, AppState>,
    engine: crate::models::SearchEngine,
) -> AppResult<BrowserSnapshot> {
    state.set_search_engine(engine)?;
    state.snapshot()
}

#[tauri::command]
pub async fn clear_extension_names(state: State<'_, AppState>) -> AppResult<BrowserSnapshot> {
    state.clear_extension_names()?;
    state.snapshot()
}

#[tauri::command]
pub async fn bookmark_remove(
    favicon_revision: Option<u64>,
    records_revision: Option<u64>,
    state: State<'_, AppState>,
    id: String,
) -> AppResult<BrowserSnapshot> {
    state.remove_bookmark(&id)?;
    state.snapshot_for_tab(favicon_revision, records_revision)
}

#[tauri::command]
pub async fn downloads_clear(
    favicon_revision: Option<u64>,
    records_revision: Option<u64>,
    state: State<'_, AppState>,
    app: AppHandle,
) -> AppResult<BrowserSnapshot> {
    // Убирая список, останавливаем живые операции: иначе они продолжат
    // качаться без записи и без единой кнопки управления.
    #[cfg(windows)]
    crate::download_engine::cancel_all();
    for path in state.active_download_paths()? {
        run_download_action(&app, &path, DownloadAction::Cancel);
    }
    state.clear_downloads()?;
    state.snapshot_for_tab(favicon_revision, records_revision)
}

#[tauri::command]
pub async fn downloads_remove(
    favicon_revision: Option<u64>,
    records_revision: Option<u64>,
    state: State<'_, AppState>,
    app: AppHandle,
    id: String,
) -> AppResult<BrowserSnapshot> {
    // Активную загрузку нельзя просто «спрятать»: сначала отменяем операцию.
    // Загрузки движка отменяются по id, нативные — через WebView2 по пути.
    #[cfg(windows)]
    let engine_managed = crate::download_engine::cancel(&id);
    #[cfg(not(windows))]
    let engine_managed = false;
    if !engine_managed {
        if let Ok(path) = state.active_download_path(&id) {
            run_download_action(&app, &path, DownloadAction::Cancel);
        }
    }
    state.remove_download(&id)?;
    state.snapshot_for_tab(favicon_revision, records_revision)
}

#[tauri::command]
pub async fn download_pause(
    favicon_revision: Option<u64>,
    records_revision: Option<u64>,
    state: State<'_, AppState>,
    app: AppHandle,
    id: String,
) -> AppResult<BrowserSnapshot> {
    let path = state.active_download_path(&id)?;
    // И StateChanged, и хук движка могут сообщить итоговые байты сразу.
    state.set_download_paused(&id, true)?;
    #[cfg(windows)]
    if crate::download_engine::pause(&id) {
        return state.snapshot_for_tab(favicon_revision, records_revision);
    }
    if !run_download_action(&app, &path, DownloadAction::Pause) {
        state.set_download_paused(&id, false)?;
        return Err(AppError::new("Не удалось поставить загрузку на паузу"));
    }
    state.snapshot_for_tab(favicon_revision, records_revision)
}

#[tauri::command]
pub async fn download_resume(
    favicon_revision: Option<u64>,
    records_revision: Option<u64>,
    state: State<'_, AppState>,
    app: AppHandle,
    id: String,
) -> AppResult<BrowserSnapshot> {
    state.set_download_paused(&id, false)?;
    // Движок сам поднимет воркеры и докачает недостающие куски.
    #[cfg(windows)]
    if crate::download_engine::resume(&id) {
        return state.snapshot_for_tab(favicon_revision, records_revision);
    }
    let path = state.active_download_path(&id)?;
    if !run_download_action(&app, &path, DownloadAction::Resume) {
        state.mark_download_resume_failed(&id)?;
        return Err(AppError::new("Не удалось продолжить загрузку"));
    }
    state.snapshot_for_tab(favicon_revision, records_revision)
}

#[tauri::command]
pub async fn download_cancel(
    favicon_revision: Option<u64>,
    records_revision: Option<u64>,
    state: State<'_, AppState>,
    app: AppHandle,
    id: String,
) -> AppResult<BrowserSnapshot> {
    #[cfg(windows)]
    if crate::download_engine::cancel(&id) {
        state.mark_download_cancelled(&id)?;
        return state.snapshot_for_tab(favicon_revision, records_revision);
    }
    let path = state.active_download_path(&id)?;
    state.mark_download_cancelled(&id)?;
    run_download_action(&app, &path, DownloadAction::Cancel);
    state.snapshot_for_tab(favicon_revision, records_revision)
}

/// Удаляет файл завершённой загрузки в корзину. Путь берётся из store по id.
#[tauri::command]
pub async fn download_delete(
    favicon_revision: Option<u64>,
    records_revision: Option<u64>,
    state: State<'_, AppState>,
    id: String,
) -> AppResult<BrowserSnapshot> {
    let path = state.completed_download_path(&id)?;
    move_to_recycle_bin(&path)?;
    state.mark_download_deleted(&id)?;
    state.snapshot_for_tab(favicon_revision, records_revision)
}

#[tauri::command]
pub async fn download_open(state: State<'_, AppState>, id: String) -> AppResult<()> {
    let path = state.completed_download_path(&id)?;
    if !confirm_risky_download(&path) {
        return Ok(());
    }
    open_download(&path, OpenMode::File)
}

#[tauri::command]
pub async fn download_show(state: State<'_, AppState>, id: String) -> AppResult<()> {
    open_download(&state.completed_download_path(&id)?, OpenMode::Folder)
}

#[tauri::command]
pub async fn open_protection_history() -> AppResult<()> {
    #[cfg(target_os = "windows")]
    {
        use windows::{core::w, Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL}};
        // Only launch this fixed system page. Never accept a URI from a download.
        let result = unsafe {
            ShellExecuteW(None, w!("open"), w!("windowsdefender://fullhistory/"), None, None, SW_SHOWNORMAL)
        };
        if result.0 as isize > 32 {
            return Ok(());
        }
    }
    Err(AppError::new("Не удалось открыть журнал защиты Windows"))
}

#[cfg(test)]
mod tests {
    use super::is_risky_download;
    use std::path::Path;

    #[test]
    fn risky_download_extensions_are_detected() {
        for name in [
            "setup.EXE",
            "patch.msi",
            "run.bat",
            "run.cmd",
            "script.PS1",
            "page.vbs",
            "page.js",
            "screen.scr",
            "shortcut.lnk",
            "lib.jar",
            "pack.msix",
            "pack.msixbundle",
            "pack.appx",
            "pack.appxbundle",
            "launch.appref-ms",
            "launch.application",
            "site.url",
            "folder.scf",
            "script.py",
            "script.pyw",
            "manual.chm",
            "disk.iso",
            "disk.img",
            "disk.vhd",
            "disk.vhdx",
        ] {
            assert!(is_risky_download(Path::new(name)), "{name}");
        }
        assert!(!is_risky_download(Path::new("photo.png")));
        assert!(!is_risky_download(Path::new("archive.zip")));
    }
}
