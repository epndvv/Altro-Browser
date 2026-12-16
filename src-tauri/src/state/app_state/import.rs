use super::*;
use crate::migration::{web, Link, Tab};

impl AppState {
    pub fn import_links(&self, entries: Vec<Link>, as_tabs: bool) -> AppResult<usize> {
        let mut batch = ImportData::default();
        if as_tabs {
            batch.tabs = entries
                .into_iter()
                .filter_map(|(title, raw, _)| {
                    Some(Tab {
                        title,
                        url: web(&raw)?,
                        pinned: false,
                    })
                })
                .collect();
        } else {
            batch.links = entries;
        }
        let report = self.import_data(batch)?;
        Ok(report.links + report.tabs)
    }

    /// Stage a profile in a copy of the store. A failed disk write must not
    /// leave half an import in memory or replace live WebViews / private tabs.
    pub(crate) fn import_data(&self, batch: ImportData) -> AppResult<ImportReport> {
        let path = lock(&self.0.store_path)?.clone();
        let _write = lock(&self.0.store_io)?;
        let mut data = lock(&self.0.data)?;
        let mut store = Self::persisted(&data);
        let mut result = ImportReport::default();

        if !batch.links.is_empty() {
            let mut seen: HashSet<_> = store
                .bookmarks
                .iter()
                .map(|b| (b.url.clone(), b.folder.clone()))
                .collect();
            for (title, raw, folder) in batch.links {
                let Some(url) = web(&raw) else { continue };
                if !seen.insert((url.clone(), folder.clone())) {
                    continue;
                }
                store.next_record_id += 1;
                store.bookmarks.push(Bookmark {
                    id: format!("b-{}", store.next_record_id),
                    title: label(&title, &url),
                    url,
                    folder,
                    favicon: None,
                    favicon_height: None,
                    favicon_width: None,
                });
                result.links += 1;
            }
        }

        if !batch.visits.is_empty() {
            // Match by occurrence, retaining multiple visits in the same second.
            let mut known = HashMap::new();
            for h in &data.history {
                *known.entry((h.url.clone(), h.visited_at)).or_insert(0usize) += 1;
            }
            for mut visit in batch.visits {
                if consume(&mut known, (visit.url.clone(), visit.visited_at)) {
                    continue;
                }
                store.next_record_id += 1;
                visit.id = format!("h-{}", store.next_record_id);
                store.history.push(visit);
                result.visits += 1;
            }
            store.history.sort_by_key(|h| h.visited_at);
        }

        if !batch.downloads.is_empty() {
            let mut seen: HashSet<_> = store
                .downloads
                .iter()
                .map(|d| (d.started_at, d.file_name.clone(), d.url.clone()))
                .collect();
            for mut item in batch.downloads {
                if !seen.insert((item.started_at, item.file_name.clone(), item.url.clone())) {
                    continue;
                }
                store.next_download_id += 1;
                item.id = format!("d-{}", store.next_download_id);
                store.downloads.push(item);
                result.downloads += 1;
            }
            store.downloads.sort_by_key(|d| d.started_at);
        }

        let mut known = HashMap::new();
        for t in &store.tabs {
            *known.entry((t.url.clone(), t.pinned)).or_insert(0usize) += 1;
        }
        let mut new_tabs = vec![];
        let mut next = data.next_id;
        for tab in batch.tabs {
            if consume(&mut known, (tab.url.clone(), tab.pinned)) {
                continue;
            }
            next += 1;
            let mut meta = TabMeta::new_tab(format!("tab-{next}"));
            meta.title = label(&tab.title, &tab.url);
            meta.url = tab.url;
            meta.pinned = tab.pinned;
            store.tabs.push(PersistedTab {
                id: meta.id.clone(),
                title: meta.title.clone(),
                url: meta.url.clone(),
                pinned: meta.pinned,
                ..Default::default()
            });
            new_tabs.push(BrowserTab::new(meta));
        }
        result.tabs = new_tabs.len();
        if !new_tabs.is_empty() {
            store.tabs.sort_by_key(|t| !t.pinned);
            store.pinned_tabs = store.tabs.iter().filter(|t| t.pinned).cloned().collect();
        }

        for (origin, level) in batch.zoom {
            if let std::collections::hash_map::Entry::Vacant(slot) = store.zoom.entry(origin) {
                slot.insert(level);
                result.zoom += 1;
            }
        }
        if let Some(engine) = batch.engine {
            store.search_engine = engine;
            result.engine = Some(engine);
        }
        result.theme = batch.theme;
        for name in batch.extensions {
            if !store.extension_names.contains(&name) {
                store.extension_names.push(name);
                result.extensions += 1;
            }
        }
        store.extension_names.sort();
        if let Some(path) = path {
            self.write_store(&path, &store)?;
        }
        data.search_engine = store.search_engine;
        data.extension_names = store.extension_names;
        data.zoom = store.zoom;
        data.next_record_id = store.next_record_id;
        data.next_download_id = store.next_download_id;
        data.bookmarks = store.bookmarks;
        data.suggestions = None;
        data.history = store.history;
        data.downloads = store.downloads;
        data.next_id = next;
        data.tabs.extend(new_tabs);
        data.tabs.sort_by_key(|t| !t.meta.pinned);
        Ok(result)
    }
}

