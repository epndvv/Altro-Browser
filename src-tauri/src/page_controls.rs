use crate::{diagnostics, state::AppState};
use serde_json::json;
use std::{cell::RefCell, collections::HashMap, rc::Rc};
use tauri::{webview::PlatformWebview, AppHandle, Url, Webview};
use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::core::{Interface, Result, PWSTR};

fn site(core: &ICoreWebView2) -> Result<Option<String>> {
    unsafe {
        let mut uri = PWSTR::null();
        core.Source(&mut uri)?;
        Ok(Url::parse(&take_pwstr(uri)).ok().filter(|u| matches!(u.scheme(), "http" | "https")).map(|u| u.origin().ascii_serialization()))
    }
}

fn next_zoom(value: f64, direction: i8) -> f64 {
    const STEPS: [f64; 15] = [0.5, 0.67, 0.75, 0.8, 0.9, 1., 1.1, 1.25, 1.5, 1.75, 2., 2.5, 3., 4., 5.];
    match direction.signum() {
        1 => STEPS.into_iter().find(|s| *s > value + 0.001).unwrap_or(5.),
        -1 => STEPS.into_iter().rev().find(|s| *s < value - 0.001).unwrap_or(0.5),
        _ => 1.,
    }
}

fn report(stage: &str, result: Result<()>) {
    if let Err(error) = result { diagnostics::event(stage, json!({"hresult": error.code().0})); }
}

fn source_url(core: &ICoreWebView2) -> String {
    let mut source = PWSTR::null();
    unsafe {
        if core.Source(&mut source).is_ok() { take_pwstr(source) } else { String::new() }
    }
}

#[derive(Debug, PartialEq)]
pub(super) enum PageTool {
    Find,
    DevTools,
}

impl PageTool {
    pub(super) fn shortcut(key: u32, ctrl: bool, alt: bool, shift: bool) -> Option<Self> {
        match (key, ctrl, alt, shift) {
            (0x46, true, false, false) => Some(Self::Find), // Ctrl+F
            (0x7b, false, false, false) => Some(Self::DevTools), // F12
            _ => None,
        }
    }

    pub(super) fn action(self) -> &'static str {
        match self {
            Self::Find => "find",
            Self::DevTools => "inspector",
        }
    }
}

#[test]
fn page_tools_require_exact_modifiers() {
    assert_eq!(PageTool::shortcut(0x46, true, false, false), Some(PageTool::Find));
    assert_eq!(PageTool::shortcut(0x7b, false, false, false), Some(PageTool::DevTools));
    assert_eq!(PageTool::shortcut(0x46, false, false, false), None);
    assert_eq!(PageTool::shortcut(0x46, true, false, true), None);
    assert_eq!(PageTool::shortcut(0x46, true, true, false), None);
    assert_eq!(PageTool::shortcut(0x7b, true, false, false), None);
}

pub fn stop(view: &Webview, state: AppState) -> tauri::Result<()> {
    let tab = view.label().to_owned();
    view.with_webview(move |platform| unsafe {
        report("navigation.stop.failed", (|| {
            let core = platform.controller().CoreWebView2()?;
            core.Stop()?;
            // Stop can precede NavigationStarting. Do not rely on a completion
            // callback for an uncommitted request.
            let _ = state.navigation_finished(&tab, None, &source_url(&core));
            Ok(())
        })());
    })
}

pub fn step_zoom(view: &Webview, state: AppState, direction: i8) -> tauri::Result<()> {
    let id = view.label().to_owned();
    view.with_webview(move |platform| unsafe {
        report("zoom.failed", (|| {
            let controller = platform.controller();
            let mut factor = 1.;
            controller.ZoomFactor(&mut factor)?;
            let next = next_zoom(factor, direction);
            controller.SetZoomFactor(next)?;
            if let Some(site) = site(&controller.CoreWebView2()?)? { let _ = state.site_zoom(&id, &site, Some(next)); }
            Ok(())
        })());
    })
}

// COM event args and environment are apartment-bound. Keep them on the UI
// thread; only the ticket crosses threads. Creating a child inside WebView2's
// NewWindowRequested callback (even via an inline run_on_main_thread) deadlocks.
type UiTask = Box<dyn FnOnce()>;
thread_local! { static DEFERRED: RefCell<HashMap<u64, UiTask>> = RefCell::new(HashMap::new()); }
thread_local! { static POPUPS: RefCell<HashMap<String, (ICoreWebView2NewWindowRequestedEventArgs, ICoreWebView2Deferral)>> = RefCell::new(HashMap::new()); }
fn defer(app: AppHandle, task: UiTask) {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let ticket = NEXT.fetch_add(1, Ordering::Relaxed);
    DEFERRED.with(|q| q.borrow_mut().insert(ticket, task));
    tauri::async_runtime::spawn(async move {
        if app.run_on_main_thread(move || {
            let task = DEFERRED.with(|q| q.borrow_mut().remove(&ticket));
            if let Some(task) = task { task(); }
        }).is_err() { diagnostics::event("popup.dispatch.failed", json!({})); }
    });
}

