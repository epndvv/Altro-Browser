//! Настройки WebView2, которые Tauri не пробрасывает через WebviewBuilder.

/// Действие над живой загрузкой WebView2.
#[derive(Clone, Copy, Debug)]
pub enum DownloadAction {
    Pause,
    Resume,
    Cancel,
}

#[cfg(windows)]
use std::{cell::RefCell, collections::HashMap};
#[cfg(windows)]
use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2DownloadOperation;
#[cfg(windows)]
use windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY;

// Ссылки COM создаются и освобождаются только в UI-потоке WebView2.
#[cfg(windows)]
thread_local! {
    static OPERATIONS: RefCell<HashMap<String, ICoreWebView2DownloadOperation>> = RefCell::default();
}

#[cfg(windows)]
fn current_operation(path: &str, operation: &ICoreWebView2DownloadOperation) -> bool {
    path.is_empty() || OPERATIONS.with(|ops| ops.borrow().get(path) == Some(operation))
}

#[cfg(windows)]
fn forget_download_operation(path: &str, operation: &ICoreWebView2DownloadOperation) {
    OPERATIONS.with(|ops| {
        let mut ops = ops.borrow_mut();
        if ops.get(path) == Some(operation) {
            ops.remove(path);
        }
    });
}

/// Перед Cancel исключаем операцию из реестра. Синхронный StateChanged
/// отменяемой операции не должен переводить запись движка в failed.
#[cfg(windows)]
pub(crate) fn release_native_download(path: &str) -> bool {
    use webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS;
    let Some(operation) = OPERATIONS.with(|ops| ops.borrow().get(path).cloned()) else {
        return false;
    };
    let mut status = Default::default();
    let (mut received, mut total) = (0, 0);
    unsafe {
        // Если проверка затянулась и WebView2 уже скачал заметную часть,
        // оставляем ему файл, чтобы не терять полученные байты.
        if operation.State(&mut status).is_err()
            || status != COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS
            || operation.BytesReceived(&mut received).is_err()
            || operation.TotalBytesToReceive(&mut total).is_err()
            || received < 0
            || received >= total / 8
            || !current_operation(path, &operation)
        {
            return false;
        }
        forget_download_operation(path, &operation);
        if operation.Cancel().is_ok() {
            return true;
        }
    }
    OPERATIONS.with(|ops| {
        ops.borrow_mut().entry(path.to_owned()).or_insert(operation);
    });
    false
}

