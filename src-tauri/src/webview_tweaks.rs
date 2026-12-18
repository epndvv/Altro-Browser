//! Настройки WebView2, которые Tauri не пробрасывает через WebviewBuilder.

/// Действие над живой загрузкой WebView2.
#[derive(Clone, Copy, Debug)]
pub enum DownloadAction {
    Pause,
    Resume,
    Cancel,
}

#[cfg(windows)]
use std::{
    collections::HashMap,
    sync::{Mutex, OnceLock},
};

/// COM-объект операции привязан к UI-потоку WebView2, поэтому вызывать его
/// методы можно только через `AppHandle::run_on_main_thread`. Обёртка нужна лишь
/// для хранения в общем реестре, доступ к ней всегда идёт с главного потока.
#[cfg(windows)]
struct OperationHandle(
    webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2DownloadOperation,
);

#[cfg(windows)]
unsafe impl Send for OperationHandle {}
#[cfg(windows)]
unsafe impl Sync for OperationHandle {}

#[cfg(windows)]
fn download_operations() -> &'static Mutex<HashMap<String, OperationHandle>> {
    static OPERATIONS: OnceLock<Mutex<HashMap<String, OperationHandle>>> = OnceLock::new();
    OPERATIONS.get_or_init(|| Mutex::new(HashMap::new()))
}

#[cfg(windows)]
fn remember_download_operation(
    path: &str,
    operation: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2DownloadOperation,
) {
    if path.is_empty() {
        return;
    }
    if let Ok(mut map) = download_operations().lock() {
        map.insert(path.to_string(), OperationHandle(operation.clone()));
    }
}

/// Снимает операцию после завершения/отмены: handle больше не нужен.
pub fn forget_download_operation(path: &str) {
    #[cfg(windows)]
    if let Ok(mut map) = download_operations().lock() {
        map.remove(path);
    }
    #[cfg(not(windows))]
    let _ = path;
}

/// Pause/Resume/Cancel по пути операции. Вызывать только на главном потоке.
#[cfg(windows)]
pub fn control_download(path: &str, action: DownloadAction) -> bool {
    // Клонируем handle и отпускаем реестр до COM-вызова: StateChanged может
    // прийти синхронно изнутри Pause/Resume/Cancel и попытаться снять операцию.
    let operation = {
        let Ok(map) = download_operations().lock() else {
            return false;
        };
        let Some(handle) = map.get(path) else {
            return false;
        };
        handle.0.clone()
    };
    unsafe {
        match action {
            DownloadAction::Pause => operation.Pause().is_ok(),
            DownloadAction::Resume => operation.Resume().is_ok(),
            DownloadAction::Cancel => operation.Cancel().is_ok(),
        }
    }
}

#[cfg(not(windows))]
pub fn control_download(_path: &str, _action: DownloadAction) -> bool {
    false
}

/// Отключаем встроенные сочетания по умолчанию. Исключения для сайтов
/// разрешаем по одному в track_accelerators.
#[cfg(windows)]
pub fn disable_browser_accelerators(webview: &tauri::Webview<tauri::Wry>) {
    use tauri::webview::PlatformWebview;
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Settings3;
    use windows::core::Interface;

    let _ = webview.with_webview(|platform: PlatformWebview| unsafe {
        let controller = platform.controller();
        if let Ok(core) = controller.CoreWebView2() {
            if let Ok(settings) = core.Settings() {
                if let Ok(settings3) = settings.cast::<ICoreWebView2Settings3>() {
                    let _ = settings3.SetAreBrowserAcceleratorKeysEnabled(false);
                }
            }
        }
    });
}

#[cfg(not(windows))]
pub fn disable_browser_accelerators(_webview: &tauri::Webview<tauri::Wry>) {}

