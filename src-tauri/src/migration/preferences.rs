use super::{database, json, tabs, ImportData, Profile};
use crate::models::SearchEngine;
use serde_json::Value;
use std::fs;

// Never use arbitrary search templates supplied by a profile.
fn engine(raw: &str) -> Option<SearchEngine> {
    let lower = raw.to_ascii_lowercase();
    let host = tauri::Url::parse(raw)
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned));
    let key = host.as_deref().unwrap_or(&lower).trim_start_matches("www.");
    Some(match key {
        "google" | "google.com" | "google.ru" | "google-b-d" | "google-b-1-d" => {
            SearchEngine::Google
        }
        "yandex" | "яндекс" | "yandex.ru" | "yandex.com" | "yandex-ru" => {
            SearchEngine::Yandex
        }
        "bing" | "bing.com" => SearchEngine::Bing,
        "duckduckgo" | "ddg" | "duckduckgo.com" => SearchEngine::DuckDuckGo,
        "brave" | "brave search" | "search.brave.com" => SearchEngine::Brave,
        "yahoo" | "search.yahoo.com" | "yahoo.com" => SearchEngine::Yahoo,
        "ecosia" | "ecosia.org" => SearchEngine::Ecosia,
        _ if lower.starts_with("{google:baseurl}") => SearchEngine::Google,
        _ => return None,
    })
}

fn zoom(data: &mut ImportData, host: &str, value: f64) {
    if !value.is_finite() || !(0.5..=5.).contains(&value) || value == 1. {
        return;
    }
    let Ok(host) = tauri::Url::parse(&format!("https://{host}")) else {
        return;
    };
    if !host.username().is_empty() || host.password().is_some() || !host.has_host() {
        return;
    }
    let origin = host.origin().ascii_serialization();
    data.zoom
        .insert(origin.replacen("https://", "http://", 1), value);
    data.zoom.insert(origin, value);
}

pub(super) fn read(p: &Profile, data: &mut ImportData) -> bool {
    if p.firefox {
        let prefs = fs::read_to_string(p.dir.join("prefs.js")).unwrap_or_default();
        let pref = |key: &str| {
            let start = format!("user_pref(\"{key}\", ");
            prefs
                .lines()
                .find_map(|s| s.strip_prefix(&start)?.strip_suffix(");"))
        };
        data.theme = match pref("extensions.activeThemeID") {
            Some("\"firefox-compact-dark@mozilla.org\"") => Some("dark"),
            Some("\"firefox-compact-light@mozilla.org\"") => Some("light"),
            _ => None,
        };
        if let Some(bytes) = tabs::firefox_json(&p.dir.join("search.json.mozlz4")) {
            if let Ok(search) = serde_json::from_slice::<Value>(&bytes) {
                data.engine = ["current", "defaultEngineId", "appDefaultEngineId"]
                    .iter()
                    .find_map(|k| engine(search["metaData"][*k].as_str()?));
            }
        }
        if let Ok(db) = database(&p.dir.join("content-prefs.sqlite")) {
            if let Ok(mut stmt) = db.prepare(
                "SELECT g.name,p.value FROM prefs p
                JOIN groups g ON g.id=p.groupID JOIN settings s ON s.id=p.settingID
                WHERE s.name='browser.content.full-zoom'",
            ) {
                if let Ok(rows) =
                    stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?)))
                {
                    for (host, value) in rows.flatten() {
                        zoom(data, &host, value);
                    }
                }
            }
        }
        return !prefs.is_empty() || !data.zoom.is_empty() || data.engine.is_some();
    }
    let Some(prefs) = json(&p.dir.join("Preferences")) else {
        return false;
    };
    for key in ["default_search_provider_data", "default_search_provider"] {
        let provider = &prefs[key];
        for obj in [&provider["template_url_data"], provider] {
            data.engine = ["url", "search_url", "keyword", "short_name"]
                .iter()
                .find_map(|k| engine(obj[*k].as_str()?));
            if data.engine.is_some() {
                break;
            }
        }
        if data.engine.is_some() {
            break;
        }
    }
    let theme = &prefs["browser"]["theme"];
    data.theme = match theme["color_scheme2"]
        .as_i64()
        .or_else(|| theme["color_scheme"].as_i64())
    {
        Some(1) => Some("light"),
        Some(2) => Some("dark"),
        _ => None,
    };
    if let Some(partitions) = prefs["partition"]["per_host_zoom_levels"].as_object() {
        for section in partitions.values().filter_map(Value::as_object) {
            for (host, item) in section {
                if let Some(level) = item["zoom_level"].as_f64().or_else(|| item.as_f64()) {
                    zoom(data, host, 1.2_f64.powf(level));
                }
            }
        }
    }
    true
}

pub(super) fn extensions(p: &Profile) -> Option<Vec<String>> {
    if p.firefox {
        let file = json(&p.dir.join("extensions.json"))?;
        return Some(
            file["addons"]
                .as_array()?
                .iter()
                .filter(|a| {
                    a["type"] == "extension"
                        && a["isSystem"] != true
                        && a["isBuiltin"] != true
                        && a["userDisabled"] != true
                })
                .filter_map(|a| a["defaultLocale"]["name"].as_str().map(str::to_owned))
                .collect(),
        );
    }
    let mut names = vec![];
    let root = p.dir.join("Extensions");
    if !root.exists() {
        return Some(names);
    }
    for item in fs::read_dir(root).ok()?.flatten() {
        if !item.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let Some(dir) = fs::read_dir(item.path())
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .map(|e| e.path())
            .max()
        else {
            continue;
        };
        let Some(manifest) = json(&dir.join("manifest.json")) else {
            continue;
        };
        let Some(name) = manifest["name"].as_str() else {
            continue;
        };
        if manifest.get("theme").is_some() || manifest.get("app").is_some() {
            continue;
        }
        if let Some(key) = name
            .strip_prefix("__MSG_")
            .and_then(|s| s.strip_suffix("__"))
        {
            let localized = [
                "ru",
                "en",
                "en_US",
                manifest["default_locale"].as_str().unwrap_or(""),
            ]
            .iter()
            .filter(|s| s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
            .find_map(|lang| {
                let messages = json(&dir.join("_locales").join(lang).join("messages.json"))?;
                let (_, v) = messages
                    .as_object()?
                    .iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case(key))?;
                Some(v["message"].as_str()?.to_owned())
            });
            names.push(localized.unwrap_or_else(|| item.file_name().to_string_lossy().to_string()));
        } else {
            names.push(name.to_owned())
        }
    }
    Some(names)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restrict_search_destinations() {
        assert_eq!(
            engine("https://www.bing.com/search?q={searchTerms}"),
            Some(SearchEngine::Bing)
        );
        assert_eq!(engine("https://google.com.invalid/"), None);
    }
}
