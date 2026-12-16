//! Restore only the visible page of each ordinary tab. Never restore page state,
//! form values, storage or navigation back/forward lists.
use super::{web, Profile};
use serde::Deserialize;
use std::{collections::BTreeMap, fs, io::Read, path::Path};

#[derive(Debug)]
pub(crate) struct Tab {
    pub title: String,
    pub url: String,
    pub pinned: bool,
}

const MAX_BYTES: usize = 128 * 1024 * 1024;

fn read_file(path: &Path) -> Option<Vec<u8>> {
    let mut bytes = vec![];
    fs::File::open(path)
        .ok()?
        .take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() <= MAX_BYTES).then_some(bytes)
}

pub(super) fn firefox_json(path: &Path) -> Option<Vec<u8>> {
    let bytes = read_file(path)?;
    let compressed = bytes.strip_prefix(b"mozLz40\0")?;
    let len = number(compressed, 0)? as usize;
    if len > MAX_BYTES {
        return None;
    }
    let decoded = lz4_flex::block::decompress_size_prepended(compressed).ok()?;
    (decoded.len() == len).then_some(decoded)
}

#[derive(Deserialize)]
struct Session {
    windows: Vec<Window>,
}

#[derive(Deserialize)]
struct Window {
    #[serde(default, rename = "isPrivate")]
    private: bool,
    tabs: Vec<FirefoxTab>,
}

#[derive(Deserialize)]
struct FirefoxTab {
    #[serde(default, rename = "isPrivate")]
    private: bool,
    #[serde(default)]
    pinned: bool,
    index: Option<usize>,
    #[serde(default)]
    entries: Vec<Page>,
}

#[derive(Deserialize)]
struct Page {
    title: Option<String>,
    url: Option<String>,
}

fn firefox(bytes: &[u8]) -> Option<Vec<Tab>> {
    let session: Session = serde_json::from_slice(bytes).ok()?;
    let mut out = vec![];
    for window in session.windows.into_iter().filter(|w| !w.private) {
        for tab in window.tabs.into_iter().filter(|t| !t.private) {
            let index = tab.index.unwrap_or(tab.entries.len()).saturating_sub(1);
            let Some(entry) = tab.entries.get(index) else {
                continue;
            };
            if let Some(url) = entry.url.as_deref().and_then(web) {
                out.push(Tab {
                    title: entry.title.clone().unwrap_or_default(),
                    url,
                    pinned: tab.pinned,
                });
            }
        }
    }
    Some(out)
}

#[derive(Default)]
struct ChromeTab {
    window: u32,
    position: u32,
    pinned: bool,
    selected: Option<u32>,
    pages: BTreeMap<u32, (String, String)>,
}

fn number(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        bytes.get(offset..offset.checked_add(4)?)?.try_into().ok()?,
    ))
}

// Chromium sessions/core/session_service_commands.cc and serialized_navigation_entry.cc.
// Only unencrypted SNSS versions. Unknown commands are skipped by record length.
fn chromium(bytes: &[u8]) -> Option<Vec<Tab>> {
    if !bytes.starts_with(b"SNSS") || !matches!(number(bytes, 4)?, 1 | 3) {
        return None;
    }
    let mut data = bytes.get(8..)?;
    let mut tabs = BTreeMap::<u32, ChromeTab>::new();
    while !data.is_empty() {
        let size = u16::from_le_bytes(data.get(..2)?.try_into().ok()?) as usize;
        let (&kind, payload) = data.get(2..2 + size)?.split_first()?;
        data = &data[2 + size..];
        let id = || number(payload, 0);
        let value = || number(payload, 4);
        match kind {
            0 => tabs.entry(value()?).or_default().window = id()?,
            2 => tabs.entry(id()?).or_default().position = value()?,
            6 => {
                // Pickle header, tab ID, navigation index, aligned URL, UTF-16 title.
                let index = number(payload, 8)?;
                let len = number(payload, 12)? as usize;
                if len > payload.len() {
                    return None;
                }
                let url = std::str::from_utf8(payload.get(16..16 + len)?).ok()?;
                let start = 16 + len.next_multiple_of(4);
                let units = number(payload, start)? as usize;
                if units > payload.len() / 2 {
                    return None;
                }
                let title = payload
                    .get(start + 4..start + 4 + units * 2)?
                    .chunks_exact(2)
                    .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                    .collect::<Vec<_>>();
                let tab = tabs.entry(value()?).or_default();
                if let Some(url) = web(url) {
                    tab.pages
                        .insert(index, (url, String::from_utf16_lossy(&title)));
                } else {
                    tab.pages.remove(&index);
                }
            }
            7 => tabs.entry(id()?).or_default().selected = Some(value()?),
            12 => tabs.entry(id()?).or_default().pinned = *payload.get(4)? != 0,
            3 | 16 => {
                tabs.remove(&id()?);
            }
            4 | 17 => {
                let window = id()?;
                tabs.retain(|_, t| t.window != window);
            }
            5 => {
                let from = value()?;
                tabs.entry(id()?)
                    .or_default()
                    .pages
                    .retain(|i, _| *i < from);
            }
            11 | 24 => {
                let (from, count) = if kind == 11 {
                    (0, value()?)
                } else {
                    (value()?, number(payload, 8)?)
                };
                let end = from.checked_add(count)?;
                let tab = tabs.entry(id()?).or_default();
                let shift = |i: u32| {
                    if i < from {
                        Some(i)
                    } else if i >= end {
                        Some(i - count)
                    } else {
                        None
                    }
                };
                tab.pages = std::mem::take(&mut tab.pages)
                    .into_iter()
                    .filter_map(|(i, page)| Some((shift(i)?, page)))
                    .collect();
                tab.selected = tab.selected.and_then(shift);
            }
            _ => {}
        }
    }
    let mut ordered: Vec<_> = tabs.into_values().filter(|t| t.window != 0).collect();
    ordered.sort_by_key(|t| (t.window, t.position));
    Some(
        ordered
            .into_iter()
            .filter_map(|mut t| {
                let (url, title) = t.pages.remove(&t.selected.unwrap_or(0))?;
                Some(Tab {
                    url,
                    title,
                    pinned: t.pinned,
                })
            })
            .collect(),
    )
}