/// Выключает стандартное меню WebView2 и ставит лёгкое нативное меню Altro.
/// Меню создаётся через Win32 popup: без HTML overlay и без IPC в страницы.
#[cfg(windows)]
pub fn configure_context_menus(webview: &tauri::Webview<tauri::Wry>, links: Option<(crate::state::AppState, tauri::AppHandle)>) {
    use tauri::webview::PlatformWebview;
    use webview2_com::{
        ContextMenuRequestedEventHandler, CoTaskMemPWSTR,
        Microsoft::Web::WebView2::Win32::{ICoreWebView2_11, ICoreWebView2Settings},
    };
    use windows::{core::Interface, Win32::Foundation::POINT};
    use windows::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, TrackPopupMenu, MF_DISABLED,
        MF_GRAYED, MF_SEPARATOR, MF_STRING, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON,
    };

    const CMD_BACK: usize = 1;
    const CMD_FORWARD: usize = 2;
    const CMD_RELOAD: usize = 3;
    const CMD_COPY: usize = 4;
    const CMD_PASTE: usize = 5;
    const CMD_BACKGROUND: usize = 6;
    let source = webview.label().to_owned();

    fn label(value: &str) -> Vec<u16> {
        value.encode_utf16().chain([0]).collect()
    }

    let _ = webview.with_webview(move |platform: PlatformWebview| unsafe {
        let controller = platform.controller();
        let Ok(core) = controller.CoreWebView2() else {
            return;
        };

        if let Ok(settings) = core.Settings() {
            if let Ok(settings) = settings.cast::<ICoreWebView2Settings>() {
                // Disabling this setting also disables ContextMenuRequested.
                let _ = settings.SetAreDefaultContextMenusEnabled(true);
            }
        }

        let Ok(core11) = core.cast::<ICoreWebView2_11>() else {
            return;
        };

        let mut hwnd = Default::default();
        let _ = controller.ParentWindow(&mut hwnd);

        let mut token = 0i64;
        let _ = core11.add_ContextMenuRequested(
            &ContextMenuRequestedEventHandler::create(Box::new(move |core, args| {
                let Some(core) = core else {
                    return Ok(());
                };
                let Some(args) = args else {
                    return Ok(());
                };

                args.SetHandled(true)?;

                let link = args.ContextMenuTarget().ok().and_then(|target| {
                    let mut uri = windows::core::PWSTR::null();
                    target.LinkUri(&mut uri).ok()?;
                    tauri::Url::parse(&webview2_com::take_pwstr(uri)).ok()
                }).filter(|u| matches!(u.scheme(), "http" | "https"));

                let menu = CreatePopupMenu()?;
                if links.is_some() && link.is_some() {
                    AppendMenuW(menu, MF_STRING, CMD_BACKGROUND, windows::core::PCWSTR(label("Открыть ссылку в фоновой вкладке").as_ptr()))?;
                    AppendMenuW(menu, MF_SEPARATOR, 0, windows::core::PCWSTR::null())?;
                }
                let mut can_back = Default::default();
                let mut can_forward = Default::default();
                let _ = core.CanGoBack(&mut can_back);
                let _ = core.CanGoForward(&mut can_forward);

                let disabled = MF_GRAYED | MF_DISABLED;
                AppendMenuW(
                    menu,
                    MF_STRING | if can_back.as_bool() { Default::default() } else { disabled },
                    CMD_BACK,
                    windows::core::PCWSTR(label("Назад").as_ptr()),
                )?;
                AppendMenuW(
                    menu,
                    MF_STRING | if can_forward.as_bool() { Default::default() } else { disabled },
                    CMD_FORWARD,
                    windows::core::PCWSTR(label("Вперёд").as_ptr()),
                )?;
                AppendMenuW(menu, MF_STRING, CMD_RELOAD, windows::core::PCWSTR(label("Обновить").as_ptr()))?;
                AppendMenuW(menu, MF_SEPARATOR, 0, windows::core::PCWSTR::null())?;
                AppendMenuW(menu, MF_STRING, CMD_COPY, windows::core::PCWSTR(label("Копировать").as_ptr()))?;
                AppendMenuW(menu, MF_STRING, CMD_PASTE, windows::core::PCWSTR(label("Вставить").as_ptr()))?;

                let mut point = POINT::default();
                if GetCursorPos(&mut point).is_err() {
                    let _ = args.Location(&mut point);
                }

                let command = TrackPopupMenu(
                    menu,
                    TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
                    point.x,
                    point.y,
                    None,
                    hwnd,
                    None,
                )
                .0 as usize;
                let _ = DestroyMenu(menu);

                match command {
                    CMD_BACKGROUND => {
                        if let (Some((state, app)), Some(url)) = (&links, link) {
                            let _ = state.open_link(app.clone(), &source, url, true);
                        }
                    }
                    CMD_BACK => {
                        let _ = core.GoBack();
                    }
                    CMD_FORWARD => {
                        let _ = core.GoForward();
                    }
                    CMD_RELOAD => {
                        let _ = core.Reload();
                    }
                    CMD_COPY => {
                        let script = CoTaskMemPWSTR::from("document.execCommand('copy')");
                        let _ = core.ExecuteScript(*script.as_ref().as_pcwstr(), None);
                    }
                    CMD_PASTE => {
                        let script = CoTaskMemPWSTR::from("document.execCommand('paste')");
                        let _ = core.ExecuteScript(*script.as_ref().as_pcwstr(), None);
                    }
                    _ => {}
                }

                Ok(())
            })),
            &mut token,
        );
    });
}