fn consume<K: std::hash::Hash + Eq>(map: &mut HashMap<K, usize>, key: K) -> bool {
    if let Some(n) = map.get_mut(&key) {
        if *n > 0 {
            *n -= 1;
            return true;
        }
    }
    false
}

fn label(title: &str, url: &str) -> String {
    if title.trim().is_empty() {
        host_of_url(url)
    } else {
        title.trim().to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn batch() -> ImportData {
        let url = "https://example.org/".to_owned();
        ImportData {
            links: vec![
                ("A".into(), url.clone(), vec!["One".into()]),
                ("B".into(), url.clone(), vec!["Two".into()]),
            ],
            visits: (0..1250)
                .map(|i| HistoryEntry {
                    id: String::new(),
                    title: "A".into(),
                    url: url.clone(),
                    visited_at: 100 + i / 2,
                    visit_count: 1,
                })
                .collect(),
            tabs: vec![Tab {
                title: "Pinned".into(),
                url,
                pinned: true,
            }],
            engine: Some(SearchEngine::DuckDuckGo),
            extensions: vec!["Sample".into()],
            ..Default::default()
        }
    }

    #[test]
    fn import_is_repeatable_and_survives_restart() {
        let state = AppState::new();
        let active = state.create_tab().unwrap().id;
        let path = std::env::temp_dir().join(format!(
            "altro-import-{}-{}.json",
            std::process::id(),
            unix_seconds()
        ));
        *lock(&state.0.store_path).unwrap() = Some(path.clone());
        let first = state.import_data(batch()).unwrap();
        assert_eq!(
            (first.visits, first.tabs, first.links, first.extensions),
            (1250, 1, 2, 1)
        );
        let second = state.import_data(batch()).unwrap();
        assert_eq!(
            (second.visits, second.tabs, second.links, second.extensions),
            (0, 0, 0, 0)
        );
        let restored = AppState::new();
        restored
            .apply_persisted(serde_json::from_slice(&fs::read(&path).unwrap()).unwrap())
            .unwrap();
        fs::remove_file(path).unwrap();
        let snap = restored.snapshot().unwrap();
        assert_eq!(snap.active_tab_id, Some(active));
        assert!(snap.tabs[0].pinned);
        assert_eq!(snap.bookmarks[0].folder, vec!["One"]);
        assert_eq!(snap.search_engine, SearchEngine::DuckDuckGo);
        assert_eq!(snap.history_total, 1250);
        assert_eq!(snap.history.len(), RECENT_HISTORY);
        lock(&restored.0.data).unwrap().tabs[1].meta.url = "altro://history".into();
        assert_eq!(restored.snapshot().unwrap().history.len(), 1250);
    }

    #[test]
    fn no_partial_import_on_failed_write() {
        let state = AppState::new();
        *lock(&state.0.store_path).unwrap() =
            Some(std::env::current_exe().unwrap().join("store.json"));
        assert!(state.import_data(batch()).is_err());
        let snap = state.snapshot().unwrap();
        assert!(snap.tabs.is_empty() && snap.bookmarks.is_empty() && snap.history.is_empty());
    }
}
