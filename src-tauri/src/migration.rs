mod journals;
mod preferences;
mod tabs;

use crate::{
    error::{AppError, AppResult},
    models::{BrowserSnapshot, DownloadEntry, HistoryEntry, SearchEngine},
    state::AppState,
};
use journals::{bookmarks, downloads, history};
use rusqlite::{Connection, OpenFlags};
use std::{
    fs,
    path::{Path, PathBuf},
};
pub(crate) use tabs::Tab;
use tauri::{AppHandle, Manager, State};

struct Profile {
    name: String,
    dir: PathBuf,
    firefox: bool,
}

fn profiles() -> Vec<Profile> {
    let mut list = vec![];
    for (name, env, folder) in [
        ("Chrome", "LOCALAPPDATA", r"Google\Chrome\User Data"),
        ("Edge", "LOCALAPPDATA", r"Microsoft\Edge\User Data"),
        (
            "Яндекс Браузер",
            "LOCALAPPDATA",
            r"Yandex\YandexBrowser\User Data",
        ),
        (
            "Brave",
            "LOCALAPPDATA",
            r"BraveSoftware\Brave-Browser\User Data",
        ),
        ("Vivaldi", "LOCALAPPDATA", r"Vivaldi\User Data"),
        ("Opera", "APPDATA", r"Opera Software\Opera Stable"),
        ("Opera GX", "APPDATA", r"Opera Software\Opera GX Stable"),
        ("Firefox", "APPDATA", r"Mozilla\Firefox\Profiles"),
    ] {
        let Some(base) = std::env::var_os(env) else {
            continue;
        };
        let root = PathBuf::from(base).join(folder);
        let firefox = name == "Firefox";
        let Ok(dirs) = fs::read_dir(&root) else {
            continue;
        };
        for dir in std::iter::once(root.clone()).chain(dirs.flatten().map(|d| d.path())) {
            let label = dir.file_name().unwrap_or_default().to_string_lossy();
            if !firefox && dir != root && label != "Default" && !label.starts_with("Profile ") {
                continue;
            }
            if if firefox {
                dir.join("places.sqlite").is_file()
            } else {
                dir.join("Bookmarks").is_file()
                    || dir.join("History").is_file()
                    || dir.join("Sessions").is_dir()
                    || dir.join("Preferences").is_file()
            } {
                list.push(Profile {
                    name: format!("{name} · {label}"),
                    dir,
                    firefox,
                });
            }
        }
    }
    list.sort_by(|a, b| a.name.cmp(&b.name));
    list
}

#[tauri::command]
pub async fn import_sources(app: AppHandle, first: bool) -> AppResult<Option<Vec<String>>> {
    if first && !app.path().app_data_dir()?.join("welcome-pending").exists() {
        return Ok(None);
    }
    Ok(Some(profiles().into_iter().map(|p| p.name).collect()))
}

#[tauri::command]
pub async fn finish_welcome(app: AppHandle) -> AppResult<()> {
    let dir = app.path().app_data_dir()?;
    let pending = dir.join("welcome-pending");
    if pending.exists() {
        fs::rename(pending, dir.join("welcome-done"))?;
    }
    Ok(())
}

pub(crate) fn web(raw: &str) -> Option<String> {
    let url = tauri::Url::parse(raw).ok()?;
    (matches!(url.scheme(), "http" | "https")
        && url.username().is_empty()
        && url.password().is_none())
    .then(|| url.to_string())
}

fn json(path: &Path) -> Option<serde_json::Value> {
    let file = fs::File::open(path).ok()?;
    serde_json::from_reader(std::io::BufReader::new(file)).ok()
}

fn database(path: &Path) -> rusqlite::Result<Connection> {
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    db.busy_timeout(std::time::Duration::from_millis(500))?;
    db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA query_only=ON;")?;
    Ok(db)
}

pub(crate) type Link = (String, String, Vec<String>);

#[derive(Default)]
pub(crate) struct ImportData {
    pub links: Vec<Link>,
    pub visits: Vec<HistoryEntry>,
    pub tabs: Vec<Tab>,
    pub downloads: Vec<DownloadEntry>,
    pub engine: Option<SearchEngine>,
    pub zoom: std::collections::HashMap<String, f64>,
    pub theme: Option<&'static str>,
    pub extensions: Vec<String>,
}

#[derive(Default, serde::Serialize)]
pub(crate) struct ImportReport {
    pub links: usize,
    pub visits: usize,
    pub tabs: usize,
    pub downloads: usize,
    pub engine: Option<SearchEngine>,
    pub zoom: usize,
    pub theme: Option<&'static str>,
    pub extensions: usize,
    pub warnings: Vec<String>,
}

#[derive(serde::Deserialize)]
pub(crate) struct Selection {
    links: bool,
    visits: bool,
    tabs: bool,
    downloads: bool,
    preferences: bool,
    extensions: bool,
}

