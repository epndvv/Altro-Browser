//! Altro renders both panels in the trusted chrome WebView. The inspected
//! document never receives an IPC bridge or a remote debugging endpoint.
use crate::{
    error::{AppError, AppResult},
    state::AppState,
};
use serde_json::{json, Value};
use std::cell::RefCell;
use tauri::{AppHandle, Emitter, Manager, State, Webview};
use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::core::{Interface, Result, HSTRING, PWSTR};

fn check_chrome(caller: &Webview) -> AppResult<()> {
    if caller.label() != "chrome" {
        return Err(AppError::new("Недоступно со страницы"));
    }
    Ok(())
}

// Settings and normal tabs share the default profile, even with no site open.
#[tauri::command]
pub async fn clear_site_cache(webview: Webview) -> AppResult<()> {
    check_chrome(&webview)?;
    let (tx, mut rx) = tauri::async_runtime::channel(1);
    webview.with_webview(move |platform| unsafe {
        let start = || -> Result<()> {
            let core = platform.controller().CoreWebView2()?.cast::<ICoreWebView2_13>()?;
            let profile = core.Profile()?.cast::<ICoreWebView2Profile2>()?;
            let reply = tx.clone();
            let done = ClearBrowsingDataCompletedHandler::create(Box::new(move |result| {
                let _ = reply.try_send(result);
                Ok(())
            }));
            profile.ClearBrowsingData(COREWEBVIEW2_BROWSING_DATA_KINDS_DISK_CACHE, &done)
        };
        if let Err(error) = start() {
            let _ = tx.try_send(Err(error));
        }
    })?;
    rx.recv().await
        .ok_or_else(|| AppError::new("WebView2 не подтвердил очистку кэша"))?
        .map_err(|error| AppError::new(format!("WebView2: {error}")))
}

#[tauri::command]
pub async fn browser_fullscreen(webview: Webview, state: State<'_, AppState>, enabled: bool) -> AppResult<bool> {
    check_chrome(&webview)?;
    state.browser_fullscreen(enabled)
}

#[tauri::command]
pub async fn page_action(webview: Webview, state: State<'_, AppState>, id: String, action: String) -> AppResult<()> {
    let view = target(&webview, &state, &id, false)?;
    let (tx, mut rx) = tauri::async_runtime::channel(1);
    view.with_webview(move |platform| unsafe {
        let run = || -> Result<()> {
            let core = platform.controller().CoreWebView2()?;
            let reply = tx.clone();
            match action.as_str() {
                "hard-reload" => {
                    // This request alone bypasses the HTTP cache. Never disable it globally.
                    let done = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |hr, _| {
                        let _ = reply.try_send(hr);
                        Ok(())
                    }));
                    core.CallDevToolsProtocolMethod(&HSTRING::from("Page.reload"),
                        &HSTRING::from(r#"{"ignoreCache":true}"#), &done)
                }
                "print" => {
                    core.cast::<ICoreWebView2_16>()?.ShowPrintUI(COREWEBVIEW2_PRINT_DIALOG_KIND_BROWSER)?;
                    let _ = reply.try_send(Ok(()));
                    Ok(())
                }
                "save-page" => {
                    let done = ShowSaveAsUICompletedHandler::create(Box::new(move |hr, result| {
                        let _ = reply.try_send(hr.and_then(|_| match result {
                            COREWEBVIEW2_SAVE_AS_UI_RESULT_SUCCESS | COREWEBVIEW2_SAVE_AS_UI_RESULT_CANCELLED => Ok(()),
                            _ => Err(windows::core::Error::from(windows::Win32::Foundation::E_FAIL)),
                        }));
                        Ok(())
                    }));
                    core.cast::<ICoreWebView2_25>()?.ShowSaveAsUI(&done)
                }
                _ => Err(windows::core::Error::from(windows::Win32::Foundation::E_INVALIDARG)),
            }
        };
        if let Err(error) = run() {
            let _ = tx.try_send(Err(error));
        }
    })?;
    rx.recv().await.ok_or_else(|| AppError::new("Вкладка закрыта"))?
        .map_err(|error| AppError::new(format!("WebView2: {error}")))
}

fn target(caller: &Webview, state: &AppState, id: &str, cleanup: bool) -> AppResult<Webview> {
    check_chrome(caller)?;
    let view = if cleanup && id.starts_with("tab-") {
        caller.app_handle().get_webview(id)
    } else {
        state.active_webview()?.filter(|v| v.label() == id)
    };
    view.ok_or_else(|| AppError::new("Вкладка недоступна"))
}