#[cfg(not(windows))]
pub fn configure_context_menus(_webview: &tauri::Webview<tauri::Wry>, _links: Option<(crate::state::AppState, tauri::AppHandle)>) {}

/// История WebView2 — источник правды для Back/Forward.
#[cfg(windows)]
pub fn go_back(webview: &tauri::Webview<tauri::Wry>) {
    navigate_history(webview, false);
}

#[cfg(windows)]
pub fn go_forward(webview: &tauri::Webview<tauri::Wry>) {
    navigate_history(webview, true);
}

#[cfg(windows)]
fn navigate_history(webview: &tauri::Webview<tauri::Wry>, forward: bool) {
    use tauri::webview::PlatformWebview;

    let _ = webview.with_webview(move |platform: PlatformWebview| unsafe {
        if let Ok(core) = platform.controller().CoreWebView2() {
            if forward {
                let _ = core.GoForward();
            } else {
                let _ = core.GoBack();
            }
        }
    });
}

#[cfg(not(windows))]
pub fn go_back(_webview: &tauri::Webview<tauri::Wry>) {}

#[cfg(not(windows))]
pub fn go_forward(_webview: &tauri::Webview<tauri::Wry>) {}

/// Пробрасывает горячие клавиши из вкладки в хром: у контентных WebView нет IPC,
/// поэтому действие приходит событием, а хром выполняет его так же, как keydown.
#[cfg(windows)]
pub fn track_accelerators(
    webview: &tauri::Webview<tauri::Wry>,
    app: tauri::AppHandle,
    state: crate::state::AppState,
) {
    use tauri::{webview::PlatformWebview, Emitter};
    use webview2_com::{
        AcceleratorKeyPressedEventHandler,
        Microsoft::Web::WebView2::Win32::{
            COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN, COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN,
        },
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState;

    const VK_LEFT: u32 = 0x25;
    const VK_RIGHT: u32 = 0x27;
    const VK_ESCAPE: u32 = 0x1b;
    const VK_SHIFT: i32 = 0x10;
    const VK_CONTROL: i32 = 0x11;
    const VK_MENU: i32 = 0x12;

    let chrome = webview.label() == "chrome";
    let focus_state = state.clone();

    let _ = webview.with_webview(move |platform: PlatformWebview| unsafe {
        let mut token = 0i64;
        let handler = AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else {
                return Ok(());
            };
            let mut kind = COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN;
            args.KeyEventKind(&mut kind)?;
            if kind != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
                && kind != COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN
            {
                return Ok(());
            }

            let mut status = Default::default();
            args.PhysicalKeyStatus(&mut status)?;

            let mut key = 0u32;
            args.VirtualKey(&mut key)?;
            // AltGr приходит как Ctrl+Alt — это не Ctrl для горячих клавиш.
            let alt = GetKeyState(VK_MENU) < 0;
            let ctrl = GetKeyState(VK_CONTROL) < 0 && !alt;
            let shift = GetKeyState(VK_SHIFT) < 0;

            if let Some(tool) = crate::page_controls::PageTool::shortcut(key, ctrl, alt, shift) {
                args.SetHandled(true)?;
                if !status.WasKeyDown.as_bool() {
                    let action = tool.action();
                    let _ = app.emit_to("chrome", crate::state::HOTKEY_EVENT, action);
                    if !chrome && action == "find" {
                        let _ = state.focus_chrome();
                    }
                }
                return Ok(());
            }
            // Остальные сочетания в интерфейсе обрабатывает App.tsx.
            if chrome { return Ok(()); }

            let action = if ctrl {
                match key {
                    0x09 if shift => Some("previous-tab"),
                    0x09 => Some("next-tab"),
                    0x31..=0x39 if !shift => Some(["tab-1","tab-2","tab-3","tab-4","tab-5","tab-6","tab-7","tab-8","tab-9"][(key - 0x31) as usize]),
                    0x30 | 0x60 if !shift => Some("zoom-reset"),
                    0xbb | 0x6b => Some("zoom-in"),
                    0xbd | 0x6d if !shift => Some("zoom-out"),
                    0x4e if shift => Some("new-private-tab"),
                    0x4b => Some("palette"), // K
                    // Ctrl+Shift+T восстанавливает вкладку, а не открывает новую.
                    0x54 if shift => Some("reopen-tab"), // T
                    0x54 => Some("new-tab"),             // T
                    0x57 => Some("close-tab"),           // W
                    0x4c => Some("omnibox"),             // L
                    0x52 => Some("reload"),              // R
                    0x44 => Some("bookmark"),            // D
                    0x48 => Some("history"),             // H
                    0x4a => Some("downloads"),           // J
                    _ => None,
                }
            } else if alt {
                match key {
                    VK_LEFT => Some("back"),
                    VK_RIGHT => Some("forward"),
                    _ => None,
                }
            } else if key == VK_ESCAPE {
                // '/' intentionally stays a normal character: only Chrome's
                // omnibox handles it, never a page's text field.
                Some("escape")
            } else {
                None
            };

            if let Some(action) = action {
                // Esc должен дойти до страницы; хром лишь закрывает своё меню.
                if action != "escape" {
                    args.SetHandled(true)?;
                }
                if status.WasKeyDown.as_bool() { return Ok(()); }
                if matches!(action, "palette" | "omnibox" | "new-tab" | "new-private-tab") {
                    // Queue the DOM handoff before MoveFocus: otherwise the first
                    // printable key can reach chrome before it clears the old URL.
                    let _ = app.emit_to("chrome", crate::state::HOTKEY_EVENT, action);
                    let _ = focus_state.focus_chrome();
                } else {
                    let _ = app.emit_to("chrome", crate::state::HOTKEY_EVENT, action);
                }
            }
            Ok(())
        }));
        let _ = platform
            .controller()
            .add_AcceleratorKeyPressed(&handler, &mut token);
    });
}

