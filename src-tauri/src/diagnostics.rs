//! Local JSONL only. Callers pass codes/enums, never request bodies, headers or raw errors.
use serde_json::{json, Value};
use std::{fs, io::Write, path::PathBuf, sync::{mpsc, OnceLock}, time::{SystemTime, UNIX_EPOCH}};

static LOG: OnceLock<mpsc::SyncSender<String>> = OnceLock::new();

pub fn init(directory: PathBuf) -> std::io::Result<()> {
    fs::create_dir_all(&directory)?;
    let path = directory.join("diagnostics.jsonl");
    let (sender, receiver) = mpsc::sync_channel::<String>(256);
    std::thread::Builder::new().name("altro-log".into()).spawn(move || {
        for line in receiver {
            let write = || -> std::io::Result<()> {
                if fs::metadata(&path).is_ok_and(|m| m.len() >= 512 * 1024) {
                    fs::rename(&path, path.with_extension("previous.jsonl"))?;
                }
                writeln!(fs::OpenOptions::new().create(true).append(true).open(&path)?, "{line}")
            };
            if let Err(e) = write() { eprintln!("altro: diagnostics write: {:?}", e.kind()); }
        }
    })?;
    let _ = LOG.set(sender);
    Ok(())
}

pub fn origin(url: &tauri::Url, private: bool) -> String {
    if private { return "private".into(); }
    match url.scheme() {
        "http" | "https" => url.origin().ascii_serialization(),
        _ => "non-web".into(),
    }
}

pub fn event(stage: &str, fields: Value) {
    let record = json!({"timeMs": SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis(), "stage": stage, "fields": fields});
    if let Some(log) = LOG.get() {
        // A busy site or a slow disk must never block a WebView2 event callback.
        let _ = log.try_send(record.to_string());
    } else { eprintln!("{record}"); }
}

pub fn error_code(text: &str) -> Option<String> {
    text.split(|c: char| !c.is_ascii_alphanumeric()).find(|s| {
        s.len() == 10 && s.starts_with("0x") && s[2..].bytes().all(|b| b.is_ascii_hexdigit())
    }).map(str::to_owned)
}

#[test]
fn strips_credentials_paths_and_queries() {
    let url = tauri::Url::parse("https://user:pw@example.org:444/recover/secret?token=abc#jwt").unwrap();
    assert_eq!(origin(&url, false), "https://example.org:444");
    assert_eq!(origin(&url, true), "private");
}