/// Pause/Resume/Cancel по пути операции. Вызывать только на главном потоке.
#[cfg(windows)]
pub fn control_download(path: &str, action: DownloadAction) -> bool {
    // Клонируем handle и отпускаем реестр до COM-вызова: StateChanged может
    // прийти синхронно изнутри Pause/Resume/Cancel и попытаться снять операцию.
    let Some(operation) = OPERATIONS.with(|ops| ops.borrow().get(path).cloned()) else {
        return false;
    };
    unsafe {
        match action {
            DownloadAction::Pause => operation.Pause().is_ok(),
            DownloadAction::Resume => operation.Resume().is_ok(),
            DownloadAction::Cancel => {
                if operation.Cancel().is_err() {
                    return false;
                }
                forget_download_operation(path, &operation);
                true
            }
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
    use webview2_com::Microsoft::Web::WebView2::Win32::{ICoreWebView2Settings3, ICoreWebView2Settings4};
    use windows::core::Interface;

    let chrome = webview.label() == "chrome";
    let _ = webview.with_webview(move |platform: PlatformWebview| unsafe {
        let controller = platform.controller();
        if let Ok(core) = controller.CoreWebView2() {
            if let Ok(settings) = core.Settings() {
                if chrome {
                    if let Ok(forms) = settings.cast::<ICoreWebView2Settings4>() {
                        let _ = forms.SetIsPasswordAutosaveEnabled(false);
                        let _ = forms.SetIsGeneralAutofillEnabled(false);
                    }
                }
                if let Ok(settings3) = settings.cast::<ICoreWebView2Settings3>() {
                    let _ = settings3.SetAreBrowserAcceleratorKeysEnabled(false);
                }
            }
        }
    });
}

#[cfg(not(windows))]
pub fn disable_browser_accelerators(_webview: &tauri::Webview<tauri::Wry>) {}

#[cfg(windows)]
pub fn track_fullscreen(webview: &tauri::Webview<tauri::Wry>, state: crate::state::AppState) {
    use webview2_com::ContainsFullScreenElementChangedEventHandler;

    let id = webview.label().to_owned();
    let _ = webview.with_webview(move |platform| unsafe {
        let Ok(core) = platform.controller().CoreWebView2() else { return };
        let handler = ContainsFullScreenElementChangedEventHandler::create(Box::new(move |sender, _| {
            let Some(sender) = sender else { return Ok(()) };
            let mut fullscreen = Default::default();
            sender.ContainsFullScreenElement(&mut fullscreen)?;
            // Tauri handles the native window. Altro owns the child WebView layout.
            if let Err(error) = state.set_tab_fullscreen(&id, fullscreen.as_bool()) {
                eprintln!("altro: fullscreen layout failed: {error}");
            }
            Ok(())
        }));
        let mut token = 0;
        if let Err(error) = core.add_ContainsFullScreenElementChanged(&handler, &mut token) {
            eprintln!("altro: fullscreen event registration failed: {error}");
        }
    });
}

#[cfg(not(windows))]
pub fn track_fullscreen(_webview: &tauri::Webview<tauri::Wry>, _state: crate::state::AppState) {}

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

#[cfg(windows)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AcceleratorModifiers {
    Plain,
    Ctrl,
    CtrlShift,
    Alt,
    Shift,
}

#[cfg(windows)]
impl AcceleratorModifiers {
    fn from_key_state(ctrl: bool, alt: bool, shift: bool, win: bool) -> Option<Self> {
        // Windows reports AltGr as Ctrl+Alt. Leave those and Win combinations alone.
        match (ctrl, alt, shift, win) {
            (false, false, false, false) => Some(Self::Plain),
            (true, false, false, false) => Some(Self::Ctrl),
            (true, false, true, false) => Some(Self::CtrlShift),
            (false, true, false, false) => Some(Self::Alt),
            (false, false, true, false) => Some(Self::Shift),
            _ => None,
        }
    }
}

#[cfg(windows)]
fn accelerator_action(
    chrome: bool,
    key: VIRTUAL_KEY,
    modifiers: AcceleratorModifiers,
) -> Option<&'static str> {
    use AcceleratorModifiers::*;
    use windows::Win32::UI::Input::KeyboardAndMouse::*;

    match (modifiers, key) {
        (Ctrl, VK_F) => Some("find"),
        (Plain, VK_F12) => Some("inspector"),
        (Ctrl, VK_TAB | VK_NEXT) => Some("next-tab"),
        (CtrlShift, VK_TAB) | (Ctrl, VK_PRIOR) => Some("previous-tab"),
        (CtrlShift, VK_PRIOR) => Some("move-left"),
        (CtrlShift, VK_NEXT) => Some("move-right"),
        (Ctrl, VK_F4) => Some("close-tab"),
        (Plain, VK_F5) => Some("reload"),
        (Ctrl | Shift, VK_F5) => Some("hard-reload"),
        (Plain, VK_F6) => Some("omnibox"),
        (Plain, VK_F11) => Some("fullscreen"),
        // Chrome uses DOM keydown for the rest. Content WebViews have no IPC.
        _ if chrome => None,
        (Ctrl, VK_0 | VK_NUMPAD0) => Some("zoom-reset"),
        (Ctrl | CtrlShift, VK_OEM_PLUS | VK_ADD) => Some("zoom-in"),
        (Ctrl, VK_OEM_MINUS | VK_SUBTRACT) => Some("zoom-out"),
        (Ctrl, digit) if (VK_1.0..=VK_9.0).contains(&digit.0) => {
            const TABS: [&str; 9] = [
                "tab-1", "tab-2", "tab-3", "tab-4", "tab-5", "tab-6", "tab-7", "tab-8", "tab-9",
            ];
            Some(TABS[usize::from(digit.0 - VK_1.0)])
        }
        (CtrlShift, VK_N | VK_P) => Some("new-private-tab"),
        (Ctrl, VK_K) => Some("palette"),
        (Ctrl, VK_T) => Some("new-tab"),
        (CtrlShift, VK_T) => Some("reopen-tab"),
        (Ctrl, VK_W) => Some("close-tab"),
        (CtrlShift, VK_W) => Some("close-window"),
        (Ctrl, VK_L | VK_E) | (Alt, VK_D) => Some("omnibox"),
        (Ctrl, VK_R) => Some("reload"),
        (CtrlShift, VK_R) => Some("hard-reload"),
        (Ctrl, VK_D) => Some("bookmark"),
        (Ctrl, VK_H) => Some("history"),
        (Ctrl, VK_J) => Some("downloads"),
        (Ctrl, VK_P) => Some("print"),
        (Ctrl, VK_S) => Some("save-page"),
        (CtrlShift, VK_I | VK_J | VK_C) => Some("inspector"),
        (Plain, VK_F3) | (Ctrl, VK_G) => Some("find-next"),
        (Shift, VK_F3) | (CtrlShift, VK_G) => Some("find-previous"),
        (CtrlShift, VK_DELETE) => Some("clear-data"),
        (Alt, VK_F | VK_E) => Some("menu"),
        (Alt, VK_LEFT) => Some("back"),
        (Alt, VK_RIGHT) => Some("forward"),
        (Alt, VK_HOME) => Some("home"),
        (Plain, VK_ESCAPE) => Some("escape"),
        _ => None,
    }
}