#[cfg(not(windows))]
pub fn track_accelerators(
    _webview: &tauri::Webview<tauri::Wry>,
    _app: tauri::AppHandle,
    _state: crate::state::AppState,
) {
}

/// Меняет порядок WebView2 относительно дочерних WebView вкладок.
/// Хром занимает всё окно, но его нижняя часть прозрачна: когда хром сверху,
/// страница остаётся видна, а меню/палитра/загрузки рисуются поверх неё.
#[cfg(windows)]
pub fn set_webview_zorder(webview: &tauri::Webview<tauri::Wry>, top: bool) {
    use tauri::webview::PlatformWebview;
    use windows::Win32::{
        Foundation::HWND,
        UI::WindowsAndMessaging::{
            SetWindowPos, HWND_BOTTOM, HWND_TOP, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
        },
    };

    let _ = webview.with_webview(move |platform: PlatformWebview| unsafe {
        let controller = platform.controller();
        let mut hwnd = HWND::default();
        if controller.ParentWindow(&mut hwnd).is_ok() {
            let position = if top { HWND_TOP } else { HWND_BOTTOM };
            let _ = SetWindowPos(
                hwnd,
                Some(position),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    });
}

#[cfg(not(windows))]
pub fn set_webview_zorder(_webview: &tauri::Webview<tauri::Wry>, _top: bool) {}

/// История и адрес вкладки приходят из WebView2: `SourceChanged` ловит
/// редиректы и клики по ссылкам, `HistoryChanged` — SPA-переходы (`pushState`).
#[cfg(windows)]
pub fn track_navigation(
    webview: &tauri::Webview<tauri::Wry>,
    state: crate::state::AppState,
    app: tauri::AppHandle,
    tab_id: String,
    private: bool,
) {
    use tauri::webview::PlatformWebview;
    use webview2_com::{
        HistoryChangedEventHandler, SourceChangedEventHandler,
    };

    let _ = webview.with_webview(move |platform: PlatformWebview| unsafe {
        let Ok(core) = platform.controller().CoreWebView2() else {
            return;
        };

        let mut source_token = 0i64;
        if let Err(e) = crate::page_controls::install(&platform, &core, &state, &app, &tab_id, private) {
            crate::diagnostics::event("webview.configure.failed", serde_json::json!({"tab":tab_id,"hresult":e.code().0}));
        }
        let source_state = state.clone();
        let source_id = tab_id.clone();
        let _ = core.add_SourceChanged(
            &SourceChangedEventHandler::create(Box::new(move |core, _| {
                let Some(core) = core else {
                    return Ok(());
                };
                sync_navigation(&core, &source_state, &source_id)
            })),
            &mut source_token,
        );

        let mut history_token = 0i64;
        let _ = core.add_HistoryChanged(
            &HistoryChangedEventHandler::create(Box::new(move |core, _| {
                let Some(core) = core else {
                    return Ok(());
                };
                sync_navigation(&core, &state, &tab_id)
            })),
            &mut history_token,
        );

    });
}

#[cfg(windows)]
unsafe fn sync_navigation(
    core: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2,
    state: &crate::state::AppState,
    tab_id: &str,
) -> windows::core::Result<()> {
    use webview2_com::take_pwstr;
    use windows::core::PWSTR;

    let mut source = PWSTR::null();
    core.Source(&mut source)?;
    let url = take_pwstr(source);

    let mut can_back = Default::default();
    let mut can_forward = Default::default();
    core.CanGoBack(&mut can_back)?;
    core.CanGoForward(&mut can_forward)?;

    let _ = state.navigation_changed(
        tab_id,
        &url,
        can_back.as_bool(),
        can_forward.as_bool(),
    );
    Ok(())
}

#[cfg(not(windows))]
pub fn track_navigation(
    _webview: &tauri::Webview<tauri::Wry>,
    _state: crate::state::AppState,
    _app: tauri::AppHandle,
    _tab_id: String,
    _private: bool,
) {
}

#[cfg(windows)]
fn download_failure(reason: webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON) -> Option<&'static str> {
    use webview2_com::Microsoft::Web::WebView2::Win32::*;
    match reason {
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_MALICIOUS => Some("antivirus"),
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_NO_SPACE => Some("diskFull"),
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_ACCESS_DENIED => Some("accessDenied"),
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_SECURITY_CHECK_FAILED => Some("securityCheck"),
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_DISCONNECTED => Some("offline"),
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_TIMEOUT => Some("timeout"),
        _ => None,
    }
}

#[cfg(all(test, windows))]
#[test]
fn antivirus_requires_a_positive_detection() {
    use webview2_com::Microsoft::Web::WebView2::Win32::*;
    assert_eq!(download_failure(COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_MALICIOUS), Some("antivirus"));
    assert_eq!(download_failure(COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_SECURITY_CHECK_FAILED), Some("securityCheck"));
    assert_eq!(download_failure(COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON::default()), None);
}

/// Подписываемся на WebView2 `DownloadStarting` и читаем точный прогресс
/// (`BytesReceived` / `TotalBytesToReceive`). Tauri пробрасывает только
/// события «началась»/«завершилась», поэтому этот слой нужен для процента.
#[cfg(windows)]
pub fn track_download_progress(
    webview: &tauri::Webview<tauri::Wry>,
    state: crate::state::AppState,
) {
    use tauri::webview::PlatformWebview;
    use webview2_com::{
        take_pwstr, BytesReceivedChangedEventHandler, DownloadStartingEventHandler,
        Microsoft::Web::WebView2::Win32::{
            ICoreWebView2_4, COREWEBVIEW2_DOWNLOAD_STATE, COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED,
            COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS,
        },
        StateChangedEventHandler,
    };
    use windows::core::{Interface, PWSTR};

    let _ = webview.with_webview(move |platform: PlatformWebview| unsafe {
        let controller = platform.controller();
        let Ok(core) = controller.CoreWebView2() else {
            return;
        };
        let Ok(core4) = core.cast::<ICoreWebView2_4>() else {
            return;
        };

        let mut token = 0i64;
        let _ = core4.add_DownloadStarting(
            &DownloadStartingEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else {
                    return Ok(());
                };
                let operation = args.DownloadOperation()?;
                let mut uri = PWSTR::null();
                operation.Uri(&mut uri)?;
                let url = take_pwstr(uri);

                // Один URL может качаться несколько раз — ключом служит путь
                // конкретной операции, а не адрес.
                let mut result = PWSTR::null();
                args.ResultFilePath(&mut result)?;
                let path = take_pwstr(result);

                // Управление (пауза/продолжение/отмена) идёт по тому же пути.
                remember_download_operation(&path, &operation);

                let progress_state = state.clone();
                let progress_url = url.clone();
                let progress_path = path.clone();

                let finish_state = state.clone();
                let finish_path = path.clone();
                let mut finish_token = 0i64;
                let _ = operation.add_StateChanged(
                    &StateChangedEventHandler::create(Box::new(move |active, _| {
                        let Some(active) = active else {
                            return Ok(());
                        };
                        let mut download_state = COREWEBVIEW2_DOWNLOAD_STATE::default();
                        active.State(&mut download_state)?;
                        if download_state == COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS {
                            return Ok(());
                        }
                        // При ошибке wry отдаёт path=None, но конкретная операция
                        // знает свой путь ещё с DownloadStarting.
                        let final_path = if finish_path.is_empty() {
                            let mut result = PWSTR::null();
                            let _ = active.ResultFilePath(&mut result);
                            take_pwstr(result)
                        } else {
                            finish_path.clone()
                        };
                        if download_state == COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED {
                            let _ = finish_state.finish_download_operation(
                                &final_path,
                                true,
                            );
                            forget_download_operation(&final_path);
                        } else {
                            // Пауза и отмена уже выставили своё состояние в Rust;
                            // для сетевой ошибки запись станет failed.
                            let mut can_resume = Default::default();
                            let _ = active.CanResume(&mut can_resume);
                            let mut code = Default::default();
                            let reason = active.InterruptReason(&mut code).ok().and_then(|_| download_failure(code));
                            let resumable = can_resume.as_bool() && reason != Some("antivirus");
                            let _ = finish_state.finish_download_interrupted(
                                &final_path,
                                resumable,
                                reason,
                            );
                            // Прерванную, но возобновляемую операцию оставляем:
                            // кнопка «Продолжить» вызывает Resume на этом handle.
                            if !resumable {
                                forget_download_operation(&final_path);
                            }
                        }
                        Ok(())
                    })),
                    &mut finish_token,
                );

                let mut progress_token = 0i64;
                let _ = operation.add_BytesReceivedChanged(
                    &BytesReceivedChangedEventHandler::create(Box::new(move |active, _| {
                        let Some(active) = active else {
                            return Ok(());
                        };
                        let mut received = 0i64;
                        let mut total = 0i64;
                        active.BytesReceived(&mut received)?;
                        active.TotalBytesToReceive(&mut total)?;
                        let _ = progress_state.update_download_progress(
                            &progress_path,
                            &progress_url,
                            received.max(0) as u64,
                            total,
                        );
                        Ok(())
                    })),
                    &mut progress_token,
                );

                Ok(())
            })),
            &mut token,
        );
    });
}

