use super::{host, rules::Block, Counts, Page, Shield};
use adblock::request::Request;
use std::{
    cell::RefCell,
    collections::HashSet,
    rc::Rc,
    sync::{Arc, Mutex},
};
use tauri::{webview::PlatformWebview, AppHandle, Manager};
use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::core::{w, Interface, Result, PWSTR};

fn kind(context: COREWEBVIEW2_WEB_RESOURCE_CONTEXT) -> &'static str {
    match context {
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT => "subdocument",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT => "script",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_STYLESHEET => "stylesheet",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE => "image",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_MEDIA => "media",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FONT => "font",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FETCH
        | COREWEBVIEW2_WEB_RESOURCE_CONTEXT_XML_HTTP_REQUEST => "xmlhttprequest",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_PING => "ping",
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_WEBSOCKET => "websocket",
        _ => "other",
    }
}

unsafe fn check(
    args: &ICoreWebView2WebResourceRequestedEventArgs,
    source: &str,
    shield: &Shield,
    page: &Mutex<Page>,
) -> Result<Option<Block>> {
    let (ads, trackers) = {
        let page = page.lock().unwrap();
        let settings = shield.0.settings.read().unwrap();
        if !page.enabled(&settings) || !(settings.ads || settings.trackers) {
            return Ok(None);
        }
        (settings.ads, settings.trackers)
    };
    let mut context = Default::default();
    args.ResourceContext(&mut context)?;
    let req = args.Request()?;
    // WebView2 uses DOCUMENT for top-level pages as well as frames.
    // Fail open when the runtime doesn't expose a frame destination.
    if context == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT {
        let mut dest = PWSTR::null();
        req.Headers()?.GetHeader(w!("Sec-Fetch-Dest"), &mut dest)?;
        if !matches!(take_pwstr(dest).as_str(), "iframe" | "frame") {
            return Ok(None);
        }
    }
    let mut uri = PWSTR::null();
    req.Uri(&mut uri)?;
    let url = take_pwstr(uri);
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Ok(None);
    }
    let mut method = PWSTR::null();
    req.Method(&mut method)?;
    let Ok(request) = Request::new(&url, source, kind(context), &take_pwstr(method)) else {
        return Ok(None);
    };
    Ok(shield
        .0
        .rules
        .read()
        .unwrap()
        .check(&request, ads, trackers))
}

pub(crate) unsafe fn install(
    platform: &PlatformWebview,
    core: &ICoreWebView2,
    app: &AppHandle,
    id: &str,
    private: bool,
) -> Result<impl Fn(bool) -> bool> {
    let shield = app.state::<Shield>().inner().clone();
    let page = Arc::new(Mutex::new(Page {
        private,
        ..Default::default()
    }));
    let source = Rc::new(RefCell::new(String::new()));
    let mut token = 0;
    let start_page = page.clone();
    let start_source = source.clone();
    let active = Rc::new(std::cell::Cell::new(0));
    let started = active.clone();
    core.add_NavigationStarting(
        &NavigationStartingEventHandler::create(Box::new(move |_, args| {
            if let Some(args) = args {
                let mut nav = 0;
                args.NavigationId(&mut nav)?;
                started.set(nav);
                let mut uri = PWSTR::null();
                args.Uri(&mut uri)?;
                let url = take_pwstr(uri);
                let mut page = start_page.lock().unwrap();
                page.host = host(&url);
                page.counts = Counts::default();
                start_source.replace(url);
            }
            Ok(())
        })),
        &mut token,
    )?;

    // Restore the committed URL after redirects, cancellations and failed navigations.
    let finish_page = page.clone();
    let finish_source = source.clone();
    core.add_NavigationCompleted(
        &NavigationCompletedEventHandler::create(Box::new(move |core, args| {
            if let (Some(core), Some(args)) = (core, args) {
                let mut nav = 0;
                args.NavigationId(&mut nav)?;
                if nav != active.get() {
                    return Ok(());
                }
                let mut uri = PWSTR::null();
                core.Source(&mut uri)?;
                let url = take_pwstr(uri);
                finish_page.lock().unwrap().host = host(&url);
                finish_source.replace(url);
            }
            Ok(())
        })),
        &mut token,
    )?;

    if let Ok(new) = core.cast::<ICoreWebView2_22>() {
        new.AddWebResourceRequestedFilterWithRequestSourceKinds(
            w!("*"),
            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
            COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_DOCUMENT,
        )?;
    } else {
        core.AddWebResourceRequestedFilter(w!("*"), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)?;
    }
    let env = platform.environment();
    let net_page = page.clone();
    let net_shield = shield.clone();
    core.add_WebResourceRequested(
        &WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            let Ok(Some(block)) = check(&args, &source.borrow(), &net_shield, &net_page) else {
                return Ok(());
            };
            let response = env.CreateWebResourceResponse(
                None,
                204,
                w!("No Content"),
                w!("Cache-Control: no-store\r\n"),
            )?;
            args.SetResponse(&response)?;
            let mut page = net_page.lock().unwrap();
            match block {
                Block::Ad => page.counts.ads += 1,
                Block::Tracker => page.counts.trackers += 1,
            }
            Ok(())
        })),
        &mut token,
    )?;

    if let Err(e) = cosmetics(core, shield.clone(), page.clone()) {
        crate::diagnostics::event(
            "shield.cosmetic.failed",
            serde_json::json!({"hresult":e.code().0}),
        );
    }
    let mut tabs = shield.0.tabs.lock().unwrap();
    tabs.retain(|_, page| page.strong_count() > 0);
    tabs.insert(id.to_owned(), Arc::downgrade(&page));
    drop(tabs);
    Ok(move |user_initiated: bool| {
        if user_initiated {
            return false;
        }
        let mut page = page.lock().unwrap();
        let settings = shield.0.settings.read().unwrap();
        if settings.popups && page.enabled(&settings) {
            page.counts.popups += 1;
            return true;
        }
        false
    })
}