#[cfg(all(test, windows))]
#[test]
fn native_shortcuts_route_each_combination_to_one_handler() {
    use AcceleratorModifiers::*;
    use windows::Win32::UI::Input::KeyboardAndMouse::*;

    for (key, modifiers, action) in [
        (VK_F, Ctrl, "find"),
        (VK_F12, Plain, "inspector"),
        (VK_F5, Plain, "reload"),
        (VK_F5, Shift, "hard-reload"),
        (VK_F5, Ctrl, "hard-reload"),
        (VK_TAB, Ctrl, "next-tab"),
        (VK_TAB, CtrlShift, "previous-tab"),
        (VK_PRIOR, Ctrl, "previous-tab"),
        (VK_NEXT, Ctrl, "next-tab"),
        (VK_PRIOR, CtrlShift, "move-left"),
        (VK_NEXT, CtrlShift, "move-right"),
        (VK_F4, Ctrl, "close-tab"),
        (VK_F6, Plain, "omnibox"),
        (VK_F11, Plain, "fullscreen"),
    ] {
        assert_eq!(accelerator_action(true, key, modifiers), Some(action));
        assert_eq!(accelerator_action(false, key, modifiers), Some(action));
    }

    for (key, modifiers, action) in [
        (VK_R, Ctrl, "reload"),
        (VK_R, CtrlShift, "hard-reload"),
        (VK_E, Ctrl, "omnibox"),
        (VK_D, Alt, "omnibox"),
        (VK_HOME, Alt, "home"),
        (VK_W, Ctrl, "close-tab"),
        (VK_W, CtrlShift, "close-window"),
        (VK_T, Ctrl, "new-tab"),
        (VK_T, CtrlShift, "reopen-tab"),
        (VK_N, CtrlShift, "new-private-tab"),
        (VK_P, CtrlShift, "new-private-tab"),
        (VK_P, Ctrl, "print"),
        (VK_S, Ctrl, "save-page"),
        (VK_J, Ctrl, "downloads"),
        (VK_C, CtrlShift, "inspector"),
        (VK_I, CtrlShift, "inspector"),
        (VK_J, CtrlShift, "inspector"),
        (VK_F3, Plain, "find-next"),
        (VK_G, Ctrl, "find-next"),
        (VK_F3, Shift, "find-previous"),
        (VK_G, CtrlShift, "find-previous"),
        (VK_DELETE, CtrlShift, "clear-data"),
        (VK_E, Alt, "menu"),
        (VK_F, Alt, "menu"),
        (VK_1, Ctrl, "tab-1"),
        (VK_9, Ctrl, "tab-9"),
        (VK_OEM_PLUS, CtrlShift, "zoom-in"),
        (VK_NUMPAD0, Ctrl, "zoom-reset"),
        (VK_ESCAPE, Plain, "escape"),
    ] {
        assert_eq!(accelerator_action(false, key, modifiers), Some(action));
        assert_eq!(accelerator_action(true, key, modifiers), None);
    }

    for (key, modifiers) in [
        (VK_F4, Alt),
        (VK_F, Plain),
        (VK_F, CtrlShift),
        (VK_F11, Shift),
        (VK_F12, Ctrl),
        (VK_N, Ctrl),
        (VK_C, Ctrl),
        (VK_V, Ctrl),
        (VK_DELETE, Ctrl),
        (VK_OEM_2, Plain),
        (VK_TAB, Plain),
        (VK_TAB, Shift),
    ] {
        assert_eq!(accelerator_action(false, key, modifiers), None);
        assert_eq!(accelerator_action(true, key, modifiers), None);
    }
}

