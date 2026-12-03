use crate::{error::AppResult, models::BrowserSnapshot, state::AppState};
use std::{ffi::OsStr, path::Path, process::Command};
#[cfg(target_os = "windows")]
use std::{ffi::OsString, os::windows::process::CommandExt};
use tauri::{AppHandle, State};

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
                    .raw_arg(OsString::from(format!(
                        "/select,\"{}\"",
                        path.display()
                    )))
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
                Command::new("xdg-open").arg(path.parent().unwrap_or(path)).spawn()?;
            }
        }
    }

    Ok(())
}

/// Расширения, которые могут выполнить код при открытии файла.
fn is_risky_download(path: &Path) -> bool {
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
    let caption = wide("Lupin — предупреждение");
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

/// Команды — тонкий слой: валидация + вызов сервиса, без бизнес-логики.
#[tauri::command]
pub async fn snapshot(state: State<'_, AppState>) -> AppResult<BrowserSnapshot> {
    state.snapshot()
}

#[tauri::command]
pub async fn tab_new(state: State<'_, AppState>, app: AppHandle) -> AppResult<BrowserSnapshot> {
    state.create_tab()?;
    let snapshot = state.snapshot()?;
    state.schedule_emit(app);
    Ok(snapshot)
}

#[tauri::command]
pub async fn tab_close(
    state: State<'_, AppState>,
    app: AppHandle,
    id: String,
) -> AppResult<BrowserSnapshot> {
    state.close_unpinned_tab_loaded(app.clone(), &id)?;
    let snapshot = state.snapshot()?;
    state.schedule_emit(app);
    Ok(snapshot)
}

/// Пункт «Закрыть» в контекстном меню может закрыть и закреплённую вкладку.
#[tauri::command]
pub async fn tab_close_force(
    state: State<'_, AppState>,
    app: AppHandle,
    id: String,
) -> AppResult<BrowserSnapshot> {
    state.close_tab_loaded(app.clone(), &id)?;
    let snapshot = state.snapshot()?;
    state.schedule_emit(app);
    Ok(snapshot)
}

#[tauri::command]
pub async fn tab_pin(
    state: State<'_, AppState>,
    app: AppHandle,
    id: String,
    pinned: bool,
) -> AppResult<BrowserSnapshot> {
    state.set_pinned(&id, pinned)?;
    let snapshot = state.snapshot()?;
    state.schedule_emit(app);
    Ok(snapshot)
}

#[tauri::command]
pub async fn tab_close_others(
    state: State<'_, AppState>,
    app: AppHandle,
    id: String,
) -> AppResult<BrowserSnapshot> {
    state.close_other_tabs(&id)?;
    // Если целевая вкладка закреплена и восстанавливалась без WebView,
    // это закрытие всё равно считается её первым выбором.
    state.select_tab_loaded(app.clone(), &id)?;
    let snapshot = state.snapshot()?;
    state.schedule_emit(app);
    Ok(snapshot)
}

#[tauri::command]
pub async fn tab_close_right(
    state: State<'_, AppState>,
    app: AppHandle,
    id: String,
) -> AppResult<BrowserSnapshot> {
    state.close_tabs_to_right(&id)?;
    state.select_tab_loaded(app.clone(), &id)?;
    let snapshot = state.snapshot()?;
    state.schedule_emit(app);
    Ok(snapshot)
}

#[tauri::command]
pub async fn tab_select(
    state: State<'_, AppState>,
    app: AppHandle,
    id: String,
) -> AppResult<BrowserSnapshot> {
    state.select_tab_loaded(app.clone(), &id)?;
    let snapshot = state.snapshot()?;
    state.schedule_emit(app);
    Ok(snapshot)
}

#[tauri::command]
pub async fn nav_to(
    state: State<'_, AppState>,
    app: AppHandle,
    id: String,
    input: String,
) -> AppResult<BrowserSnapshot> {
    state.navigate(app.clone(), &id, &input)?;
    let snapshot = state.snapshot()?;
    state.schedule_emit(app);
    Ok(snapshot)
}

#[tauri::command]
pub async fn nav_back(
    state: State<'_, AppState>,
    app: AppHandle,
    id: String,
) -> AppResult<BrowserSnapshot> {
    state.back(&id)?;
    let snapshot = state.snapshot()?;
    state.schedule_emit(app);
    Ok(snapshot)
}

#[tauri::command]
pub async fn nav_forward(
    state: State<'_, AppState>,
    app: AppHandle,
    id: String,
) -> AppResult<BrowserSnapshot> {
    state.forward(&id)?;
    let snapshot = state.snapshot()?;
    state.schedule_emit(app);
    Ok(snapshot)
}

#[tauri::command]
pub async fn nav_reload(
    state: State<'_, AppState>,
    app: AppHandle,
    id: String,
) -> AppResult<BrowserSnapshot> {
    state.reload(&id)?;
    let snapshot = state.snapshot()?;
    state.schedule_emit(app);
    Ok(snapshot)
}

#[tauri::command]
pub async fn ui_overlay(
    state: State<'_, AppState>,
    app: AppHandle,
    active: bool,
) -> AppResult<BrowserSnapshot> {
    if active {
        state.show_overlay()?;
    } else {
        state.hide_overlay()?;
    }
    let snapshot = state.snapshot()?;
    state.schedule_emit(app);
    Ok(snapshot)
}

/// Палитра закрылась — клавиатура снова должна работать в активной вкладке.
#[tauri::command]
pub async fn ui_focus_tab(state: State<'_, AppState>) -> AppResult<()> {
    state.focus_active_tab()
}

#[tauri::command]
pub async fn history_clear(
    state: State<'_, AppState>,
    app: AppHandle,
) -> AppResult<BrowserSnapshot> {
    state.clear_history()?;
    let snapshot = state.snapshot()?;
    state.schedule_emit(app);
    Ok(snapshot)
}

#[tauri::command]
pub async fn bookmark_toggle(
    state: State<'_, AppState>,
    app: AppHandle,
    id: String,
) -> AppResult<BrowserSnapshot> {
    state.toggle_bookmark(&id)?;
    let snapshot = state.snapshot()?;
    state.schedule_emit(app);
    Ok(snapshot)
}

/// Добавить или изменить закладку. Валидация адреса — только в Rust.
#[tauri::command]
pub async fn bookmark_save(
    state: State<'_, AppState>,
    app: AppHandle,
    id: Option<String>,
    title: String,
    url: String,
) -> AppResult<BrowserSnapshot> {
    let url = state.save_bookmark(id.as_deref(), &title, &url)?;
    state.maybe_refresh_bookmark_icon(app.clone(), &url);
    let snapshot = state.snapshot()?;
    state.schedule_emit(app);
    Ok(snapshot)
}

#[tauri::command]
pub async fn bookmark_remove(
    state: State<'_, AppState>,
    app: AppHandle,
    id: String,
) -> AppResult<BrowserSnapshot> {
    state.remove_bookmark(&id)?;
    let snapshot = state.snapshot()?;
    state.schedule_emit(app);
    Ok(snapshot)
}

#[tauri::command]
pub async fn downloads_clear(
    state: State<'_, AppState>,
    app: AppHandle,
) -> AppResult<BrowserSnapshot> {
    state.clear_downloads()?;
    let snapshot = state.snapshot()?;
    state.schedule_emit(app);
    Ok(snapshot)
}

#[tauri::command]
pub async fn downloads_remove(
    state: State<'_, AppState>,
    app: AppHandle,
    id: String,
) -> AppResult<BrowserSnapshot> {
    state.remove_download(&id)?;
    let snapshot = state.snapshot()?;
    state.schedule_emit(app);
    Ok(snapshot)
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