#[cfg(not(windows))]
pub fn track_download_progress(
    _webview: &tauri::Webview<tauri::Wry>,
    _state: crate::state::AppState,
) {
}

/// Подписываемся на `FaviconChanged` и кладём PNG иконку сайта в состояние вкладки.
/// webview2-com уже содержит нужные COM-интерфейсы, отдельный плагин не нужен.
#[cfg(windows)]
pub fn track_favicon(
    webview: &tauri::Webview<tauri::Wry>,
    state: crate::state::AppState,
    tab_id: String,
) {
    use base64::Engine;
    use tauri::webview::PlatformWebview;
    use webview2_com::{
        FaviconChangedEventHandler, GetFaviconCompletedHandler,
        Microsoft::Web::WebView2::Win32::{
            ICoreWebView2_15, COREWEBVIEW2_FAVICON_IMAGE_FORMAT_PNG,
        },
    };
    use windows::core::Interface;

    let _ = webview.with_webview(move |platform: PlatformWebview| unsafe {
        let controller = platform.controller();
        let Ok(core) = controller.CoreWebView2() else {
            return;
        };
        let Ok(core15) = core.cast::<ICoreWebView2_15>() else {
            return;
        };

        let mut token = 0i64;
        let favicon_core = core15.clone();
        let handler = FaviconChangedEventHandler::create(Box::new(move |_, _| {
            let icon_state = state.clone();
            let icon_id = tab_id.clone();

            let completed = GetFaviconCompletedHandler::create(Box::new(move |hr, stream| {
                hr?;
                let Some(stream) = stream else {
                    return Ok(());
                };

                let mut bytes = Vec::new();
                let mut buffer = [0u8; 4096];
                loop {
                    let mut read = 0u32;
                    stream
                        .Read(
                            buffer.as_mut_ptr() as *mut core::ffi::c_void,
                            buffer.len() as u32,
                            Some(&mut read),
                        )
                        .ok()?;
                    if read == 0 {
                        break;
                    }
                    bytes.extend_from_slice(&buffer[..read as usize]);
                }
                if bytes.is_empty() {
                    return Ok(());
                }

                let data_url = format!(
                    "data:image/png;base64,{}",
                    base64::engine::general_purpose::STANDARD.encode(&bytes)
                );
                let _ = icon_state.set_favicon(&icon_id, &data_url);
                icon_state.schedule_emit();
                Ok(())
            }));

            favicon_core.GetFavicon(COREWEBVIEW2_FAVICON_IMAGE_FORMAT_PNG, &completed)?;
            Ok(())
        }));

        let _ = core15.add_FaviconChanged(&handler, &mut token);
    });
}

