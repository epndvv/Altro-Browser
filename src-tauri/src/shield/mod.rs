mod rules;
mod webview;

use crate::error::{AppError, AppResult};
use rules::Rules;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeSet, HashMap},
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, RwLock, Weak},
};
use tauri::{State, Url, Webview};
pub(crate) use webview::install;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
struct Settings {
    ads: bool,
    trackers: bool,
    popups: bool,
    exceptions: BTreeSet<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            ads: true,
            trackers: true,
            popups: true,
            exceptions: BTreeSet::new(),
        }
    }
}

#[derive(Default, Serialize)]
struct Counts {
    ads: u32,
    trackers: u32,
    popups: u32,
}

#[derive(Default)]
struct Page {
    host: String,
    counts: Counts,
    private: bool,
    // Temporary overrides belong to this private WebView alone.
    overrides: HashMap<String, bool>,
}

impl Page {
    fn enabled(&self, settings: &Settings) -> bool {
        !self.host.is_empty()
            && self
                .overrides
                .get(&self.host)
                .copied()
                .unwrap_or_else(|| !settings.exceptions.contains(&self.host))
    }
}

fn host(url: &str) -> String {
    Url::parse(url)
        .ok()
        .filter(|u| matches!(u.scheme(), "http" | "https"))
        .and_then(|u| u.host_str().map(|h| h.trim_end_matches('.').to_owned()))
        .unwrap_or_default()
}

#[derive(Clone)]
pub(crate) struct Shield(Arc<Inner>);

struct Inner {
    path: PathBuf,
    settings: RwLock<Settings>,
    rules: Arc<RwLock<Arc<Rules>>>,
    tabs: Mutex<HashMap<String, Weak<Mutex<Page>>>>,
}

fn write_file(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&tmp, data)?;
    fs::rename(tmp, path)
}

impl Shield {
    pub fn new(dir: PathBuf) -> Self {
        let path = dir.join("shield.json");
        let settings = fs::read(&path)
            .ok()
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default();
        let rules = Arc::new(RwLock::new(Arc::new(Rules::bundled())));
        rules::start(dir.join("filters"), rules.clone());
        Self(Arc::new(Inner {
            path,
            settings: RwLock::new(settings),
            rules,
            tabs: Mutex::default(),
        }))
    }

    fn set(&self, page: &mut Page, change: Change) -> AppResult<()> {
        let mut settings = self.0.settings.write().unwrap();
        let mut next = settings.clone();
        match change {
            Change::Ads(on) => next.ads = on,
            Change::Trackers(on) => next.trackers = on,
            Change::Popups(on) => next.popups = on,
            Change::Site { host, on } => {
                if host.is_empty() || host != page.host {
                    return Err(AppError::new("Страница изменилась"));
                }
                if page.private {
                    page.overrides.insert(host, on);
                    return Ok(());
                }
                if on {
                    next.exceptions.remove(&host);
                } else {
                    next.exceptions.insert(host);
                }
            }
        }
        write_file(&self.0.path, &serde_json::to_vec(&next)?)?;
        *settings = next;
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Change {
    Ads(bool),
    Trackers(bool),
    Popups(bool),
    Site { host: String, on: bool },
}

#[derive(Serialize)]
pub(crate) struct Status {
    ads: bool,
    trackers: bool,
    popups: bool,
    host: String,
    enabled: bool,
    counts: Counts,
    versions: [u64; 3],
}

#[tauri::command]
pub(crate) async fn shield_status(
    webview: Webview,
    shield: State<'_, Shield>,
    id: String,
    change: Option<Change>,
) -> AppResult<Status> {
    if webview.label() != "chrome" {
        return Err(AppError::new("Недоступно"));
    }
    let tab = shield
        .0
        .tabs
        .lock()
        .unwrap()
        .get(&id)
        .and_then(Weak::upgrade)
        .unwrap_or_default();
    let mut page = tab.lock().unwrap();
    if let Some(change) = change {
        shield.set(&mut page, change)?;
    }
    let prefs = shield.0.settings.read().unwrap();
    let versions = shield.0.rules.read().unwrap().versions;
    Ok(Status {
        ads: prefs.ads,
        trackers: prefs.trackers,
        popups: prefs.popups,
        host: page.host.clone(),
        enabled: page.enabled(&prefs),
        counts: Counts { ..page.counts },
        versions,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn persist_only_normal_sites_and_reject_stale_changes() {
        let path = std::env::temp_dir().join(format!("altro-shield-{}.json", std::process::id()));
        let shield = Shield(Arc::new(Inner {
            path: path.clone(),
            settings: RwLock::default(),
            rules: Arc::new(RwLock::new(Arc::new(Rules::bundled()))),
            tabs: Mutex::default(),
        }));
        let mut page = Page {
            host: "a.test".into(),
            ..Default::default()
        };
        let disable = |name: &str| Change::Site {
            host: name.into(),
            on: false,
        };
        assert!(shield.set(&mut page, disable("previous.test")).is_err());
        shield.set(&mut page, disable("a.test")).unwrap();
        shield.set(&mut page, Change::Trackers(false)).unwrap();
        page.private = true;
        page.host = "private.test".into();
        shield.set(&mut page, disable("private.test")).unwrap();
        let saved: Settings = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        fs::remove_file(path).unwrap();
        assert!(!saved.trackers && saved.ads && saved.popups);
        assert!(!page.enabled(&saved));
        assert_eq!(saved.exceptions, BTreeSet::from(["a.test".to_owned()]));
    }

    #[test]
    fn exact_hosts_and_temporary_private_exceptions() {
        let host_name = host("https://Ads.Example.org.:8080/news");
        assert_eq!(host_name, "ads.example.org");
        assert_eq!(host("altro://settings"), "");
        let mut settings = Settings::default();
        settings.exceptions.insert(host_name.clone());
        let mut page = Page {
            host: host_name.clone(),
            private: true,
            ..Default::default()
        };
        assert!(!page.enabled(&settings));
        page.overrides.insert(host_name, true);
        assert!(page.enabled(&settings));
        page.host = "other.example.org".into();
        assert!(page.enabled(&settings));
        assert_eq!(settings.exceptions.len(), 1);
    }
}