#[cfg(all(test, windows))]
#[test]
fn unsupported_native_modifiers_are_left_to_windows_and_text_input() {
    use AcceleratorModifiers as Modifiers;

    assert_eq!(Modifiers::from_key_state(true, true, false, false), None);
    assert_eq!(Modifiers::from_key_state(true, true, true, false), None);
    assert_eq!(Modifiers::from_key_state(false, true, true, false), None);
    assert_eq!(Modifiers::from_key_state(true, false, false, true), None);
    assert_eq!(Modifiers::from_key_state(false, false, false, true), None);
    assert_eq!(
        Modifiers::from_key_state(true, false, true, false),
        Some(Modifiers::CtrlShift)
    );
}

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
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetKeyState, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
    };

    let chrome = webview.label() == "chrome";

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
            let Ok(key) = u16::try_from(key) else {
                return Ok(());
            };
            let pressed = |key: VIRTUAL_KEY| GetKeyState(i32::from(key.0)) < 0;
            let Some(modifiers) = AcceleratorModifiers::from_key_state(
                pressed(VK_CONTROL),
                pressed(VK_MENU),
                pressed(VK_SHIFT),
                pressed(VK_LWIN) || pressed(VK_RWIN),
            ) else {
                return Ok(());
            };
            let Some(action) = accelerator_action(chrome, VIRTUAL_KEY(key), modifiers) else {
                return Ok(());
            };
            // Esc reaches the page. Other handled keys do not reach DOM keydown.
            if action != "escape" {
                args.SetHandled(true)?;
            }
            if status.WasKeyDown.as_bool() {
                return Ok(());
            }
            // Queue the DOM handoff before MoveFocus so the requested field is ready
            // when the user types the next character.
            let _ = app.emit_to("chrome", crate::state::HOTKEY_EVENT, action);
            if !chrome
                && matches!(
                    action,
                    "palette" | "omnibox" | "new-tab" | "new-private-tab" | "find"
                        | "find-next" | "find-previous"
                )
            {
                let _ = state.focus_chrome();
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

// WebView2 must return from DownloadStarting before showing a modal dialog.
// COM references remain on its STA thread; a posted event drains dialogs serially.
#[cfg(windows)]
thread_local! {
    static SAVE_DIALOGS: RefCell<std::collections::VecDeque<Box<dyn FnOnce()>>> = RefCell::default();
    static SAVE_DIALOG_RUNNING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(windows)]
fn drain_save_dialogs() {
    if SAVE_DIALOG_RUNNING.with(|running| running.replace(true)) { return; }
    while let Some(task) = SAVE_DIALOGS.with(|queue| queue.borrow_mut().pop_front()) {
        task();
    }
    SAVE_DIALOG_RUNNING.with(|running| running.set(false));
}

#[cfg(windows)]
fn queue_save_dialog(app: &tauri::AppHandle, task: Box<dyn FnOnce()>) -> bool {
    SAVE_DIALOGS.with(|queue| queue.borrow_mut().push_back(task));
    if SAVE_DIALOG_RUNNING.with(|running| running.get()) { return true; }
    let app = app.clone();
    if std::thread::Builder::new().name("altro-save-dialog".into())
        .spawn(move || { let _ = app.run_on_main_thread(drain_save_dialogs); }).is_err() {
        SAVE_DIALOGS.with(|queue| { queue.borrow_mut().pop_back(); });
        return false;
    }
    true
}

#[cfg(windows)]
pub(crate) fn queue_download_folder_dialog(
    app: &tauri::AppHandle,
    initial: Option<String>,
    sender: std::sync::mpsc::Sender<crate::error::AppResult<Option<String>>>,
) -> bool {
    let handle = app.clone();
    queue_save_dialog(app, Box::new(move || {
        let _ = sender.send(choose_download_folder(&handle, initial));
    }))
}

#[cfg(windows)]
fn choose_download_folder(app: &tauri::AppHandle, initial: Option<String>) -> crate::error::AppResult<Option<String>> {
    use crate::error::AppError;
    use tauri::Manager;
    use windows::core::HSTRING;
    use windows::Win32::{
        Foundation::HWND,
        System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER},
        UI::Shell::{FileOpenDialog, IFileOpenDialog, IShellItem, SHCreateItemFromParsingName,
            FOS_PICKFOLDERS, FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR, FOS_PATHMUSTEXIST,
            FOS_DONTADDTORECENT, SIGDN_FILESYSPATH},
    };
    let unavailable = |_| AppError::new("Не удалось открыть окно выбора папки");
    let owner = app.get_window("main").and_then(|w| w.hwnd().ok())
        .ok_or_else(|| AppError::new("Окно Altro недоступно"))?;
    let initial = initial.or_else(|| app.path().download_dir().ok().map(|p| p.to_string_lossy().into_owned()));
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).map_err(unavailable)?;
        dialog.SetOptions(dialog.GetOptions().map_err(unavailable)? | FOS_PICKFOLDERS
            | FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR | FOS_PATHMUSTEXIST | FOS_DONTADDTORECENT).map_err(unavailable)?;
        dialog.SetTitle(&HSTRING::from("Выберите папку загрузок")).map_err(unavailable)?;
        if let Some(initial) = initial {
            if let Ok(folder) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(&initial), None) {
                let _ = dialog.SetFolder(&folder);
            }
        }
        if let Err(error) = dialog.Show(Some(HWND(owner.0))) {
            if error.code().0 as u32 == 0x800704c7 { return Ok(None); }
            return Err(unavailable(error));
        }
        let path = dialog.GetResult().map_err(unavailable)?.GetDisplayName(SIGDN_FILESYSPATH).map_err(unavailable)?;
        Ok(Some(webview2_com::take_pwstr(path)))
    }
}