pub(super) fn read(profile: &Profile) -> Result<Vec<Tab>, &'static str> {
    let dir = &profile.dir;
    if profile.firefox {
        let path = [
            "sessionstore.jsonlz4",
            "sessionstore-backups/recovery.jsonlz4",
        ]
        .map(|file| dir.join(file))
        .into_iter()
        .filter(|p| p.is_file())
        .max_by_key(|p| p.metadata().and_then(|m| m.modified()).ok());
        let Some(path) = path else { return Ok(vec![]) };
        return firefox_json(&path)
            .and_then(|bytes| firefox(&bytes))
            .ok_or("Не удалось прочитать вкладки Firefox.");
    }
    let latest = fs::read_dir(dir.join("Sessions"))
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            Some((
                e.file_name()
                    .to_str()?
                    .strip_prefix("Session_")?
                    .parse::<u64>()
                    .ok()?,
                e.path(),
            ))
        })
        .max_by_key(|(stamp, _)| *stamp)
        .map(|(_, path)| path)
        .unwrap_or_else(|| dir.join("Current Session"));
    if !latest.is_file() {
        return Ok(vec![]);
    }
    let bytes = read_file(&latest).ok_or("Не удалось прочитать файл вкладок.")?;
    if bytes.starts_with(b"SNSS") && !matches!(number(&bytes, 4), Some(1 | 3)) {
        return Err("Защищённый или неизвестный формат вкладок. Можно загрузить их из HTML.");
    }
    chromium(&bytes).ok_or("Не удалось прочитать вкладки.")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_selected_non_private_pages() {
        let session = br#"{"windows":[{"tabs":[{"index":2,"pinned":true,"entries":[{"url":"https://old.invalid"},{"url":"https://visible.invalid","title":"Test"}]},{"entries":[{"url":"about:blank"}]}]},{"isPrivate":true,"tabs":[{"entries":[{"url":"https://private.invalid"}]}]}]}"#;
        let tabs = firefox(session).unwrap();
        assert_eq!(tabs.len(), 1);
        assert!(tabs[0].pinned);
        assert_eq!(tabs[0].url, "https://visible.invalid/");
    }
    #[test]
    fn restore_chromium_tabs_and_skip_closed() {
        let mut data = b"SNSS\x03\0\0\0".to_vec();
        let mut record = |kind: u8, payload: &[u32], tail: &[u8]| {
            data.extend_from_slice(&((payload.len() * 4 + tail.len() + 1) as u16).to_le_bytes());
            data.push(kind);
            data.extend(payload.iter().flat_map(|x| x.to_le_bytes()));
            data.extend_from_slice(tail);
        };
        for id in [2, 3] {
            record(0, &[1, id], &[]);
            record(
                6,
                &[40, id, 1, 18],
                b"https://example.io\0\0\x02\0\0\0A\0B\0",
            );
            record(7, &[id, 1], &[]);
        }
        record(12, &[2, 1], &[]);
        record(16, &[3], &[]);
        let tabs = chromium(&data).unwrap();
        assert_eq!(tabs.len(), 1);
        assert!(tabs[0].pinned);
        assert_eq!(tabs[0].title, "AB");
        data.pop();
        assert!(chromium(&data).is_none());
        assert!(chromium(b"SNSS\x05\0\0\0").is_none());
    }
}