pub unsafe fn install(platform: &PlatformWebview, core: &ICoreWebView2, state: &AppState, app: &AppHandle, id: &str, private: bool) -> Result<()> {
    track_loading(core, state, id, private)?;
    report("find.events.failed", crate::page_tools::track_find(core, app, id));
    let mut token = 0;
    let env = platform.environment();
    let popup_state = state.clone();
    let popup_app = app.clone();
    let shield = crate::shield::install(platform, core, app, id, private)
        .map_err(|error| report("shield.install.failed", Err(error))).ok();
    let source = id.to_owned();
    core.add_NewWindowRequested(&NewWindowRequestedEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else { return Ok(()) };
        args.SetHandled(true)?;
        let mut initiated = Default::default();
        if args.IsUserInitiated(&mut initiated).is_ok()
            && shield.as_ref().is_some_and(|block| block(initiated.as_bool())) {
            return Ok(());
        }
        let mut uri = PWSTR::null();
        args.Uri(&mut uri)?;
        let Ok(url) = Url::parse(&take_pwstr(uri)) else { return Ok(()) };
        let mut name = PWSTR::null();
        let background = args.cast::<ICoreWebView2NewWindowRequestedEventArgs2>().and_then(|a| a.Name(&mut name)).is_ok() && take_pwstr(name) == "altro-background-tab";
        if background { let _ = popup_state.open_link(popup_app.clone(), &source, url, true); return Ok(()); }
        let deferral = args.GetDeferral()?;
        let (state, app, source, env) = (popup_state.clone(), popup_app.clone(), source.clone(), env.clone());
        defer(app.clone(), Box::new(move || {
            // SetNewWindow lets Chromium carry the original opener, referrer,
            // POST body and about:blank document instead of replaying a GET.
            match state.new_popup(app.clone(), &source, &url, env) {
                Ok(Some(view)) => {
                    let label = view.label().to_owned();
                    POPUPS.with(|pending| pending.borrow_mut().insert(label.clone(), (args, deferral.clone())));
                    let result = view.with_webview(move |p| {
                        let Some((args, deferral)) = POPUPS.with(|pending| pending.borrow_mut().remove(&label)) else { return };
                        report("popup.assign.failed", p.controller().CoreWebView2().and_then(|v| args.SetNewWindow(&v)));
                        report("popup.complete.failed", deferral.Complete());
                    });
                    if result.is_ok() { return; }
                    POPUPS.with(|pending| pending.borrow_mut().remove(view.label()));
                    diagnostics::event("popup.view.unavailable", json!({"tab":source}));
                }
                Ok(None) => diagnostics::event("popup.denied", json!({"tab":source})),
                Err(e) => diagnostics::event("popup.failed", json!({"tab":source,"code":diagnostics::error_code(&e.message)})),
            }
            report("popup.complete.failed", deferral.Complete());
        }));
        Ok(())
    })), &mut token)?;

    let zoom_state = state.clone();
    let zoom_id = id.to_owned();
    let controller = platform.controller();
    controller.add_ZoomFactorChanged(&ZoomFactorChangedEventHandler::create(Box::new(move |controller, _| {
        if let Some(controller) = controller {
            let mut value = 1.;
            controller.ZoomFactor(&mut value)?;
            if let Some(site) = site(&controller.CoreWebView2()?)? { let _ = zoom_state.site_zoom(&zoom_id, &site, Some(value)); }
        }
        Ok(())
    })), &mut token)?;
    let zoom_state = state.clone();
    let zoom_id = id.to_owned();
    core.add_ContentLoading(&ContentLoadingEventHandler::create(Box::new(move |core, _| {
        if let Some(core) = core {
            let factor = site(&core)?.and_then(|s| zoom_state.site_zoom(&zoom_id, &s, None).ok()).unwrap_or(1.);
            controller.SetZoomFactor(factor)?;
        }
        Ok(())
    })), &mut token)?;

    if !private {
        let app = app.clone();
        let tab = id.to_owned();
        core.add_WebMessageReceived(&WebMessageReceivedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            let mut raw = PWSTR::null();
            if args.TryGetWebMessageAsString(&mut raw).is_err() { return Ok(()); }
            if let Some(payload) = take_pwstr(raw).strip_prefix("altro:password:") {
                let mut uri = PWSTR::null();
                args.Source(&mut uri)?;
                crate::passwords::receive(&app, &tab, &take_pwstr(uri), payload);
            }
            Ok(())
        })), &mut token)?;
    }
    track_diagnostics(core, id, private)
}