// A configured folder uses a fresh filename when a previous or active download
// already occupies it. If it disappears, ask for a location instead of silently
// saving in another folder.
#[cfg(windows)]
fn destination_in_folder(folder: &str, suggested: &str, state: &crate::state::AppState) -> Option<String> {
    use std::path::Path;
    let directory = Path::new(folder);
    if !directory.is_absolute() || !directory.is_dir() { return None; }
    let file = Path::new(suggested).file_name()?;
    let file = Path::new(file);
    let stem = file.file_stem()?.to_string_lossy();
    let extension = file.extension().map(|ext| format!(".{}", ext.to_string_lossy())).unwrap_or_default();
    let active = state.active_download_paths().ok()?;
    for n in 0..1000 {
        let candidate = if n == 0 { directory.join(file) } else { directory.join(format!("{stem} ({n}){extension}")) };
        let name = candidate.to_string_lossy().into_owned();
        if !candidate.try_exists().unwrap_or(true)
            && !Path::new(&format!("{name}.crdownload")).try_exists().unwrap_or(true)
            && !Path::new(&format!("{name}.part")).try_exists().unwrap_or(true)
            && !active.iter().any(|p| p.to_lowercase() == name.to_lowercase())
        {
            return Some(name);
        }
    }
    None
}

#[cfg(windows)]
fn choose_download_location(app: &tauri::AppHandle, suggested: &str) -> Option<String> {
    use tauri::Manager;
    use windows::core::HSTRING;
    use windows::Win32::{
        Foundation::HWND,
        System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER},
        UI::Shell::{FileSaveDialog, IFileSaveDialog, IShellItem, SHCreateItemFromParsingName,
            FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR, FOS_OVERWRITEPROMPT, FOS_PATHMUSTEXIST, FOS_DONTADDTORECENT,
            SIGDN_FILESYSPATH},
    };
    use std::path::Path;
    let path = Path::new(suggested);
    let owner = match app.get_window("main").and_then(|w| w.hwnd().ok()) {
        Some(owner) => owner,
        None => { crate::diagnostics::event("save_dialog_no_owner", serde_json::json!({})); return None; }
    };
    let checked = |stage: &str, error: windows::core::Error| {
        crate::diagnostics::event(stage, serde_json::json!({"code": format!("{:#x}", error.code().0)}));
        error
    };
    unsafe {
        let dialog: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).map_err(|e| checked("save_dialog_create_error", e)).ok()?;
        let options = dialog.GetOptions().map_err(|e| checked("save_dialog_options_error", e)).ok()?;
        dialog.SetOptions(options | FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR
            | FOS_OVERWRITEPROMPT | FOS_PATHMUSTEXIST | FOS_DONTADDTORECENT).map_err(|e| checked("save_dialog_set_options_error", e)).ok()?;
        dialog.SetTitle(&HSTRING::from("Сохранить файл")).map_err(|e| checked("save_dialog_title_error", e)).ok()?;
        if let Some(name) = path.file_name() {
            dialog.SetFileName(&HSTRING::from(name)).map_err(|e| checked("save_dialog_name_error", e)).ok()?;
        }
        if let Some(parent) = path.parent() {
            if let Ok(folder) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(parent.as_os_str()), None) {
                let _ = dialog.SetFolder(&folder);
            }
        }
        crate::diagnostics::event("save_dialog_show", serde_json::json!({}));
        dialog.Show(Some(HWND(owner.0))).map_err(|e| checked("save_dialog_closed", e)).ok()?;
        crate::diagnostics::event("save_dialog_selected", serde_json::json!({}));
        let selected = dialog.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let selected = webview2_com::take_pwstr(selected);
        (!selected.is_empty() && Path::new(&selected).is_absolute()).then_some(selected)
    }
}