#[tauri::command]
pub fn page_dock(
    webview: Webview,
    state: State<'_, AppState>,
    id: String,
    width: u32,
) -> AppResult<()> {
    check_chrome(&webview)?;
    state.resize_dock(&id, width)
}

fn counts(find: &ICoreWebView2Find, app: &AppHandle, id: &str) -> Result<()> {
    let (mut index, mut total) = (-1, 0);
    unsafe {
        find.ActiveMatchIndex(&mut index)?;
        find.MatchCount(&mut total)?;
    }
    let _ = app.emit_to(
        "chrome",
        "altro://matches",
        json!({
            "id": id, "current": index.clamp(0, total.max(0)), "total": total
        }),
    );
    Ok(())
}

pub fn track_find(core: &ICoreWebView2, app: &AppHandle, id: &str) -> Result<()> {
    unsafe {
        let find = core.cast::<ICoreWebView2_28>()?.Find()?;
        let mut token = 0;
        let (handle, tab) = (app.clone(), id.to_owned());
        find.add_ActiveMatchIndexChanged(
            &FindActiveMatchIndexChangedEventHandler::create(Box::new(move |sender, _| {
                if let Some(find) = sender {
                    counts(&find, &handle, &tab)?;
                }
                Ok(())
            })),
            &mut token,
        )?;
        let (handle, tab) = (app.clone(), id.to_owned());
        find.add_MatchCountChanged(
            &FindMatchCountChangedEventHandler::create(Box::new(move |sender, _| {
                if let Some(find) = sender {
                    counts(&find, &handle, &tab)?;
                }
                Ok(())
            })),
            &mut token,
        )
    }
}

#[tauri::command]
pub async fn page_find(
    webview: Webview,
    state: State<'_, AppState>,
    id: String,
    query: String,
    direction: i8,
) -> AppResult<()> {
    let view = target(&webview, &state, &id, query.is_empty())?;
    let app = webview.app_handle().clone();
    let (tx, mut rx) = tauri::async_runtime::channel(1);
    view.with_webview(move |platform| unsafe {
        let run = || -> Result<()> {
            let find = platform
                .controller()
                .CoreWebView2()?
                .cast::<ICoreWebView2_28>()?
                .Find()?;
            if query.is_empty() {
                find.Stop()?;
            } else if direction > 0 {
                find.FindNext()?;
            } else if direction < 0 {
                find.FindPrevious()?;
            } else {
                let options = platform
                    .environment()
                    .cast::<ICoreWebView2Environment15>()?
                    .CreateFindOptions()?;
                options.SetFindTerm(&HSTRING::from(&query))?;
                options.SetSuppressDefaultFindDialog(true)?;
                let reply = tx.clone();
                let session = find.clone();
                let done = FindStartCompletedHandler::create(Box::new(move |result| {
                    let _ = reply.try_send(result.and_then(|_| counts(&session, &app, &id)));
                    Ok(())
                }));
                return find.Start(&options, &done);
            }
            let _ = tx.try_send(Ok(()));
            Ok(())
        };
        if let Err(e) = run() {
            let _ = tx.try_send(Err(e));
        }
    })?;
    rx.recv()
        .await
        .and_then(Result::ok)
        .ok_or_else(|| AppError::new("Поиск недоступен"))
}

// WebView2's event receivers belong to its UI thread. Only subscribe while
// the panel is visible, and release them even if the tab has already closed.
struct Session {
    id: String,
    receivers: Vec<(ICoreWebView2DevToolsProtocolEventReceiver, i64)>,
}

impl Drop for Session {
    fn drop(&mut self) {
        for (receiver, token) in self.receivers.drain(..) {
            unsafe {
                let _ = receiver.remove_DevToolsProtocolEventReceived(token);
            }
        }
    }
}

thread_local! {
    static INSPECTOR: RefCell<Option<Session>> = const { RefCell::new(None) };
}

fn subscribe(core: &ICoreWebView2, app: &AppHandle, id: &str) -> Result<()> {
    let mut session = Session {
        id: id.into(),
        receivers: vec![],
    };
    for name in [
        "DOM.documentUpdated",
        "DOM.setChildNodes",
        "DOM.childNodeInserted",
        "DOM.childNodeRemoved",
        "DOM.childNodeCountUpdated",
        "DOM.attributeModified",
        "DOM.attributeRemoved",
        "DOM.characterDataModified",
        "Overlay.inspectNodeRequested",
        "Overlay.inspectModeCanceled",
        "Runtime.consoleAPICalled",
        "Runtime.exceptionThrown",
    ] {
        let (app, tab) = (app.clone(), id.to_owned());
        let handler =
            DevToolsProtocolEventReceivedEventHandler::create(Box::new(move |_, args| {
                if let Some(args) = args {
                    let mut raw = PWSTR::null();
                    unsafe {
                        args.ParameterObjectAsJson(&mut raw)?;
                    }
                    let data = take_pwstr(raw);
                    let _ = app.emit_to("chrome", "altro://inspector", (&tab, name, data));
                }
                Ok(())
            }));
        unsafe {
            let receiver = core.GetDevToolsProtocolEventReceiver(&HSTRING::from(name))?;
            let mut token = 0;
            receiver.add_DevToolsProtocolEventReceived(&handler, &mut token)?;
            session.receivers.push((receiver, token));
        }
    }
    INSPECTOR.with(|slot| slot.replace(Some(session)));
    Ok(())
}