unsafe fn track_loading(core: &ICoreWebView2, state: &AppState, id: &str, private: bool) -> Result<()> {
    let mut token = 0;
    // Keep only sanitized in-flight document origins, local to this WebView.
    let origins = Rc::new(RefCell::new(HashMap::new()));
    let starts = origins.clone();
    let start_state = state.clone();
    let tab = id.to_owned();
    core.add_NavigationStarting(&NavigationStartingEventHandler::create(Box::new(move |_, args| {
        if let Some(args) = args {
            let (mut uri, mut nav, mut redirect) = (PWSTR::null(), 0, Default::default());
            args.Uri(&mut uri)?; args.NavigationId(&mut nav)?; args.IsRedirected(&mut redirect)?;
            let uri = take_pwstr(uri);
            if uri == "about:blank" { return Ok(()); }
            let _ = start_state.navigation_started(&tab, nav);
            let origin = Url::parse(&uri).ok().map(|u| diagnostics::origin(&u, private));
            diagnostics::event("navigation.start", json!({"tab":tab,"navigation":nav,"origin":origin,"redirect":redirect.as_bool()}));
            starts.borrow_mut().insert(nav, origin);
        }
        Ok(())
    })), &mut token)?;
    let tab = id.to_owned();
    let finish_state = state.clone();
    core.add_NavigationCompleted(&NavigationCompletedEventHandler::create(Box::new(move |core, args| {
        if let Some(args) = args {
            let (mut nav, mut success, mut status) = (0, Default::default(), Default::default());
            args.NavigationId(&mut nav)?;
            let source = core.as_ref().map(source_url).unwrap_or_default();
            let _ = finish_state.navigation_finished(&tab, Some(nav), &source);
            args.IsSuccess(&mut success)?; args.WebErrorStatus(&mut status)?;
            let mut http = 0;
            let http = args.cast::<ICoreWebView2NavigationCompletedEventArgs2>().and_then(|a| a.HttpStatusCode(&mut http)).ok().map(|_| http);
            diagnostics::event("navigation.complete", json!({"tab":tab,"navigation":nav,"origin":origins.borrow_mut().remove(&nav),"success":success.as_bool(),"webErrorStatus":status.0,"http":http}));
            // WebView2 owns DNS/TLS error UI and reload; don't overwrite HTTP
            // responses, auth challenges, or the next document after a cancel.
        }
        Ok(())
    })), &mut token)?;
    let failure_state = state.clone();
    let tab = id.to_owned();
    core.add_ProcessFailed(&ProcessFailedEventHandler::create(Box::new(move |_, args| {
        if let Some(args) = args {
            let mut kind = Default::default();
            args.ProcessFailedKind(&mut kind)?;
            if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED
                || kind == COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED {
                let _ = failure_state.navigation_finished(&tab, None, "");
            }
            diagnostics::event("webview.process.failed", json!({"tab":tab,"kind":kind.0}));
        }
        Ok(())
    })), &mut token)
}

unsafe fn track_diagnostics(core: &ICoreWebView2, id: &str, private: bool) -> Result<()> {
    let mut token = 0;
    let tab = id.to_owned();
    if let Ok(core2) = core.cast::<ICoreWebView2_2>() {
        core2.add_WebResourceResponseReceived(&WebResourceResponseReceivedEventHandler::create(Box::new(move |_, args| {
            if let Some(args) = args {
                let mut status = 0;
                args.Response()?.StatusCode(&mut status)?;
                if status >= 400 {
                    let mut uri = PWSTR::null();
                    args.Request()?.Uri(&mut uri)?;
                    let origin = Url::parse(&take_pwstr(uri)).ok().map(|u| diagnostics::origin(&u, private));
                    diagnostics::event("resource.response", json!({"tab":tab,"origin":origin,"http":status}));
                }
            }
            Ok(())
        })), &mut token)?;
    }
    let tab = id.to_owned();
    core.add_WebMessageReceived(&WebMessageReceivedEventHandler::create(Box::new(move |_, args| {
        if let Some(args) = args {
            let mut raw = PWSTR::null();
            if args.TryGetWebMessageAsString(&mut raw).is_err() { return Ok(()); }
            let text = take_pwstr(raw);
            if let Some(kind @ ("error" | "unhandledrejection" | "resource-error")) = text.strip_prefix("altro:diagnostic:") {
                let mut uri = PWSTR::null();
                args.Source(&mut uri)?;
                let origin = Url::parse(&take_pwstr(uri)).ok().map(|u| diagnostics::origin(&u, private));
                diagnostics::event("page.report", json!({"tab":tab,"origin":origin,"category":kind}));
            }
        }
        Ok(())
    })), &mut token)
}

#[test]
fn zoom_steps_are_bounded_and_reset_exactly() {
    assert_eq!(next_zoom(0.5, -1), 0.5);
    assert_eq!(next_zoom(5., 1), 5.);
    assert_eq!(next_zoom(1., 1), 1.1);
    assert_eq!(next_zoom(1.1, -1), 1.);
    assert_eq!(next_zoom(3., 0), 1.);
}