#[cfg(not(windows))]
pub fn track_favicon(
    _webview: &tauri::Webview<tauri::Wry>,
    _state: crate::state::AppState,
    _tab_id: String,
) {
}

/// Скрипт для очень приблизительной проверки несохранённой формы.
///
/// WebView2 не умеет надёжно отвечать на вопрос «есть ли несохранённые
/// изменения», поэтому смотрим только на верхний документ: поле, значение
/// которого отличается от значения по умолчанию, считается грязным.
/// Не видны cross-origin iframe, shadow DOM, изменения только в JS-состоянии
/// и предзаполненные поля, которые пользователь очистил и вернул как было.
#[cfg(windows)]
const FORM_PROBE_SCRIPT: &str = r#"
(function () {
  try {
    if (document.readyState === "loading") return "unknown";
    var fields = document.querySelectorAll(
      'input, textarea, select, [contenteditable=""], [contenteditable="true"], ' +
      '[contenteditable="plaintext-only"]'
    );
    for (var i = 0; i < fields.length; i++) {
      var el = fields[i];
      if (el.disabled || el.readOnly) continue;
      var tag = el.tagName;
      if (tag === "INPUT") {
        var type = (el.type || "text").toLowerCase();
        if (type === "hidden" || type === "submit" || type === "button" ||
            type === "reset" || type === "image" || type === "file") continue;
        if (type === "checkbox" || type === "radio") {
          if (el.checked !== el.defaultChecked) return "dirty";
          continue;
        }
        if (el.value !== el.defaultValue) return "dirty";
      } else if (tag === "TEXTAREA") {
        if (el.value !== el.defaultValue) return "dirty";
      } else if (tag === "SELECT") {
        for (var j = 0; j < el.options.length; j++) {
          if (el.options[j].selected !== el.options[j].defaultSelected) return "dirty";
        }
      } else if (el.isContentEditable) {
        if ((el.textContent || "").trim().length > 0) return "dirty";
      }
    }
    return "clean";
  } catch (e) {
    return "unknown";
  }
})();
"#;