/// Подписываемся на WebView2 `DownloadStarting` и читаем точный прогресс
/// (`BytesReceived` / `TotalBytesToReceive`). Tauri пробрасывает только
/// события «началась»/«завершилась», поэтому этот слой нужен для процента.
#[cfg(windows)]
pub fn track_download_progress(
    webview: &tauri::Webview<tauri::Wry>,
    state: crate::state::AppState,
    private: bool,
) {
    use tauri::webview::PlatformWebview;
    use webview2_com::{
        take_pwstr, BytesReceivedChangedEventHandler, DownloadStartingEventHandler,
        Microsoft::Web::WebView2::Win32::{
            ICoreWebView2_4, COREWEBVIEW2_DOWNLOAD_STATE,
            COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED, COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS,
        },
        StateChangedEventHandler,
    };
    use tauri::Manager;
    use windows::core::{Interface, PWSTR};

    let app = webview.app_handle().clone();
    let tab_id = webview.label().to_owned();
    let _ = webview.with_webview(move |platform: PlatformWebview| unsafe {
        let controller = platform.controller();
        let Ok(core) = controller.CoreWebView2() else {
            return;
        };
        let Ok(core4) = core.cast::<ICoreWebView2_4>() else {
            return;
        };

        let candidate = if private {
            None
        } else {
            crate::download_engine::browser::observe(&core).ok()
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

                let folder = state.download_folder();
                let custom_path = folder.as_deref().and_then(|folder| destination_in_folder(folder, &path, &state));
                let prompt = state.ask_download_location() || (folder.is_some() && custom_path.is_none());
                let register_state = state.clone();
                let register_app = app.clone();
                let register_url = url.clone();
                let register_operation = operation.clone();
                let register_candidate = candidate.clone();
                let register = move |path: String| {
                    let state = register_state;
                    let app = register_app;
                    let url = register_url;
                    let operation = register_operation;
                    let candidate = register_candidate;
                    // Управление (пауза/продолжение/отмена) идёт по тому же пути.
                    if !path.is_empty() {
                        OPERATIONS.with(|ops| ops.borrow_mut().insert(path.clone(), operation.clone()));
                    }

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
                            // Запоздалое событие отменённой загрузки не должно завершить её повтор.
                            if !current_operation(&finish_path, &active) {
                                return Ok(());
                            }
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
                                forget_download_operation(&final_path, &active);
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
                                    forget_download_operation(&final_path, &active);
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
                            if !current_operation(&progress_path, &active) {
                                return Ok(());
                            }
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

                    if let Some(candidate) = &candidate {
                        let response = candidate.borrow_mut().take(&url);
                        if let Some(response) = response {
                            response.try_accelerate(&app, &state, &url, &path, &operation);
                        }
                    }
                };
                if !prompt {
                    if let Some(selected) = custom_path {
                        use windows::core::HSTRING;
                        if args.SetResultFilePath(&HSTRING::from(&selected)).is_err()
                            || args.SetHandled(true).is_err()
                            || state.start_download(&tab_id, &url, std::path::Path::new(&selected)).is_err() {
                            let _ = args.SetCancel(true);
                        } else {
                            register(selected);
                        }
                    } else {
                        register(path);
                    }
                    return Ok(());
                }
                let path = custom_path.unwrap_or(path);
                crate::diagnostics::event("save_dialog_requested", serde_json::json!({}));
                let deferral = args.GetDeferral()?;
                let dialog_args = args.clone();
                let dialog_deferral = deferral.clone();
                let dialog_app = app.clone();
                let dialog_state = state.clone();
                let dialog_tab = tab_id.clone();
                let dialog_url = url.clone();
                let scheduled = queue_save_dialog(&app, Box::new(move || {
                    use windows::core::HSTRING;
                    let chosen = choose_download_location(&dialog_app, &path);
                    let accepted = chosen.and_then(|selected| {
                        dialog_args.SetResultFilePath(&HSTRING::from(&selected)).ok()?;
                        dialog_args.SetHandled(true).ok()?;
                        dialog_state.start_download(&dialog_tab, &dialog_url, std::path::Path::new(&selected)).ok()?;
                        register(selected);
                        Some(())
                    }).is_some();
                    if !accepted { let _ = dialog_args.SetCancel(true); }
                    let _ = dialog_deferral.Complete();
                }));
                if !scheduled {
                    let _ = args.SetCancel(true);
                    let _ = deferral.Complete();
                }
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
    _private: bool,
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
        let handler = FaviconChangedEventHandler::create(Box::new(move |sender, _| {
            let Some(sender) = sender else { return Ok(()) };
            let favicon_core = sender.cast::<ICoreWebView2_15>()?;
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

/// При показе возвращаем обычный режим памяти до возобновления страницы.
#[cfg(windows)]
pub fn set_page_activity(webview: &tauri::Webview<tauri::Wry>, visible: bool, resume: bool) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2_19, ICoreWebView2_3, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
    };
    use windows::core::Interface;

    let _ = webview.with_webview(move |platform| unsafe {
        let Ok(core) = platform.controller().CoreWebView2() else { return };
        if let Ok(memory) = core.cast::<ICoreWebView2_19>() {
            let level = if visible {
                COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
            } else {
                COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
            };
            let _ = memory.SetMemoryUsageTargetLevel(level);
        }
        if resume {
            if let Ok(sleep) = core.cast::<ICoreWebView2_3>() {
                let _ = sleep.Resume();
            }
        }
    });
}

#[cfg(not(windows))]
pub fn set_page_activity(_webview: &tauri::Webview<tauri::Wry>, _visible: bool, _resume: bool) {}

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