#[derive(Default)]
struct CosmeticPage {
    host: String,
    exceptions: HashSet<String>,
    remaining: usize,
}

// Only CSS selectors are passed as JSON data. No scriptlets or style
// declarations from subscription files are executed.
unsafe fn hide(
    core: &ICoreWebView2,
    domain: &str,
    selectors: impl IntoIterator<Item = String>,
    observe: bool,
) -> Result<()> {
    let selectors: Vec<_> = selectors
        .into_iter()
        .filter(|s| !s.contains(['{', '}', ';']) && !s.starts_with('@'))
        .collect();
    if selectors.is_empty() && !observe {
        return Ok(());
    }
    let script = format!(
        "({})({}, {}, {})",
        include_str!("hide.js"),
        serde_json::json!(domain),
        serde_json::json!(selectors),
        observe
    );
    let code = CoTaskMemPWSTR::from(script.as_str());
    core.ExecuteScript(*code.as_ref().as_pcwstr(), None)
}

unsafe fn cosmetics(core: &ICoreWebView2, shield: Shield, page: Arc<Mutex<Page>>) -> Result<()> {
    let mut token = 0;
    let early_page = page.clone();
    let early_shield = shield.clone();
    core.add_ContentLoading(
        &ContentLoadingEventHandler::create(Box::new(move |core, _| {
            let Some(core) = core else { return Ok(()) };
            {
                let page = early_page.lock().unwrap();
                if !matches!(page.host.as_str(), "www.youtube.com" | "m.youtube.com") {
                    return Ok(());
                }
                let prefs = early_shield.0.settings.read().unwrap();
                if !prefs.ads || !page.enabled(&prefs) {
                    return Ok(());
                }
            }
            // The local script rechecks the committed origin and top frame.
            let code = CoTaskMemPWSTR::from(include_str!("youtube.js"));
            core.ExecuteScript(*code.as_ref().as_pcwstr(), None)
        })),
        &mut token,
    )?;
    let state = Rc::new(RefCell::new(CosmeticPage::default()));
    let dom_state = state.clone();
    let dom_page = page.clone();
    let dom_shield = shield.clone();
    core.cast::<ICoreWebView2_2>()?.add_DOMContentLoaded(
        &DOMContentLoadedEventHandler::create(Box::new(move |core, _| {
            let Some(core) = core else { return Ok(()) };
            dom_state.replace(CosmeticPage::default());
            {
                let page = dom_page.lock().unwrap();
                let prefs = dom_shield.0.settings.read().unwrap();
                if !prefs.ads || !page.enabled(&prefs) {
                    return Ok(());
                }
            }
            let mut uri = PWSTR::null();
            core.Source(&mut uri)?;
            let url = take_pwstr(uri);
            let domain = host(&url);
            if domain.is_empty() {
                return Ok(());
            }
            let resources = dom_shield
                .0
                .rules
                .read()
                .unwrap()
                .ads
                .url_cosmetic_resources(&url);
            if !resources.generichide {
                dom_state.replace(CosmeticPage {
                    host: domain.clone(),
                    exceptions: resources.exceptions,
                    remaining: 4096,
                });
            }
            hide(
                &core,
                &domain,
                resources.hide_selectors,
                !resources.generichide,
            )
        })),
        &mut token,
    )?;

    core.add_WebMessageReceived(
        &WebMessageReceivedEventHandler::create(Box::new(move |core, args| {
            let (Some(core), Some(args)) = (core, args) else {
                return Ok(());
            };
            let mut raw = PWSTR::null();
            if args.TryGetWebMessageAsString(&mut raw).is_err() {
                return Ok(());
            }
            let message = take_pwstr(raw);
            let Some(data) = message.strip_prefix("altro:selectors:") else {
                return Ok(());
            };
            let mut state = state.borrow_mut();
            if data.len() > 65536 || state.remaining == 0 {
                return Ok(());
            }
            {
                let page = page.lock().unwrap();
                let settings = shield.0.settings.read().unwrap();
                if page.host != state.host || !settings.ads || !page.enabled(&settings) {
                    return Ok(());
                }
            }
            let Ok((classes, ids)) = serde_json::from_str::<(Vec<String>, Vec<String>)>(data)
            else {
                return Ok(());
            };
            let count = classes.len() + ids.len();
            if count == 0 || count > state.remaining {
                return Ok(());
            }
            state.remaining -= count;
            let selectors = shield
                .0
                .rules
                .read()
                .unwrap()
                .ads
                .hidden_class_id_selectors(classes, ids, &state.exceptions);
            hide(&core, &state.host, selectors, false)
        })),
        &mut token,
    )
}