/// Продолжает WebView2 после сна. Это не перезагрузка: страница, история и
/// позиция скролла остаются теми же, WebView2 просто снимает паузу.
#[cfg(windows)]
pub fn resume(webview: &tauri::Webview<tauri::Wry>) {
    use tauri::webview::PlatformWebview;
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2_19, ICoreWebView2_3, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
    };
    use windows::core::Interface;

    let _ = webview.with_webview(|platform: PlatformWebview| unsafe {
        if let Ok(core) = platform.controller().CoreWebView2() {
            // Сначала возвращаем обычный уровень памяти, потом снимаем паузу.
            if let Ok(core19) = core.cast::<ICoreWebView2_19>() {
                let _ =
                    core19.SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL);
            }
            if let Ok(core3) = core.cast::<ICoreWebView2_3>() {
                let _ = core3.Resume();
            }
        }
    });
}

#[cfg(not(windows))]
pub fn resume(_webview: &tauri::Webview<tauri::Wry>) {}

/// Возвращает WebView2 обычный уровень памяти после неудавшегося усыпления.
/// Нужен, когда `TrySuspend` отказал: вкладка остаётся работать, и низкий
/// уровень памяти ей больше не нужен.
#[cfg(windows)]
pub fn restore_memory(webview: &tauri::Webview<tauri::Wry>) {
    use tauri::webview::PlatformWebview;
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2_19, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
    };
    use windows::core::Interface;

    let _ = webview.with_webview(|platform: PlatformWebview| unsafe {
        if let Ok(core) = platform.controller().CoreWebView2() {
            if let Ok(core19) = core.cast::<ICoreWebView2_19>() {
                let _ =
                    core19.SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL);
            }
        }
    });
}

#[cfg(not(windows))]
pub fn restore_memory(_webview: &tauri::Webview<tauri::Wry>) {}

/// As soon as a tab goes to the background, tell WebView2 to prefer a lower
/// memory footprint. This is cheaper and less disruptive than full suspend;
/// the existing suspend timer may still pause the page later.
#[cfg(windows)]
pub fn lower_memory(webview: &tauri::Webview<tauri::Wry>) {
    use tauri::webview::PlatformWebview;
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2_19, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
    };
    use windows::core::Interface;

    let _ = webview.with_webview(|platform: PlatformWebview| unsafe {
        if let Ok(core) = platform.controller().CoreWebView2() {
            if let Ok(core19) = core.cast::<ICoreWebView2_19>() {
                let _ =
                    core19.SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW);
            }
        }
    });
}

#[cfg(not(windows))]
pub fn lower_memory(_webview: &tauri::Webview<tauri::Wry>) {}

