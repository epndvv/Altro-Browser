//! Передаём движку только подтверждённый повторяемый GET из текущего WebView.
//! Пока проверяем диапазон, исходная загрузка работает с обычными кнопками WebView2.

use super::{prepare, Request, DEFAULT_CONNECTIONS, MIN_PIECE};
use crate::{
    commands::is_risky_download, state::AppState, webview_tweaks::release_native_download,
};
use std::{
    cell::RefCell,
    path::Path,
    rc::Rc,
    time::{Duration, Instant},
};
use webview2_com::{
    take_pwstr, Microsoft::Web::WebView2::Win32::*, WebResourceResponseReceivedEventHandler,
};
use windows::core::{w, Interface, PCWSTR, PWSTR};

pub(crate) struct Candidate {
    url: String,
    total: u64,
    validator: String,
    at: Instant,
}

unsafe fn header(headers: &ICoreWebView2HttpResponseHeaders, name: PCWSTR) -> Option<String> {
    let mut raw = PWSTR::null();
    headers.GetHeader(name, &mut raw).ok()?;
    let value = take_pwstr(raw);
    (!value.is_empty()).then_some(value)
}

unsafe fn candidate(args: &ICoreWebView2WebResourceResponseReceivedEventArgs) -> Option<Candidate> {
    let response = args.Response().ok()?;
    let mut status = 0;
    response.StatusCode(&mut status).ok()?;
    if status != 200 {
        return None;
    }
    let headers = response.Headers().ok()?;
    let total: u64 = header(&headers, w!("Content-Length"))?.parse().ok()?;
    if total < MIN_PIECE * 2
        || !header(&headers, w!("Accept-Ranges"))?.eq_ignore_ascii_case("bytes")
        || header(&headers, w!("Content-Encoding"))
            .is_some_and(|v| !v.eq_ignore_ascii_case("identity"))
    {
        return None;
    }
    let validator = header(&headers, w!("ETag"))
        .filter(|value| value.len() >= 2 && value.starts_with('"') && value.ends_with('"'))
        .or_else(|| header(&headers, w!("Last-Modified")))?;
    let request = args.Request().ok()?;
    let mut raw = PWSTR::null();
    request.Method(&mut raw).ok()?;
    if take_pwstr(raw) != "GET" {
        return None;
    }
    let mut uri = PWSTR::null();
    request.Uri(&mut uri).ok()?;
    Some(Candidate {
        url: take_pwstr(uri),
        total,
        validator,
        at: Instant::now(),
    })
}

/// Между ответом и DownloadStarting могут прийти favicon и другие ресурсы.
/// Держим только несколько свежих записей, по одной на URL и только в этой вкладке.
#[derive(Default)]
pub(crate) struct Recent(Vec<Candidate>);

impl Recent {
    fn forget(&mut self, url: &str) {
        self.0
            .retain(|entry| entry.url != url && entry.at.elapsed() <= Duration::from_secs(3));
    }

    fn remember(&mut self, candidate: Candidate) {
        self.forget(&candidate.url);
        if self.0.len() == 8 {
            self.0.remove(0);
        }
        self.0.push(candidate);
    }

    pub(crate) fn take(&mut self, url: &str) -> Option<Candidate> {
        let index = self.0.iter().position(|entry| entry.url == url)?;
        let entry = self.0.remove(index);
        (entry.at.elapsed() <= Duration::from_secs(3)).then_some(entry)
    }
}

pub(crate) unsafe fn observe(core: &ICoreWebView2) -> windows::core::Result<Rc<RefCell<Recent>>> {
    let latest = Rc::new(RefCell::new(Recent::default()));
    let observed = latest.clone();
    let mut token = 0;
    core.cast::<ICoreWebView2_2>()?
        .add_WebResourceResponseReceived(
            &WebResourceResponseReceivedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                if let Some(response) = candidate(&args) {
                    observed.borrow_mut().remember(response);
                } else if !observed.borrow().0.is_empty() {
                    // В частности, новый POST на тот же URL отменяет пригодность прежнего GET.
                    let mut raw = PWSTR::null();
                    if args.Request().and_then(|r| r.Uri(&mut raw)).is_ok() {
                        observed.borrow_mut().forget(&take_pwstr(raw));
                    } else {
                        observed.borrow_mut().0.clear();
                    }
                }
                Ok(())
            })),
            &mut token,
        )?;
    Ok(latest)
}

#[test]
fn response_matching_is_scoped_to_url_version_and_time() {
    let mut recent = Recent::default();
    let response = |url: &str, version: &str| Candidate {
        url: url.into(),
        total: MIN_PIECE * 2,
        validator: version.into(),
        at: Instant::now(),
    };
    recent.remember(response("archive", "v1"));
    recent.forget("favicon");
    recent.remember(response("video", "v2"));
    assert_eq!(recent.take("archive").unwrap().validator, "v1");
    assert!(recent.take("archive").is_none());
    recent.forget("video");
    assert!(recent.take("video").is_none());
    recent.remember(response("same", "old"));
    recent.remember(response("same", "new"));
    assert_eq!(recent.take("same").unwrap().validator, "new");
    assert!(recent.take("same").is_none());
    let mut stale = response("old", "old");
    stale.at -= Duration::from_secs(4);
    recent.remember(stale);
    assert!(recent.take("old").is_none());
}

impl Candidate {
    pub(crate) unsafe fn try_accelerate(
        self,
        app: &tauri::AppHandle,
        state: &AppState,
        url: &str,
        path: &str,
        operation: &ICoreWebView2DownloadOperation,
    ) {
        let mut total = 0;
        if path.is_empty()
            || is_risky_download(Path::new(path))
            || operation.TotalBytesToReceive(&mut total).is_err()
            || total <= 0
            || total as u64 != self.total
        {
            return;
        }
        let Some(id) = state.download_for_engine(path, url) else {
            return;
        };
        let state = state.clone();
        let app = app.clone();
        let path = path.to_owned();
        let request = Request {
            id: id.clone(),
            url: self.url.clone(),
            destination: path.clone().into(),
            connections: DEFAULT_CONNECTIONS,
        };
        let _ = std::thread::Builder::new()
            .name("altro-dl-probe".into())
            .spawn(move || {
                let Some(prepared) = prepare(request, self.total, &self.validator) else {
                    return;
                };
                let _ = app.run_on_main_thread(move || {
                    // Проверяем id повторно: пока шёл запрос, пользователь мог отменить,
                    // поставить на паузу или запустить другой файл с тем же именем.
                    if state.download_for_engine(&path, &self.url).as_ref() == Some(&id) {
                        state.start_engine_download(&id, prepared, || {
                            release_native_download(&path)
                        });
                    }
                });
            });
    }
}