fn read_profile(p: &Profile, selection: Selection) -> (ImportData, Vec<String>) {
    let mut warnings = vec![];
    let mut data = ImportData::default();
    if selection.links && (p.firefox || p.dir.join("Bookmarks").exists()) {
        data.links = bookmarks(p).unwrap_or_else(|| {
            warnings.push("Не удалось прочитать закладки.".into());
            vec![]
        });
    }
    let has_journal = p.firefox || p.dir.join("History").exists();
    if selection.visits && has_journal {
        data.visits = history(p).unwrap_or_else(|| {
            warnings.push("Не удалось прочитать историю.".into());
            vec![]
        });
    }
    if selection.tabs {
        data.tabs = tabs::read(p).unwrap_or_else(|message| {
            warnings.push(message.into());
            vec![]
        });
    }
    if selection.downloads && has_journal {
        data.downloads = downloads(p).unwrap_or_else(|| {
            warnings.push("Не удалось прочитать журнал загрузок.".into());
            vec![]
        });
    }
    if selection.preferences && !preferences::read(p, &mut data) {
        warnings.push("Настройки профиля недоступны.".into());
    }
    if selection.extensions && (!p.firefox || p.dir.join("extensions.json").exists()) {
        data.extensions = preferences::extensions(p).unwrap_or_else(|| {
            warnings.push("Список расширений недоступен.".into());
            vec![]
        });
    }
    (data, warnings)
}

#[tauri::command]
pub async fn import_profile(
    state: State<'_, AppState>,
    name: String,
    selection: Selection,
) -> AppResult<(BrowserSnapshot, ImportReport)> {
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let p = profiles()
            .into_iter()
            .find(|p| p.name == name)
            .ok_or_else(|| AppError::new("Профиль недоступен"))?;
        let (batch, warnings) = read_profile(&p, selection);
        let mut report = state.import_data(batch)?;
        report.warnings = warnings;
        Ok((state.snapshot()?, report))
    })
    .await
    .map_err(|_| AppError::new("Не удалось завершить перенос"))?
}

#[cfg(test)]
mod tests {
    use super::*;
    fn all() -> Selection {
        Selection {
            links: true,
            visits: true,
            tabs: true,
            downloads: true,
            preferences: true,
            extensions: true,
        }
    }