fn supported(method: &str) -> bool {
    matches!(
        method,
        "DOM.enable"
            | "DOM.getDocument"
            | "DOM.requestChildNodes"
            | "DOM.pushNodesByBackendIdsToFrontend"
            | "DOM.getOuterHTML"
            | "DOM.setAttributeValue"
            | "DOM.setOuterHTML"
            | "DOM.scrollIntoViewIfNeeded"
            | "CSS.enable"
            | "CSS.getMatchedStylesForNode"
            | "CSS.getComputedStyleForNode"
            | "Overlay.enable"
            | "Overlay.highlightNode"
            | "Overlay.hideHighlight"
            | "Overlay.setInspectMode"
            | "Runtime.enable"
            | "Runtime.evaluate"
    )
}

#[tauri::command]
pub async fn inspect_page(
    webview: Webview,
    state: State<'_, AppState>,
    id: String,
    method: String,
    params: Value,
) -> AppResult<String> {
    check_chrome(&webview)?;
    let app = webview.app_handle().clone();
    if method == "disconnect" {
        let old = id.clone();
        app.run_on_main_thread(move || {
            INSPECTOR.with(|slot| {
                if slot.borrow().as_ref().is_some_and(|s| s.id == old) {
                    slot.take();
                }
            })
        })?;
        if let Ok(view) = target(&webview, &state, &id, true) {
            view.with_webview(|platform| unsafe {
                if let Ok(core) = platform.controller().CoreWebView2() {
                    for (method, params) in [
                        ("Overlay.setInspectMode", r#"{"mode":"none","highlightConfig":{}}"#),
                        ("Overlay.hideHighlight", "{}"),
                        ("Overlay.disable", "{}"),
                        ("CSS.disable", "{}"),
                        ("DOM.disable", "{}"),
                        (
                            "Runtime.releaseObjectGroup",
                            r#"{"objectGroup":"altro-console"}"#,
                        ),
                        ("Runtime.disable", "{}"),
                    ] {
                        let done =
                            CallDevToolsProtocolMethodCompletedHandler::create(Box::new(|_, _| {
                                Ok(())
                            }));
                        let _ = core.CallDevToolsProtocolMethod(
                            &HSTRING::from(method),
                            &HSTRING::from(params),
                            &done,
                        );
                    }
                }
            })?;
        }
        return Ok("{}".into());
    }
    if !supported(&method) {
        return Err(AppError::new("Команда не поддерживается"));
    }
    let view = target(&webview, &state, &id, false)?;
    let (tx, mut rx) = tauri::async_runtime::channel(1);
    view.with_webview(move |platform| unsafe {
        let run = || -> Result<()> {
            let core = platform.controller().CoreWebView2()?;
            if method == "DOM.enable" {
                subscribe(&core, &app, &id)?;
            } else if !INSPECTOR.with(|slot| slot.borrow().as_ref().is_some_and(|s| s.id == id)) {
                return Err(windows::core::Error::from(
                    windows::Win32::Foundation::E_ACCESSDENIED,
                ));
            }
            let reply = tx.clone();
            let done =
                CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |hr, data| {
                    let _ = reply.try_send(hr.map(|_| data));
                    Ok(())
                }));
            core.CallDevToolsProtocolMethod(
                &HSTRING::from(method),
                &HSTRING::from(params.to_string()),
                &done,
            )
        };
        if let Err(e) = run() {
            let _ = tx.try_send(Err(e));
        }
    })?;
    rx.recv()
        .await
        .and_then(Result::ok)
        .ok_or_else(|| AppError::new("Не удалось выполнить команду инспектора"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_inspector_methods_are_exposed() {
        assert!(super::supported("DOM.getDocument"));
        assert!(!super::supported("Target.attachToTarget"));
        assert!(!super::supported("Browser.close"));
        assert!(!super::supported("Page.navigate"));
    }
}