/// Проверяет звук и форму и, если всё спокойно, пытается усыпить WebView2.
/// Любая ошибка или старый WebView2 просто оставляют вкладку работать.
#[cfg(windows)]
pub fn probe_and_suspend(
    webview: &tauri::Webview<tauri::Wry>,
    state: crate::state::AppState,
    tab_id: String,
) {
    use crate::tab_sleep::{AudioState, FormState, SleepAction};
    use tauri::webview::PlatformWebview;
    use webview2_com::{
        CoTaskMemPWSTR, ExecuteScriptCompletedHandler,
        Microsoft::Web::WebView2::Win32::{
            ICoreWebView2_19, ICoreWebView2_3, ICoreWebView2_8,
            COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
            COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
        },
        TrySuspendCompletedHandler,
    };
    use windows::core::Interface;

    let fallback_state = state.clone();
    let fallback_id = tab_id.clone();
    let completed = webview.with_webview(move |platform: PlatformWebview| unsafe {
        let core = match platform.controller().CoreWebView2() {
            Ok(core) => core,
            Err(_) => {
                state.finish_sleep_probe(&tab_id);
                return;
            }
        };
        // Без ICoreWebView2_3 усыпление невозможно: молча живём дальше.
        let core3 = match core.cast::<ICoreWebView2_3>() {
            Ok(core3) => core3,
            Err(_) => {
                state.finish_sleep_probe(&tab_id);
                return;
            }
        };
        // Понижение уровня памяти есть только в новых WebView2 (105+).
        let core19 = core.cast::<ICoreWebView2_19>().ok();

        let audio = match core.cast::<ICoreWebView2_8>() {
            Ok(core8) => {
                let mut playing = Default::default();
                match core8.IsDocumentPlayingAudio(&mut playing) {
                    Ok(()) if playing.as_bool() => AudioState::Playing,
                    Ok(()) => AudioState::Silent,
                    Err(_) => AudioState::Unknown,
                }
            }
            Err(_) => AudioState::Unknown,
        };

        // Если слышно звук или состояние неизвестно, JS даже не запускаем.
        if audio != AudioState::Silent {
            state.finish_sleep_probe(&tab_id);
            return;
        }

        let script_state = state.clone();
        let script_id = tab_id.clone();
        let script_completed =
            ExecuteScriptCompletedHandler::create(Box::new(move |hr, result| {
                let form = match hr {
                    Ok(()) => crate::tab_sleep::parse_form_state(&result),
                    Err(_) => FormState::Unknown,
                };
                let facts = match script_state.sleep_facts(&script_id, audio, form, true) {
                    Ok(Some(facts)) => facts,
                    _ => {
                        script_state.finish_sleep_probe(&script_id);
                        return Ok(());
                    }
                };
                if crate::tab_sleep::decide(facts) != SleepAction::Suspend {
                    script_state.finish_sleep_probe(&script_id);
                    return Ok(());
                }

                let suspend_state = script_state.clone();
                let suspend_id = script_id.clone();
                let fail_state = script_state.clone();
                let fail_id = script_id.clone();
                let suspend_completed =
                    TrySuspendCompletedHandler::create(Box::new(move |hr, success| {
                        // false — WebView2 сам решил не спать (например, идёт
                        // воспроизведение). Это не ошибка браузера.
                        suspend_state.finish_suspend(&suspend_id, hr.is_ok() && success);
                        Ok(())
                    }));
                // Перед паузой просим WebView2 отдать лишнюю память.
                if let Some(core19) = &core19 {
                    let _ = core19
                        .SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW);
                }
                if core3.TrySuspend(&suspend_completed).is_err() {
                    if let Some(core19) = &core19 {
                        let _ = core19.SetMemoryUsageTargetLevel(
                            COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
                        );
                    }
                    fail_state.finish_sleep_probe(&fail_id);
                }
                Ok(())
            }));

        let script = CoTaskMemPWSTR::from(FORM_PROBE_SCRIPT);
        if core
            .ExecuteScript(*script.as_ref().as_pcwstr(), &script_completed)
            .is_err()
        {
            state.finish_sleep_probe(&tab_id);
        }
    });

    if completed.is_err() {
        fallback_state.finish_sleep_probe(&fallback_id);
    }
}

#[cfg(not(windows))]
pub fn probe_and_suspend(
    _webview: &tauri::Webview<tauri::Wry>,
    state: crate::state::AppState,
    tab_id: String,
) {
    state.finish_sleep_probe(&tab_id);
}