    fn profile(kind: &str, firefox: bool) -> Profile {
        let dir = std::env::temp_dir().join(format!(
            "altro-{kind}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        Profile {
            name: kind.into(),
            dir,
            firefox,
        }
    }

    #[test]
    fn chromium_complete_and_selective() {
        let p = profile("chromium", false);
        fs::write(p.dir.join("Bookmarks"),r#"{"roots":{"bookmark_bar":{"name":"Toolbar","children":[{"name":"Travel","children":[{"name":"A","url":"https://example.org"},{"url":"file:///bad"},{"url":"https://user:secret@example.net"}]}]}}}"#).unwrap();
        let path = p.dir.join("History");
        Connection::open(&path).unwrap().execute_batch(r#"
          CREATE TABLE urls(id,url,title,visit_count,last_visit_time,hidden);
          INSERT INTO urls VALUES(1,'https://example.org','A',2,13344473600000000,0);
          CREATE TABLE visits(id,url,visit_time);
          INSERT INTO visits VALUES(1,1,13344473599000000),(2,1,13344473600000000);
          CREATE TABLE downloads(id,target_path,start_time,received_bytes,end_time,state);
          INSERT INTO downloads VALUES(1,'C:\Downloads\sample.zip',13344473600000000,512,13344473601000000,1);
          CREATE TABLE downloads_url_chains(id,chain_index,url);
          INSERT INTO downloads_url_chains VALUES(1,0,'https://example.org/sample.zip');
        "#).unwrap();
        let before = fs::read(&path).unwrap();
        fs::write(
            p.dir.join("Preferences"),
            r#"{
          "browser":{"theme":{"color_scheme2":2}},
          "default_search_provider_data":{"template_url_data":{"keyword":"bing.com"}},
          "partition":{"per_host_zoom_levels":{"default":{"example.org":{"zoom_level":1.0}}}}
        }"#,
        )
        .unwrap();
        let ext = p.dir.join("Extensions/example/1.0");
        fs::create_dir_all(&ext).unwrap();
        fs::write(ext.join("manifest.json"), r#"{"name":"Test Extension"}"#).unwrap();
        let (data, warnings) = read_profile(&p, all());
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(data.links.len(), 1);
        assert_eq!(data.links[0].2, vec!["Toolbar", "Travel"]);
        assert_eq!(data.visits.len(), 2);
        assert_eq!(data.visits[0].visit_count, 1);
        assert_eq!(data.downloads[0].file_name, "sample.zip");
        assert_eq!(data.downloads[0].path, None);
        assert_eq!(data.engine, Some(SearchEngine::Bing));
        assert_eq!(data.theme, Some("dark"));
        assert_eq!(data.zoom["https://example.org"], 1.2);
        assert_eq!(data.extensions, vec!["Test Extension"]);
        assert_eq!(before, fs::read(&path).unwrap());
        let state = AppState::new();
        let result = state.import_data(data).unwrap();
        assert_eq!(result.downloads, 1);
        assert_eq!(
            state
                .import_data(read_profile(&p, all()).0)
                .unwrap()
                .downloads,
            0
        );
        let (only, warnings) = read_profile(
            &p,
            Selection {
                links: true,
                visits: false,
                tabs: false,
                downloads: false,
                preferences: false,
                extensions: false,
            },
        );
        assert!(warnings.is_empty());
        assert_eq!(only.links.len(), 1);
        assert!(
            only.visits.is_empty()
                && only.tabs.is_empty()
                && only.downloads.is_empty()
                && only.extensions.is_empty()
                && only.engine.is_none()
                && only.theme.is_none()
        );
        fs::remove_dir_all(p.dir).unwrap();
    }

    #[test]
    fn firefox_complete() {
        let p = profile("firefox", true);
        Connection::open(p.dir.join("places.sqlite")).unwrap().execute_batch(r#"
          CREATE TABLE moz_places(id,url,title,visit_count,last_visit_date,hidden);
          INSERT INTO moz_places VALUES(1,'https://example.org','A',2,1700000000000000,0);
          CREATE TABLE moz_historyvisits(id,place_id,visit_date);
          INSERT INTO moz_historyvisits VALUES(1,1,1699999999000000),(2,1,1700000000000000);
          CREATE TABLE moz_bookmarks(id,title,fk,type,parent,position);
          INSERT INTO moz_bookmarks VALUES(1,'',NULL,2,0,0),(2,'Menu',NULL,2,1,0),(3,'Links',NULL,2,2,0),(4,'B',1,1,3,0);
          CREATE TABLE moz_annos(place_id,anno_attribute_id,content,dateAdded);
          CREATE TABLE moz_anno_attributes(id,name);
          INSERT INTO moz_anno_attributes VALUES(1,'downloads/destinationFileURI'),(2,'downloads/metaData');
          INSERT INTO moz_annos VALUES(1,1,'file:///C:/Test/test.pdf',1700000000000000),(1,2,'{"state":1,"fileSize":1500}',1700000000000000);
        "#).unwrap();
        fs::write(
            p.dir.join("prefs.js"),
            r#"user_pref("extensions.activeThemeID", "firefox-compact-light@mozilla.org");"#,
        )
        .unwrap();
        fs::write(
            p.dir.join("extensions.json"),
            r#"{"addons":[{"type":"extension","defaultLocale":{"name":"Example"}}]}"#,
        )
        .unwrap();
        let session=br#"{"windows":[{"tabs":[{"index":1,"pinned":true,"entries":[{"url":"https://example.org/"}]}]}]}"#;
        let mut bytes = b"mozLz40\0".to_vec();
        bytes.extend(lz4_flex::block::compress_prepend_size(session));
        fs::write(p.dir.join("sessionstore.jsonlz4"), bytes).unwrap();
        let (data, warnings) = read_profile(&p, all());
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(data.links[0].2, vec!["Menu", "Links"]);
        assert_eq!(data.visits.len(), 2);
        assert_eq!(data.downloads[0].file_name, "test.pdf");
        assert_eq!(data.downloads[0].received_bytes, 1500);
        assert!(data.tabs[0].pinned);
        assert_eq!(data.theme, Some("light"));
        assert_eq!(data.extensions, vec!["Example"]);
        fs::remove_dir_all(p.dir).unwrap();
    }
    #[test]
    fn imports_browser_formats() {
        let dir = std::env::temp_dir().join(format!(
            "altro-fixture-{}-{:?}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        let mut p = Profile {
            name: String::new(),
            dir,
            firefox: false,
        };
        fs::write(p.dir.join("Bookmarks"),r#"{"roots":{"bar":{"children":[{"children":[{"name":"A","url":"https://example.org"},{"url":"file:///bad"}]}]}}}"#).unwrap();
        Connection::open(p.dir.join("History")).unwrap().execute_batch("CREATE TABLE urls(url,title,visit_count,last_visit_time,hidden); INSERT INTO urls VALUES('https://example.org','A',2,13344473600000000,0);").unwrap();
        assert_eq!(bookmarks(&p).unwrap().len(), 1);
        assert_eq!(history(&p).unwrap()[0].visited_at, 1700000000);
        p.firefox = true;
        Connection::open(p.dir.join("places.sqlite")).unwrap().execute_batch("CREATE TABLE moz_places(id,url,title,visit_count,last_visit_date,hidden); CREATE TABLE moz_bookmarks(id,title,fk,type); INSERT INTO moz_places VALUES(1,'https://example.org','A',3,1700000000000000,0); INSERT INTO moz_bookmarks VALUES(1,'B',1,1);").unwrap();
        assert_eq!(bookmarks(&p).unwrap()[0].0, "B");
        assert_eq!(history(&p).unwrap()[0].visited_at, 1700000000);
        fs::remove_dir_all(p.dir).unwrap();
    }
}
