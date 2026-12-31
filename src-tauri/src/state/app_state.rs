mod import;
use crate::{
    migration::{ImportData, ImportReport},
    models::SearchEngine,
    diagnostics,
    error::{AppError, AppResult},
    icon_fetch::{self, FetchedIcon},
    models::{Bookmark, BrowserSnapshot, DownloadEntry, DownloadSnapshot, HistoryEntry, Suggestion, TabMeta},
    tab_sleep::{self, AudioState, FormState, SleepFacts},
    url::{
        canonical_internal_url, host_of_url, normalize_bookmark_url, normalize_with_engine, NavTarget,
    },
    webview_tweaks,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Condvar, Mutex, MutexGuard,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tauri::{
    webview::{DownloadEvent, WebviewBuilder},
    AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, Url, Webview, WebviewUrl, Window,
    WindowEvent, Wry,
};

const CHROME_H: f64 = 84.0;
const TAB_SIDEBAR_W: f64 = 224.0;
const UPDATE_EVENT: &str = "tab://updated";
/// Хром receives shortcut names from tab WebViews, which have no IPC access.
pub const HOTKEY_EVENT: &str = "altro://hotkey";
// Keep routine IPC updates small. The history page gets the complete journal.
const RECENT_HISTORY: usize = 500;
/// Кэш иконок по домену. Ограничение не даёт store расти бесконечно.
const FAVICON_LIMIT: usize = 256;
const STORE_FILE: &str = "altro-store.json";
/// Изменения сессии пишутся на диск после короткой паузы, а не на каждый клик.
const SAVE_DEBOUNCE: Duration = Duration::from_millis(500);
const UPDATE_DELAY: Duration = Duration::from_millis(100);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Update {
    Downloads,
    Browser,
}

#[derive(Default)]
struct Pending {
    save_at: Option<Instant>,
    poll_at: Option<Instant>,
    update: Option<(Instant, Update)>,
}

impl Pending {
    fn next_deadline(&self) -> Option<Instant> {
        [self.save_at, self.poll_at, self.update.map(|(at, _)| at)].into_iter().flatten().min()
    }

    fn queue(&mut self, update: Update) {
        match &mut self.update {
            None => self.update = Some((Instant::now() + UPDATE_DELAY, update)),
            // Срок первого события сохраняем даже при непрерывной загрузке.
            Some((_, kind)) if update == Update::Browser => *kind = update,
            _ => {}
        }
    }

    fn take_due(&mut self, now: Instant) -> (Option<Update>, bool) {
        let update = match self.update {
            Some((at, kind)) if at <= now => {
                self.update = None;
                Some(kind)
            }
            _ => None,
        };
        let save = self.save_at.is_some_and(|at| at <= now);
        if save {
            self.save_at = None;
        }
        (update, save)
    }
}

struct BrowserTab {
    meta: TabMeta,
    dock_width: u32,
    webview: Option<Webview>,
    // Only the last WebView2 navigation may dismiss the loading indicator.
    navigation_id: Option<u64>,
    /// Когда вкладка стала неактивной. `None` — она на виду.
    hidden_since: Option<Instant>,
    /// Наша отметка: последний `TrySuspend` завершился успешно.
    suspended: bool,
    /// Идёт асинхронная проверка формы — второй запрос не нужен.
    form_probe_pending: bool,
    /// Когда последний раз спрашивали страницу о форме (чтобы не спамить JS).
    form_probed_at: Option<Instant>,
}

impl BrowserTab {
    fn new(meta: TabMeta) -> Self {
        Self {
            meta,
            dock_width: 0,
            webview: None,
            navigation_id: None,
            hidden_since: None,
            suspended: false,
            form_probe_pending: false,
            form_probed_at: None,
        }
    }
}

fn is_web_url(url: &str) -> bool {
    url.starts_with("http://") || url.starts_with("https://")
}

fn numeric_suffix(id: &str, prefix: &str) -> Option<u64> {
    id.strip_prefix(prefix)?.parse::<u64>().ok()
}

/// В сессию попадают только адреса, которые браузер умеет открыть заново.
fn is_restorable_url(url: &str) -> bool {
    if canonical_internal_url(url).is_some() {
        return true;
    }
    Url::parse(url)
        .map(|parsed| parsed.scheme() == "http" || parsed.scheme() == "https")
        .unwrap_or(false)
}

/// Старые закладки без размера иконки считаем мелкими (16px из WebView2).
fn bookmark_quality(bookmark: &Bookmark) -> u32 {
    if bookmark
        .favicon
        .as_deref()
        .is_some_and(|value| value.starts_with("data:image/svg+xml"))
    {
        512
    } else {
        bookmark
            .favicon_width
            .zip(bookmark.favicon_height)
            .map(|(width, height)| width.max(height))
            .unwrap_or(16)
    }
}

/// Совпадение адресов с учётом перехода между `site.com` и `www.site.com`.
fn same_bookmark_page(a: &str, b: &str) -> bool {
    fn key(value: &str) -> (&str, &str) {
        let Some((scheme, rest)) = value.split_once("://") else { return (value, "") };
        (scheme, rest.strip_prefix("www.").unwrap_or(rest))
    }
    a == b || key(a) == key(b)
}

/// Контентные вкладки не должны открывать интерфейс Altro.
fn is_allowed_navigation(url: &Url) -> bool {
    if url.as_str() == "about:blank" {
        return true;
    }
    let Some(host) = url.host_str() else { return false };
    let host = host.trim_end_matches('.');
    matches!(url.scheme(), "http" | "https")
        && !host.eq_ignore_ascii_case("tauri.localhost")
        && !(cfg!(dev) && host == "localhost" && url.port() == Some(1420))
}

/// `target="_blank"` и `window.open` превращаем в обычную вкладку только для веб-адресов.
fn is_allowed_new_window(url: &Url) -> bool {
    (url.scheme() == "http" || url.scheme() == "https") && is_allowed_navigation(url)
}

/// Добавляет визит. Повторные загрузки одного адреса увеличивают счётчик,
/// а не создают запись на каждый `SourceChanged`.
fn push_visit(data: &mut Data, url: &str, title: &str) -> bool {
    data.records_changed();
    let now = unix_seconds();
    if data.history.last().map(|entry| entry.url.as_str()) == Some(url) {
        if let Some(entry) = data.history.last_mut() {
            entry.visited_at = now;
            entry.visit_count = entry.visit_count.max(1).saturating_add(1);
            if !title.trim().is_empty() {
                entry.title = title.to_string();
            }
        }
        return false;
    }

    data.next_record_id += 1;
    data.history.push(HistoryEntry {
        id: format!("h-{}", data.next_record_id),
        title: title.to_string(),
        url: url.to_string(),
        visited_at: now,
        visit_count: 1,
    });
    true
}

/// Ключ, по которому история и закладки считаются одной страницей.
fn suggestion_key(url: &str) -> String {
    url.trim()
        .trim_end_matches('/')
        .replacen("://www.", "://", 1)
        .to_lowercase()
}

/// Приводит домен к виду, который показывается в подсказке.
fn suggestion_host(url: &str) -> String {
    host_of_url(url).trim_start_matches("www.").to_lowercase()
}

/// Ключ общего кэша иконок. `None` для внутренних страниц и мусорных адресов.
fn favicon_domain(url: &str) -> Option<String> {
    if !is_web_url(url) {
        return None;
    }
    let host = suggestion_host(url);
    (!host.is_empty()).then_some(host)
}

/// Накопитель для скорости: последний замер и сглаженное значение.
/// Живёт только в памяти и не попадает в store.
struct DownloadSample {
    bytes: u64,
    at: Instant,
    speed: u64,
}

struct Data {
    // Keep an index for subsequent keystrokes instead of parsing every URL again.
    suggestions: Option<Arc<Vec<(String, Suggestion)>>>,
    records_revision: u64,
    download_folder: Option<String>,
    system_download_folder: Option<String>,
    ask_download_location: bool,
    search_engine: SearchEngine,
    extension_names: Vec<String>,
    zoom: HashMap<String, f64>,
    private_zoom: HashMap<String, f64>,
    tabs: Vec<BrowserTab>,
    active_id: Option<String>,
    fullscreen_view: Option<Webview>,
    browser_fullscreen: bool,
    tab_sidebar: bool,
    next_id: u64,
    history: Vec<HistoryEntry>,
    bookmarks: Vec<Bookmark>,
    downloads: Vec<DownloadEntry>,
    /// Домен → data: URL иконки. Общий для вкладок, закладок и истории.
    favicon_revision: u64,
    favicons: HashMap<String, String>,
    next_record_id: u64,
    next_download_id: u64,
    download_samples: HashMap<String, DownloadSample>,
}

impl Data {
    fn records_changed(&mut self) {
        self.suggestions = None;
        self.records_revision += 1;
    }

    fn active_page(&self, id: &str) -> Option<&Webview> {
        if self.active_id.as_deref() != Some(id) {
            return None;
        }
        self.tabs.iter().find(|tab| tab.meta.id == id && tab.meta.load_error.is_none())?.webview.as_ref()
    }

    fn page_is_fullscreen(&self, id: &str) -> bool {
        self.fullscreen_view.as_ref().is_some_and(|view| view.label() == id)
    }

    #[cfg(windows)]
    fn update_fullscreen(&mut self, id: &str, enabled: bool) -> bool {
        if self.page_is_fullscreen(id) == enabled {
            return false;
        }
        self.fullscreen_view = if enabled {
            let Some(view) = self.active_page(id) else { return false };
            Some(view.clone())
        } else {
            None
        };
        true
    }
}

/// Вкладка сессии. WebView при восстановлении не создаётся: страница грузится
/// только при первом выборе вкладки.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct PersistedTab {
    id: String,
    title: String,
    url: String,
    /// Отсутствует в старых store: иконки просто не будет до нового события.
    #[serde(default)]
    favicon: Option<String>,
    #[serde(default)]
    pinned: bool,
    /// Приватные вкладки никогда не пишутся в сессию.
    #[serde(default)]
    private: bool,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct PersistedStore {
    download_folder: Option<String>,
    ask_download_location: bool,
    search_engine: SearchEngine,
    extension_names: Vec<String>,
    zoom: HashMap<String, f64>,
    history: Vec<HistoryEntry>,
    bookmarks: Vec<Bookmark>,
    downloads: Vec<DownloadEntry>,
    /// Домен → data: URL. В старых store поля нет.
    #[serde(default)]
    favicons: HashMap<String, String>,
    next_record_id: u64,
    next_download_id: u64,
    /// Все обычные вкладки в порядке слева направо.
    tabs: Vec<PersistedTab>,
    active_tab_id: Option<String>,
    /// Читается только для миграции store, созданных до появления сессии.
    pinned_tabs: Vec<PersistedTab>,
}

struct Inner {
    data: Mutex<Data>,
    window: Mutex<Option<Window>>,
    chrome: Mutex<Option<Webview>>,
    store_path: Mutex<Option<PathBuf>>,
    /// Отдельный mutex: снимок и запись не должны перемешиваться.
    store_io: Mutex<()>,
    last_saved: Mutex<Option<String>>,
    pending: Mutex<Pending>,
    wake_worker: Condvar,
    sequence: AtomicU64,
}

/// Всё состояние браузера. Клонирование дёшево: внутри один `Arc`.
#[derive(Clone)]
pub struct AppState(Arc<Inner>);

fn lock<T>(mutex: &Mutex<T>) -> AppResult<MutexGuard<'_, T>> {
    mutex
        .lock()
        .map_err(|_| AppError::new("state lock poisoned"))
}

fn title_from_url(url: &Url) -> String {
    url.host_str()
        .map(str::to_string)
        .unwrap_or_else(|| "Загрузка…".into())
}

/// Имя файла для панели загрузок: сначала путь WebView2, потом URL.
fn file_name_for(url: &str, path: &Path) -> String {
    if let Some(name) = path.file_name().and_then(|value| value.to_str()) {
        if !name.is_empty() {
            return name.to_string();
        }
    }
    Url::parse(url)
        .ok()
        .and_then(|parsed| {
            parsed
                .path_segments()
                .and_then(|mut segments| segments.next_back())
                .filter(|name| !name.is_empty())
                .map(str::to_string)
        })
        .unwrap_or_else(|| "загрузка".into())
}

fn unix_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// Переносит профиль WebView2 (cookies, localStorage, сессии сайтов) из
/// каталога старого identifier. Tauri хранит его в `app_local_data_dir`.
fn migrate_webview_profile(app: &AppHandle) {
    let Ok(local) = app.path().local_data_dir() else {
        return;
    };
    let legacy = local.join("com.lumen.browser");
    let target = local.join("com.altro.browser");
    if !legacy.exists() {
        return;
    }
    if target.exists() {
        // Новый каталог мог быть создан пустым при инициализации Tauri.
        let empty = fs::read_dir(&target)
            .map(|mut entries| entries.next().is_none())
            .unwrap_or(false);
        if !empty || fs::remove_dir(&target).is_err() {
            return;
        }
    }
    // Каталоги лежат на одном томе, поэтому переименование быстрое и атомарное.
    if let Err(error) = fs::rename(&legacy, &target) {
        eprintln!("altro: could not migrate webview profile: {error}");
    }
}

/// Сохраняем нечитаемый store, чтобы пользователь не потерял историю.
fn backup_corrupted_store(path: &Path) {
    let name = format!(
        "altro-store.corrupt-{}-{}.json",
        unix_seconds(),
        std::process::id()
    );
    let backup = path.with_file_name(name);
    if let Err(error) = fs::rename(path, &backup) {
        eprintln!("altro: could not back up {}: {error}", path.display());
    }
}

/// Replaces the persisted store with a freshly written temporary file.
///
/// `std::fs::rename(temp, target)` does not overwrite existing files on
/// Windows, so a plain rename makes every second save fail there. Keep the
/// operation serialized by `store_io` and use a same-directory backup as a
/// rollback point.
fn replace_store_file(temporary: &Path, path: &Path) -> AppResult<()> {
    #[cfg(windows)]
    {
        if !path.exists() {
            fs::rename(temporary, path)?;
            return Ok(());
        }

        let backup = path.with_extension(format!(
            "{}.bak-{}",
            path.extension()
                .and_then(|value| value.to_str())
                .unwrap_or("store"),
            std::process::id()
        ));
        if backup.exists() {
            let _ = fs::remove_file(&backup);
        }
        fs::rename(path, &backup)?;
        match fs::rename(temporary, path) {
            Ok(()) => {
                let _ = fs::remove_file(&backup);
                Ok(())
            }
            Err(error) => {
                let _ = fs::rename(&backup, path);
                Err(error.into())
            }
        }
    }

    #[cfg(not(windows))]
    {
        fs::rename(temporary, path)?;
        Ok(())
    }
}

impl Default for AppState {
    fn default() -> Self {
        Self(Arc::new(Inner {
            data: Mutex::new(Data {
                suggestions: None,
                records_revision: 0,
                download_folder: None,
                system_download_folder: None,
                ask_download_location: false,
                search_engine: SearchEngine::default(),
                extension_names: vec![],
                zoom: HashMap::new(),
                private_zoom: HashMap::new(),
                tabs: Vec::new(),
                active_id: None,
                fullscreen_view: None,
                browser_fullscreen: false,
                tab_sidebar: false,
                next_id: 0,
                history: Vec::new(),
                bookmarks: Vec::new(),
                downloads: Vec::new(),
                favicon_revision: 0,
                favicons: HashMap::new(),
                next_record_id: 0,
                next_download_id: 0,
                download_samples: HashMap::new(),
            }),
            window: Mutex::new(None),
            chrome: Mutex::new(None),
            store_path: Mutex::new(None),
            store_io: Mutex::new(()),
            last_saved: Mutex::new(None),
            pending: Mutex::new(Pending::default()),
            wake_worker: Condvar::new(),
            sequence: AtomicU64::new(0),
        }))
    }
}

impl AppState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Загружает историю и закладки из каталога данных приложения.
    pub fn load(&self, app: &AppHandle) -> AppResult<()> {
        let migrate = app.config().identifier == "com.altro.browser";
        if migrate { migrate_webview_profile(app); }

        let directory = app.path().app_data_dir()?;
        fs::create_dir_all(&directory)?;
        let path = directory.join(STORE_FILE);

        // Миграция со старого bundle identifier `com.lumen.browser`:
        // данные хранились в `%APPDATA%\com.lumen.browser\lumen-store.json`.
        // Копируем файл один раз, оригинал оставляем на месте.
        if migrate && !path.exists() {
            if let Ok(data_dir) = app.path().data_dir() {
                let legacy = data_dir.join("com.lumen.browser").join("lumen-store.json");
                if legacy.exists() {
                    let _ = fs::copy(&legacy, &path);
                }
            }
        }

        if !path.exists() && !directory.join("welcome-done").exists() {
            // A read-only profile must still be able to start.
            let _ = fs::write(directory.join("welcome-pending"), []);
        }
        let persisted = if path.exists() {
            match fs::read_to_string(&path)
                .ok()
                .and_then(|text| serde_json::from_str::<PersistedStore>(&text).ok())
            {
                Some(store) => store,
                None => {
                    eprintln!("altro: ignoring corrupted store at {}", path.display());
                    backup_corrupted_store(&path);
                    PersistedStore::default()
                }
            }
        } else {
            PersistedStore::default()
        };

        self.apply_persisted(persisted)?;
        lock(&self.0.data)?.system_download_folder = app.path().download_dir().ok().map(|p| p.to_string_lossy().into_owned());
        // Путь появляется только после загрузки: до этого save_store ничего
        // не пишет и пустое стартовое состояние не затирает файл сессии.
        *lock(&self.0.store_path)? = Some(path);
        let state = self.clone();
        let handle = app.clone();
        std::thread::Builder::new()
            .name("altro-sync".into())
            .spawn(move || state.run_worker(handle))?;
        Ok(())
    }

    /// Один поток ждёт первого события или ближайшего срока без опроса в простое.
    fn run_worker(&self, app: AppHandle) {
        let wake = &self.0.wake_worker;
        let mut sleep_at = Instant::now() + tab_sleep::TICK;
        while let Ok(mut pending) = self.0.pending.lock() {
            loop {
                let at = pending.next_deadline().map_or(sleep_at, |at| at.min(sleep_at));
                let delay = at.saturating_duration_since(Instant::now());
                if delay.is_zero() {
                    break;
                }
                let Ok((guard, _)) = wake.wait_timeout(pending, delay) else { return };
                pending = guard;
            }
            let now = Instant::now();
            let (update, save) = pending.take_due(now);
            let poll = pending.poll_at.is_some_and(|at| at <= now);
            if poll {
                pending.poll_at = None;
            }
            drop(pending);
            if poll {
                self.poll_download_bytes();
            }
            if now >= sleep_at {
                sleep_at = now + tab_sleep::TICK;
                self.sleep_tick();
            }

            match update {
                Some(Update::Browser) => {
                    if let Ok(snapshot) = self.snapshot() {
                        let _ = app.emit_to("chrome", UPDATE_EVENT, snapshot);
                    }
                }
                Some(Update::Downloads) => {
                    if let Ok(snapshot) = self.download_snapshot() {
                        let _ = app.emit_to("chrome", UPDATE_EVENT, snapshot);
                    }
                }
                None => {}
            }
            if save {
                if let Err(error) = self.save_store() {
                    eprintln!("altro: session save failed: {error}");
                    self.schedule_save();
                }
            }
        }
    }

    /// Разбор store вынесен отдельно, чтобы проверить чтение старого формата
    /// без реального AppHandle.
    fn apply_persisted(&self, persisted: PersistedStore) -> AppResult<()> {
        // Новый формат хранит всю сессию. Старый — только закреплённые вкладки.
        let mut stored = persisted.tabs;
        if stored.is_empty() && !persisted.pinned_tabs.is_empty() {
            stored = persisted
                .pinned_tabs
                .into_iter()
                .map(|mut tab| {
                    tab.pinned = true;
                    tab
                })
                .collect();
        }

        let mut seen = HashSet::new();
        stored.retain(|tab| {
            !tab.private
                && !tab.id.is_empty()
                && !tab.url.is_empty()
                && is_restorable_url(&tab.url)
                && seen.insert(tab.id.clone())
        });
        // Инвариант панели: закреплённые идут слева, обычные — справа.
        stored.sort_by_key(|tab| !tab.pinned);

        let next_id = stored
            .iter()
            .filter_map(|tab| tab.id.strip_prefix("tab-")?.parse::<u64>().ok())
            .max()
            .unwrap_or(0);
        let tabs = stored
            .into_iter()
            .map(|item| {
                // Старые сессии хранят `lumen://...`: при загрузке приводим их к `altro://`.
                let url = canonical_internal_url(&item.url)
                    .map(str::to_string)
                    .unwrap_or_else(|| item.url.clone());
                // Старый store мог не сохранить иконку вкладки: берём из общего кэша.
                let favicon = item.favicon.or_else(|| {
                    favicon_domain(&url).and_then(|key| persisted.favicons.get(&key).cloned())
                });
                BrowserTab::new(TabMeta {
                    id: item.id,
                    title: item.title,
                    url,
                    loading: false,
                    favicon,
                    can_back: false,
                    can_forward: false,
                    pinned: item.pinned,
                    private: false,
                    load_error: None,
                })
            })
            .collect::<Vec<_>>();
        let active_id = persisted
            .active_tab_id
            .filter(|id| tabs.iter().any(|tab| &tab.meta.id == id));

        let mut data = lock(&self.0.data)?;
        data.tabs = tabs;
        data.search_engine = persisted.search_engine;
        data.ask_download_location = persisted.ask_download_location;
        data.download_folder = persisted.download_folder.filter(|path| Path::new(path).is_absolute());
        data.extension_names = persisted.extension_names;
        data.zoom = persisted.zoom;
        data.active_id = active_id;
        data.next_id = next_id;
        data.history = persisted.history;
        data.records_changed();
        data.bookmarks = persisted.bookmarks;
        data.favicon_revision += 1;
        data.favicons = persisted.favicons;
        // Незавершённые загрузки после перезапуска уже неактуальны.
        data.downloads = persisted
            .downloads
            .into_iter()
            .map(|mut download| {
                if download.state == "active" || download.state == "paused" {
                    download.state = "failed".into();
                    download.finished_at = Some(unix_seconds());
                }
                // Скорость и возможность продолжить живут только в текущем сеансе.
                download.speed = None;
                download.can_resume = false;
                download
            })
            .collect();
        data.download_samples.clear();
        let max_record_id = data
            .history
            .iter()
            .filter_map(|item| numeric_suffix(&item.id, "h-"))
            .chain(
                data.bookmarks
                    .iter()
                    .filter_map(|item| numeric_suffix(&item.id, "b-")),
            )
            .max()
            .unwrap_or(0);
        let max_download_id = data
            .downloads
            .iter()
            .filter_map(|item| numeric_suffix(&item.id, "d-"))
            .max()
            .unwrap_or(0);
        data.next_record_id = persisted.next_record_id.max(max_record_id);
        data.next_download_id = persisted.next_download_id.max(max_download_id);
        Ok(())
    }

    /// Привязывает окно и хром-WebView, синхронизирует bounds при ресайзе.
    pub fn attach(&self, window: Window, chrome: Webview) -> AppResult<()> {
        *lock(&self.0.window)? = Some(window.clone());
        *lock(&self.0.chrome)? = Some(chrome);

        let state = self.clone();
        let window_for_events = window.clone();
        window.on_window_event(move |event| match event {
            WindowEvent::Resized(_) => {
                if let Err(error) = state.sync_bounds(&window_for_events) {
                    eprintln!("altro: resize sync failed: {error}");
                }
            }
            // Последние 500 мс перед закрытием не должны теряться.
            WindowEvent::CloseRequested { .. } => {
                if let Err(error) = state.save_store() {
                    eprintln!("altro: final session save failed: {error}");
                }
            }
            _ => {}
        });

        self.sync_bounds(&window)
    }

    pub fn snapshot(&self) -> AppResult<BrowserSnapshot> {
        self.snapshot_for_tab(None, None)
    }

    pub fn snapshot_for_tab(
        &self,
        favicon_revision: Option<u64>,
        records_revision: Option<u64>,
    ) -> AppResult<BrowserSnapshot> {
        let data = lock(&self.0.data)?;
        let show_all = data.tabs.iter().any(|t| Some(&t.meta.id) == data.active_id.as_ref()
            && t.meta.url == "altro://history");
        let start = if show_all { 0 } else { data.history.len().saturating_sub(RECENT_HISTORY) };
        // Полная история и последние записи — два разных снимка одних данных.
        let revision = data.records_revision * 2 + u64::from(start != 0);
        let cached = records_revision == Some(revision);
        Ok(BrowserSnapshot {
            records_revision: revision,
            ask_download_location: data.ask_download_location,
            download_folder: data.download_folder.clone(),
            system_download_folder: data.system_download_folder.clone(),
            search_engine: data.search_engine,
            extension_names: data.extension_names.clone(),
            history_total: data.history.len(),
            sequence: self.0.sequence.fetch_add(1, Ordering::Relaxed) + 1,
            tabs: data.tabs.iter().map(|tab| tab.meta.clone()).collect(),
            active_tab_id: data.active_id.clone(),
            history: if cached { Vec::new() } else { data.history[start..].to_vec() },
            bookmarks: if cached { Vec::new() } else { data.bookmarks.clone() },
            downloads: data.downloads.clone(),
            favicon_revision: data.favicon_revision,
            favicons: if favicon_revision == Some(data.favicon_revision) {
                HashMap::new()
            } else {
                data.favicons.clone()
            },
        })
    }

    fn download_snapshot(&self) -> AppResult<DownloadSnapshot> {
        let data = lock(&self.0.data)?;
        Ok(DownloadSnapshot {
            sequence: self.0.sequence.fetch_add(1, Ordering::Relaxed) + 1,
            downloads: data.downloads.clone(),
        })
    }

    /// Подсказки для адресной строки и поиска на новой вкладке.
    /// История и закладки сводятся по URL: частота — сумма визитов,
    /// свежесть — последний визит. Приоритет отдаём началу домена.
    fn suggestion_index(data: &Data) -> Vec<(String, Suggestion)> {
        let mut merged = HashMap::with_capacity(data.history.len() + data.bookmarks.len());

        for entry in &data.history {
            if !is_web_url(&entry.url) {
                continue;
            }
            let key = suggestion_key(&entry.url);
            let candidate = merged.entry(key).or_insert_with(|| Suggestion {
                url: entry.url.clone(),
                title: entry.title.clone(),
                host: suggestion_host(&entry.url),
                visit_count: 0,
                last_visit: 0,
                bookmark: false,
            });
            candidate.visit_count = candidate.visit_count.saturating_add(entry.visit_count.max(1));
            if entry.visited_at >= candidate.last_visit {
                candidate.last_visit = entry.visited_at;
                candidate.url = entry.url.clone();
                if !entry.title.trim().is_empty() {
                    candidate.title = entry.title.clone();
                }
            }
        }

        for bookmark in &data.bookmarks {
            if !is_web_url(&bookmark.url) {
                continue;
            }
            let key = suggestion_key(&bookmark.url);
            let candidate = merged.entry(key).or_insert_with(|| Suggestion {
                url: bookmark.url.clone(),
                title: bookmark.title.clone(),
                host: suggestion_host(&bookmark.url),
                visit_count: 0,
                last_visit: 0,
                bookmark: false,
            });
            candidate.bookmark = true;
            // Закладка без визитов всё равно должна попадать в выдачу.
            candidate.visit_count = candidate.visit_count.max(1);
            if candidate.title.trim().is_empty() && !bookmark.title.trim().is_empty() {
                candidate.title = bookmark.title.clone();
            }
        }

        merged
            .into_values()
            .map(|item| (format!("{}\n{}", item.url, item.title).to_lowercase(), item))
            .collect()
    }

    pub fn suggest(&self, query: &str, limit: usize) -> AppResult<Vec<Suggestion>> {
        let needle = query.trim().to_lowercase();
        if needle.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let index = {
            let mut data = lock(&self.0.data)?;
            if data.suggestions.is_none() {
                data.suggestions = Some(Arc::new(Self::suggestion_index(&data)));
            }
            Arc::clone(data.suggestions.as_ref().unwrap())
        };
        let mut matches = index.iter()
            .filter(|(text, item)| text.contains(&needle) || item.host.contains(&needle))
            .map(|(_, item)| {
                let domain_start = item.host.starts_with(&needle)
                    || "www.".starts_with(&needle)
                    || needle.strip_prefix("www.").is_some_and(|rest| item.host.starts_with(rest));
                (domain_start, item)
            })
            .collect::<Vec<_>>();

        let rank = |(prefix_a, a): &(bool, &Suggestion), (prefix_b, b): &(bool, &Suggestion)| {
            prefix_b
                .cmp(prefix_a)
                .then_with(|| b.visit_count.cmp(&a.visit_count))
                .then_with(|| b.last_visit.cmp(&a.last_visit))
                .then_with(|| a.title.cmp(&b.title))
                .then_with(|| a.url.cmp(&b.url))
        };
        // Сортировать целиком историю ради первых шести позиций не требуется.
        if matches.len() > limit {
            matches.select_nth_unstable_by(limit, rank);
            matches.truncate(limit);
        }
        matches.sort_unstable_by(rank);
        Ok(matches.into_iter().map(|(_, item)| item.clone()).collect())
    }

    /// Восстанавливает сессию после создания окна. WebView получает только
    /// активная вкладка; остальные ждут первого выбора.
    pub fn restore_session(&self, app: AppHandle) -> AppResult<()> {
        let (empty, active) = {
            let mut data = lock(&self.0.data)?;
            if data.tabs.is_empty() {
                (true, None)
            } else {
                if data.active_id.is_none() {
                    data.active_id = data.tabs.last().map(|tab| tab.meta.id.clone());
                }
                (false, data.active_id.clone())
            }
        };

        if empty {
            self.create_tab()?;
            return Ok(());
        }

        if let Some(id) = active {
            // Битый адрес не должен ронять запуск: вкладка останется в списке,
            // а при клике браузер попробует загрузить её ещё раз.
            if let Err(error) = self.load_pending_webview(app, &id) {
                eprintln!("altro: could not restore active tab: {error}");
            }
        }
        Ok(())
    }

    pub fn create_tab(&self) -> AppResult<TabMeta> {
        self.create_tab_inner(false)
    }

    /// Приватная вкладка не попадает в сессию и не пишет историю.
    pub fn create_private_tab(&self) -> AppResult<TabMeta> {
        self.create_tab_inner(true)
    }

    fn create_tab_inner(&self, private: bool) -> AppResult<TabMeta> {
        let created = self.insert_tab(private, true)?;
        self.apply_visibility()?;
        self.schedule_save();
        Ok(created)
    }

    fn insert_tab(&self, private: bool, activate: bool) -> AppResult<TabMeta> {
        let mut data = lock(&self.0.data)?;
        data.next_id += 1;
        let id = format!("tab-{}", data.next_id);
        let mut meta = TabMeta::new_tab(id.clone());
        meta.private = private;
        if private {
            meta.title = "Приватная вкладка".into();
        }
        data.tabs.push(BrowserTab::new(meta.clone()));
        if activate { data.active_id = Some(id); }
        Ok(meta)
    }

    fn close_tab(&self, id: &str, force: bool) -> AppResult<bool> {
        let (webview, was_active) = {
            let mut data = lock(&self.0.data)?;
            let Some(index) = data.tabs.iter().position(|tab| tab.meta.id == id) else {
                return Ok(false);
            };
            if data.tabs[index].meta.pinned && !force {
                return Ok(false);
            }
            let tab = data.tabs.remove(index);
            if tab.meta.private && !data.tabs.iter().any(|other| other.meta.private) {
                data.private_zoom.clear();
            }
            let was_active = data.active_id.as_deref() == Some(id);
            if was_active {
                data.active_id = data
                    .tabs
                    .get(index)
                    .or_else(|| {
                        index
                            .checked_sub(1)
                            .and_then(|previous| data.tabs.get(previous))
                    })
                    .map(|tab| tab.meta.id.clone());
            }
            (tab.webview, was_active)
        };

        self.schedule_save();
        if let Some(webview) = webview {
            webview.close()?;
        }
        if was_active {
            self.apply_visibility()?;
        }
        Ok(true)
    }

    /// Закрытие через крестик/Ctrl+W/меню может сделать активной закреплённую
    /// вкладку, восстановленную без WebView. Грузим только её.
    pub fn close_tab_loaded(&self, app: AppHandle, id: &str, force: bool) -> AppResult<bool> {
        if !self.close_tab(id, force)? {
            return Ok(false);
        }
        let active = lock(&self.0.data)?.active_id.clone();
        if let Some(id) = active {
            self.load_pending_webview(app, &id)?;
        }
        Ok(true)
    }

    /// Порядок меняется в Rust: закреплённые всегда слева, при откреплении
    /// вкладка становится первой среди обычных.
    pub fn set_pinned(&self, id: &str, pinned: bool) -> AppResult<bool> {
        let mut data = lock(&self.0.data)?;
        let Some(index) = data.tabs.iter().position(|tab| tab.meta.id == id) else {
            return Ok(false);
        };
        if data.tabs[index].meta.pinned == pinned {
            return Ok(true);
        }
        let mut tab = data.tabs.remove(index);
        tab.meta.pinned = pinned;
        let insert_at = data.tabs.partition_point(|item| item.meta.pinned);
        data.tabs.insert(insert_at, tab);
        drop(data);
        self.schedule_save();
        Ok(true)
    }

    /// Перестановка вкладки без пересоздания WebView. Закреплённые остаются
    /// слева, обычные — справа: границу групп перетаскивание не пересекает.
    pub fn move_tab(&self, id: &str, to_index: usize) -> AppResult<bool> {
        let mut data = lock(&self.0.data)?;
        let Some(from) = data.tabs.iter().position(|tab| tab.meta.id == id) else {
            return Ok(false);
        };
        let pinned_count = data.tabs.partition_point(|tab| tab.meta.pinned);
        let pinned = data.tabs[from].meta.pinned;
        let (min, max) = if pinned {
            (0, pinned_count.saturating_sub(1))
        } else {
            (pinned_count, data.tabs.len().saturating_sub(1))
        };
        let target = to_index.clamp(min, max);
        if target == from {
            return Ok(true);
        }

        let tab = data.tabs.remove(from);
        data.tabs.insert(target, tab);
        drop(data);
        self.schedule_save();
        Ok(true)
    }

    /// Массовые закрытия не трогают закреплённые вкладки и оставляют активной
    /// ту, относительно которой считались «другие»/«справа».
    pub fn close_other_tabs(&self, id: &str) -> AppResult<bool> {
        self.close_keeping(id, false)
    }

    pub fn close_tabs_to_right(&self, id: &str) -> AppResult<bool> {
        self.close_keeping(id, true)
    }

    fn close_keeping(&self, id: &str, only_right: bool) -> AppResult<bool> {
        let mut views = Vec::new();
        {
            let mut data = lock(&self.0.data)?;
            if !data.tabs.iter().any(|tab| tab.meta.id == id) {
                return Ok(false);
            }
            let mut after_target = false;
            data.tabs.retain_mut(|tab| {
                if tab.meta.id == id {
                    after_target = true;
                    return true;
                }
                if tab.meta.pinned || (only_right && !after_target) {
                    return true;
                }
                if let Some(view) = tab.webview.take() {
                    views.push(view);
                }
                false
            });
            data.active_id = Some(id.to_owned());
            if !data.tabs.iter().any(|tab| tab.meta.private) {
                data.private_zoom.clear();
            }
        }

        // Закрываем все дочерние окна без блокировки, фокус меняем один раз.
        let mut result = Ok(());
        for view in views {
            result = result.and(view.close());
        }
        self.schedule_save();
        self.apply_visibility()?;
        result?;
        Ok(true)
    }

    pub fn select_tab(&self, id: &str) -> AppResult<bool> {
        {
            let mut data = lock(&self.0.data)?;
            if !data.tabs.iter().any(|tab| tab.meta.id == id) {
                return Ok(false);
            }
            data.active_id = Some(id.to_string());
        }
        self.apply_visibility()?;
        self.schedule_save();
        Ok(true)
    }

    pub fn navigate(&self, app: AppHandle, id: &str, input: &str) -> AppResult<()> {
        let target = normalize_with_engine(input, lock(&self.0.data)?.search_engine);

        {
            let mut data = lock(&self.0.data)?;
            let Some(tab) = data.tabs.iter_mut().find(|tab| tab.meta.id == id) else {
                return Ok(());
            };
            tab.meta.load_error = None;
        }

        match target {
            NavTarget::Internal(page) => {
                let webview = {
                    let mut data = lock(&self.0.data)?;
                    let Some(tab) = data.tabs.iter_mut().find(|tab| tab.meta.id == id) else {
                        return Ok(());
                    };
                    let title = match page {
                        "altro://history" => "История",
                        "altro://downloads" => "Загрузки",
                        "altro://settings" => "Настройки",
                        _ if tab.meta.private => "Приватная вкладка",
                        _ => "Новая вкладка",
                    };
                    tab.meta = TabMeta {
                        title: title.into(),
                        url: page.into(),
                        pinned: tab.meta.pinned,
                        private: tab.meta.private,
                        ..TabMeta::new_tab(id.to_string())
                    };
                    tab.navigation_id = None;
                    tab.suspended = false;
                    tab.hidden_since = None;
                    tab.form_probe_pending = false;
                    tab.form_probed_at = None;
                    tab.webview.take()
                };
                if let Some(webview) = webview {
                    let _ = webview.close();
                }
            }
            NavTarget::Web(raw_url) => {
                let url = Url::parse(&raw_url)
                    .map_err(|error| AppError::new(format!("invalid URL: {error}")))?;

                if !is_allowed_navigation(&url) {
                    return Ok(());
                }
                let existing = lock(&self.0.data)?.tabs.iter().find(|t| t.meta.id == id).and_then(|t| t.webview.clone());
                let result = if let Some(webview) = existing {
                    // Same-document fragment changes do not always raise a
                    // NavigationCompleted event. Let the engine report starts.
                    #[cfg(not(windows))]
                    self.mark_loading(id, true, url.as_ref())?;
                    webview.navigate(url.clone()).map_err(AppError::from)
                } else {
                    self.add_content_webview(app, id, url.clone(), None).map(|_| ())
                };
                if let Err(error) = result {
                    diagnostics::event("webview.open.failed", serde_json::json!({"tab":id,"code":diagnostics::error_code(&error.message)}));
                    return self.host_error(id, &url, "webview", "Не удалось открыть страницу. Повторите попытку.");
                }
            }
        }

        self.apply_visibility()?;
        self.schedule_save();
        Ok(())
    }

    /// Цель, переданная оболочкой Windows через зарегистрированный обработчик.
    pub fn open_shell_target(&self, app: AppHandle, url: Url) -> AppResult<()> {
        if url.scheme() != "file" {
            return self.open_in_new_tab(app, url);
        }
        // A local document is a transient content tab. Only this view may
        // navigate to this specific file; ordinary web tabs still reject file:.
        let tab = self.create_private_tab()?;
        self.add_content_webview(app, &tab.id, url.clone(), Some(url.clone()))?;
        if let Some(tab) = lock(&self.0.data)?.tabs.iter_mut().find(|t| t.meta.id == tab.id) {
            tab.meta.url = url.to_string();
        }
        self.apply_visibility()?;
        self.schedule_emit();
        Ok(())
    }

    /// Открывает адрес из `window.open` новой вкладкой.
    pub fn open_in_new_tab(&self, app: AppHandle, url: Url) -> AppResult<()> {
        let tab = self.create_tab()?;
        self.navigate(app, &tab.id, url.as_str())?;
        self.schedule_emit();
        Ok(())
    }

    fn host_error(&self, id: &str, url: &Url, rule: &str, message: &str) -> AppResult<()> {
        let view = {
            let mut data = lock(&self.0.data)?;
            let Some(tab) = data.tabs.iter_mut().find(|t| t.meta.id == id) else { return Ok(()) };
            diagnostics::event("navigation.host_error", serde_json::json!({"tab":id,"origin":diagnostics::origin(url, tab.meta.private), "code":rule}));
            tab.meta.url = url.to_string();
            tab.meta.title = title_from_url(url);
            tab.meta.load_error = Some(message.into());
            tab.meta.loading = false;
            tab.navigation_id = None;
            tab.webview.clone()
        };
        if let Some(view) = view { view.hide()?; }
        self.leave_inactive_fullscreen()?;
        self.schedule_save();
        Ok(())
    }

    pub(crate) fn open_link(&self, app: AppHandle, source: &str, url: Url, background: bool) -> AppResult<()> {
        if !is_allowed_new_window(&url) { return Ok(()); }
        let private = lock(&self.0.data)?.tabs.iter().find(|t| t.meta.id == source).map(|t| t.meta.private);
        let Some(private) = private else { return Ok(()) };
        let tab = self.insert_tab(private, !background)?;
        // Background tabs use the same lazy loading path as restored tabs. No child
        // HWND is created or raised behind a user typing in another tab.
        if let Some(entry) = lock(&self.0.data)?.tabs.iter_mut().find(|t| t.meta.id == tab.id) {
            entry.meta.url = url.to_string();
            entry.meta.title = title_from_url(&url);
        }
        if !background { self.load_pending_webview(app, &tab.id)?; }
        self.schedule_save();
        self.schedule_emit();
        Ok(())
    }

    pub fn back(&self, id: &str) -> AppResult<()> {
        let webview = lock(&self.0.data)?
            .tabs
            .iter()
            .find(|tab| tab.meta.id == id)
            .and_then(|tab| tab.webview.clone());
        if let Some(webview) = webview {
            webview_tweaks::go_back(&webview);
        }
        Ok(())
    }

    pub fn forward(&self, id: &str) -> AppResult<()> {
        let webview = lock(&self.0.data)?
            .tabs
            .iter()
            .find(|tab| tab.meta.id == id)
            .and_then(|tab| tab.webview.clone());
        if let Some(webview) = webview {
            webview_tweaks::go_forward(&webview);
        }
        Ok(())
    }

    pub fn reload(&self, id: &str) -> AppResult<()> {
        let Some((webview, url)) = lock(&self.0.data)?.tabs.iter()
            .find(|tab| tab.meta.id == id)
            .and_then(|tab| Some((tab.webview.clone()?, tab.meta.url.clone())))
        else { return Ok(()) };
        // Stopping the very first request can leave WebView2 on about:blank.
        if is_web_url(&url) && webview.url()?.as_str() == "about:blank" {
            self.navigate(webview.app_handle().clone(), id, &url)?;
        } else {
            webview.reload()?;
        }
        Ok(())
    }

    pub fn stop_loading(&self, id: &str) -> AppResult<()> {
        let view = lock(&self.0.data)?.tabs.iter()
            .find(|tab| tab.meta.id == id && tab.meta.loading)
            .and_then(|tab| tab.webview.clone());
        if let Some(view) = view {
            #[cfg(windows)]
            crate::page_controls::stop(&view, self.clone())?;
            #[cfg(not(windows))]
            {
                view.eval("window.stop()")?;
                self.mark_loading(id, false, "")?;
            }
        }
        Ok(())
    }

    /// Нативный фокус хрому: действия из вкладки должны сразу попадать
    /// в omnibox или поле палитры, а не оставаться в странице.
    pub fn focus_chrome(&self) -> AppResult<()> {
        let fullscreen = lock(&self.0.data)?.fullscreen_view.take();
        if let Some(view) = fullscreen {
            self.leave_page_fullscreen(&view)?;
        }
        if let Some(chrome) = lock(&self.0.chrome)?.clone() {
            chrome.set_focus()?;
        }
        Ok(())
    }

    pub(crate) fn active_webview(&self) -> AppResult<Option<Webview<Wry>>> {
        let data = lock(&self.0.data)?;
        Ok(data.active_id.as_ref()
            .and_then(|id| data.tabs.iter().find(|tab| &tab.meta.id == id))
            .and_then(|tab| tab.webview.clone()))
    }

    /// Возвращает нативный фокус активной вкладке после закрытия палитры.
    pub fn focus_active_tab(&self) -> AppResult<()> {
        if let Some(webview) = self.active_webview()? {
            webview.set_focus()?;
        }
        Ok(())
    }

    pub(crate) fn set_tab_sidebar(&self, visible: bool) -> AppResult<()> {
        let previous = {
            let mut data = lock(&self.0.data)?;
            let previous = data.tab_sidebar;
            data.tab_sidebar = visible;
            previous
        };
        let result = self.window().and_then(|window| self.sync_bounds(&window));
        if result.is_err() {
            lock(&self.0.data)?.tab_sidebar = previous;
            if let Ok(window) = self.window() {
                let _ = self.sync_bounds(&window);
            }
        }
        result
    }

    pub(crate) fn resize_dock(&self, id: &str, width: u32) -> AppResult<()> {
        let (view, fullscreen, sidebar) = {
            let mut data = lock(&self.0.data)?;
            if width > 0 && data.active_id.as_deref() != Some(id) {
                return Ok(());
            }
            let fullscreen = data.browser_fullscreen || data.page_is_fullscreen(id);
            let sidebar = data.tab_sidebar;
            let Some(tab) = data.tabs.iter_mut().find(|t| t.meta.id == id) else {
                return Ok(());
            };
            tab.dock_width = width;
            (tab.webview.clone(), fullscreen, sidebar)
        };
        if let Some(view) = view {
            let window = self.window()?;
            let size = window.inner_size()?.to_logical(window.scale_factor()?);
            view.set_bounds(page_bounds(size, width, fullscreen, sidebar))?;
        }
        Ok(())
    }

    pub(crate) fn page_zoom(&self, id: &str, direction: i8) -> AppResult<()> {
        let view = {
            let data = lock(&self.0.data)?;
            if data.active_id.as_deref() != Some(id) { return Ok(()); }
            data.tabs.iter().find(|t| t.meta.id == id).and_then(|t| t.webview.clone())
        };
        #[cfg(windows)]
        if let Some(view) = view { crate::page_controls::step_zoom(&view, self.clone(), direction)?; }
        Ok(())
    }

    pub(crate) fn site_zoom(&self, id: &str, site: &str, set: Option<f64>) -> AppResult<f64> {
        let mut data = lock(&self.0.data)?;
        let Some(private) = data.tabs.iter().find(|t| t.meta.id == id).map(|t| t.meta.private) else { return Ok(1.0) };
        let map = if private { &mut data.private_zoom } else { &mut data.zoom };
        if let Some(value) = set {
            let value = value.clamp(0.5, 5.0);
            if value == 1.0 { map.remove(site); } else { map.insert(site.to_owned(), value); }
            drop(data);
            if !private { self.schedule_save(); }
            return Ok(value);
        }
        Ok(map.get(site).copied().unwrap_or(1.0).clamp(0.5, 5.0))
    }

    /// Меняем порядок WebView для меню и панелей, оставляя состояние вкладок прежним.
    pub fn set_overlay(&self, active: bool) -> AppResult<()> {
        if let Some(chrome) = lock(&self.0.chrome)?.clone() {
            webview_tweaks::set_webview_zorder(&chrome, active);
        }
        Ok(())
    }

    pub fn clear_history(&self) -> AppResult<()> {
        let mut data = lock(&self.0.data)?;
        data.history.clear();
        data.records_changed();
        drop(data);
        self.save_store()
    }

    pub fn remove_history_entry(&self, id: &str) -> AppResult<()> {
        let mut data = lock(&self.0.data)?;
        data.history.retain(|entry| entry.id != id);
        data.records_changed();
        drop(data);
        self.save_store()
    }

    pub fn clear_downloads(&self) -> AppResult<()> {
        {
            let mut data = lock(&self.0.data)?;
            data.downloads.clear();
            data.download_samples.clear();
        }
        self.save_store()
    }

    pub fn remove_download(&self, id: &str) -> AppResult<()> {
        let mut data = lock(&self.0.data)?;
        data.downloads.retain(|download| download.id != id);
        data.download_samples.remove(id);
        drop(data);
        self.save_store()
    }

    /// Путь берём только по известному id из собственного store — из UI приходит id, не путь.
    pub fn completed_download_path(&self, id: &str) -> AppResult<PathBuf> {
        let data = lock(&self.0.data)?;
        let item = data
            .downloads
            .iter()
            .find(|item| item.id == id && item.state == "completed")
            .ok_or_else(|| AppError::new("download is not completed"))?;
        let raw = item
            .path
            .as_ref()
            .ok_or_else(|| AppError::new("download path is unknown"))?;
        let path = PathBuf::from(raw.as_str());
        if !path.is_file() {
            return Err(AppError::new("download file is missing"));
        }
        Ok(path)
    }

    pub fn active_download_paths(&self) -> AppResult<Vec<String>> {
        Ok(lock(&self.0.data)?
            .downloads
            .iter()
            .filter(|item| item.controllable())
            .filter_map(|item| item.path.clone())
            .filter(|path| !path.is_empty())
            .collect())
    }

    /// Путь операции для Pause/Resume/Cancel. Состояние проверяем по id,
    /// чтобы с фронтенда нельзя было управлять произвольным файлом.
    pub fn active_download_path(&self, id: &str) -> AppResult<String> {
        let data = lock(&self.0.data)?;
        let item = data
            .downloads
            .iter()
            .find(|item| item.id == id && item.controllable())
            .ok_or_else(|| AppError::new("download is not active"))?;
        item.path
            .clone()
            .filter(|path| !path.is_empty())
            .ok_or_else(|| AppError::new("download path is unknown"))
    }

    /// Пауза и продолжение меняют только управляемое состояние.
    /// Реальный COM-вызов делает `webview_tweaks` на главном потоке.
    pub fn set_download_paused(&self, id: &str, paused: bool) -> AppResult<()> {
        let mut data = lock(&self.0.data)?;
        let Some(index) = data.downloads.iter().position(|item| item.id == id) else {
            return Ok(());
        };
        let changed = {
            let item = &mut data.downloads[index];
            if paused && item.state == "active" {
                item.state = "paused".into();
                item.can_resume = true;
                item.speed = None;
                true
            } else if !paused
                && (item.state == "paused" || (item.state == "failed" && item.can_resume))
            {
                item.state = "active".into();
                item.failure_reason = None;
                item.can_resume = false;
                item.speed = None;
                item.finished_at = None;
                true
            } else {
                false
            }
        };
        if changed {
            data.download_samples.remove(id);
        }
        drop(data);
        if changed {
            if !paused {
                self.schedule_download_poll();
            }
            self.save_store()?;
        }
        Ok(())
    }

    /// Продолжение не удалось: возвращаем прерванное состояние.
    pub fn mark_download_resume_failed(&self, id: &str) -> AppResult<()> {
        {
            let mut data = lock(&self.0.data)?;
            let Some(item) = data.downloads.iter_mut().find(|item| item.id == id) else {
                return Ok(());
            };
            if item.state == "active" {
                item.state = "failed".into();
                item.can_resume = true;
                item.speed = None;
                item.finished_at = Some(unix_seconds());
            }
            data.download_samples.remove(id);
        }
        self.save_store()
    }

    /// Отмена завершает запись, но не убирает её из списка.
    pub fn mark_download_cancelled(&self, id: &str) -> AppResult<()> {
        let mut data = lock(&self.0.data)?;
        let Some(index) = data.downloads.iter().position(|item| item.id == id) else {
            return Ok(());
        };
        if matches!(
            data.downloads[index].state.as_str(),
            "completed" | "cancelled"
        ) {
            return Ok(());
        }
        {
            let item = &mut data.downloads[index];
            item.state = "cancelled".into();
            item.finished_at = Some(unix_seconds());
            item.speed = None;
            item.can_resume = false;
        }
        data.download_samples.remove(id);
        drop(data);
        self.save_store()
    }

    /// Файл удалён с устройства: запись остаётся, но путь больше неактуален.
    pub fn mark_download_deleted(&self, id: &str) -> AppResult<()> {
        let mut data = lock(&self.0.data)?;
        let Some(index) = data.downloads.iter().position(|item| item.id == id) else {
            return Ok(());
        };
        {
            let item = &mut data.downloads[index];
            item.deleted = true;
            item.path = None;
            item.speed = None;
            item.can_resume = false;
        }
        data.download_samples.remove(id);
        drop(data);
        self.save_store()
    }

    /// Возвращает `true`, если закладка была добавлена, `false` — удалена.
    pub fn toggle_bookmark(&self, id: &str) -> AppResult<bool> {
        let (title, url, favicon) = {
            let data = lock(&self.0.data)?;
            let Some(tab) = data.tabs.iter().find(|tab| tab.meta.id == id) else {
                return Ok(false);
            };
            if !is_web_url(&tab.meta.url) {
                return Ok(false);
            }
            (
                tab.meta.title.clone(),
                tab.meta.url.clone(),
                // Если WebView2 ещё не прислал иконку, берём её из общего кэша.
                tab.meta.favicon.clone().or_else(|| {
                    favicon_domain(&tab.meta.url).and_then(|key| data.favicons.get(&key).cloned())
                }),
            )
        };

        let added = {
            let mut data = lock(&self.0.data)?;
            data.records_changed();
            if let Some(index) = data
                .bookmarks
                .iter()
                .position(|bookmark| bookmark.url == url)
            {
                data.bookmarks.remove(index);
                false
            } else {
                data.next_record_id += 1;
                let bookmark_id = format!("b-{}", data.next_record_id);
                let (favicon_width, favicon_height) = favicon
                    .as_deref()
                    .and_then(icon_fetch::data_url_dimensions)
                    .unwrap_or((None, None));
                data.bookmarks.push(Bookmark {
                    folder: vec![],
                    id: bookmark_id,
                    title,
                    url,
                    favicon,
                    favicon_width,
                    favicon_height,
                });
                true
            }
        };
        self.save_store()?;
        Ok(added)
    }

    /// Добавляет или редактирует закладку, возвращая итоговый адрес.
    pub fn save_bookmark(&self, id: Option<&str>, title: &str, url: &str) -> AppResult<String> {
        let url = normalize_bookmark_url(url)?;
        let title = title.trim();

        {
            let mut data = lock(&self.0.data)?;
            data.records_changed();
            if let Some(id) = id {
                let index = data
                    .bookmarks
                    .iter()
                    .position(|bookmark| bookmark.id == id)
                    .ok_or_else(|| AppError::new("Закладка не найдена"))?;
                if data
                    .bookmarks
                    .iter()
                    .enumerate()
                    .any(|(other, bookmark)| other != index && bookmark.url == url
                        && bookmark.folder == data.bookmarks[index].folder)
                {
                    return Err(AppError::new("Такая закладка уже есть"));
                }
                let url_changed = data.bookmarks[index].url != url;
                let cached = favicon_domain(&url).and_then(|key| data.favicons.get(&key).cloned());
                let (cached_width, cached_height) = cached
                    .as_deref()
                    .and_then(icon_fetch::data_url_dimensions)
                    .unwrap_or((None, None));
                let bookmark = &mut data.bookmarks[index];
                bookmark.title = if title.is_empty() {
                    host_of_url(&url)
                } else {
                    title.to_string()
                };
                // При смене адреса старая иконка уже не имеет отношения к сайту.
                if url_changed {
                    bookmark.url = url.clone();
                    bookmark.favicon = cached;
                    bookmark.favicon_width = cached_width;
                    bookmark.favicon_height = cached_height;
                }
            } else {
                if data.bookmarks.iter().any(|bookmark| bookmark.url == url) {
                    return Err(AppError::new("Такая закладка уже есть"));
                }
                let cached = favicon_domain(&url).and_then(|key| data.favicons.get(&key).cloned());
                let favicon = data
                    .active_id
                    .as_deref()
                    .and_then(|active| data.tabs.iter().find(|tab| tab.meta.id == active))
                    .filter(|tab| tab.meta.url == url)
                    .and_then(|tab| tab.meta.favicon.clone())
                    .or(cached);
                let (favicon_width, favicon_height) = favicon
                    .as_deref()
                    .and_then(icon_fetch::data_url_dimensions)
                    .unwrap_or((None, None));
                data.next_record_id += 1;
                let bookmark_id = format!("b-{}", data.next_record_id);
                data.bookmarks.push(Bookmark {
                    folder: vec![],
                    id: bookmark_id,
                    title: if title.is_empty() {
                        host_of_url(&url)
                    } else {
                        title.to_string()
                    },
                    url: url.clone(),
                    favicon,
                    favicon_width,
                    favicon_height,
                });
            }
        }
        self.save_store()?;
        Ok(url)
    }

    pub fn download_folder(&self) -> Option<String> {
        self.0.data.lock().ok()?.download_folder.clone()
    }

    pub fn set_download_folder(&self, folder: Option<String>) -> AppResult<()> {
        if folder.as_ref().is_some_and(|path| !Path::new(path).is_absolute() || !Path::new(path).is_dir()) {
            return Err(AppError::new("Папка загрузок недоступна"));
        }
        lock(&self.0.data)?.download_folder = folder;
        self.save_store()
    }

    pub fn ask_download_location(&self) -> bool {
        self.0.data.lock().map(|data| data.ask_download_location).unwrap_or(false)
    }

    pub fn set_ask_download_location(&self, enabled: bool) -> AppResult<()> {
        lock(&self.0.data)?.ask_download_location = enabled;
        self.save_store()
    }

    pub fn set_search_engine(&self, engine: SearchEngine) -> AppResult<()> {
        lock(&self.0.data)?.search_engine = engine;
        self.save_store()
    }

    pub fn clear_extension_names(&self) -> AppResult<()> {
        lock(&self.0.data)?.extension_names.clear();
        self.save_store()
    }

    pub fn remove_bookmark(&self, id: &str) -> AppResult<()> {
        {
            let mut data = lock(&self.0.data)?;
            let Some(index) = data.bookmarks.iter().position(|bookmark| bookmark.id == id) else {
                return Ok(());
            };
            data.bookmarks.remove(index);
            data.records_changed();
        }
        self.save_store()
    }

    /// Хуже уже сохранённой иконки быть не должно: неудачная загрузка
    /// просто ничего не меняет.
    pub(crate) fn apply_bookmark_icon(&self, url: &str, icon: &FetchedIcon) -> AppResult<bool> {
        let changed = {
            let mut data = lock(&self.0.data)?;
            let Some(bookmark) = data.bookmarks.iter_mut().find(|item| item.url == url) else {
                return Ok(false);
            };
            if bookmark.favicon.is_some() && icon.quality <= bookmark_quality(bookmark) {
                false
            } else {
                bookmark.favicon = Some(icon.data_url.clone());
                bookmark.favicon_width = icon.width;
                bookmark.favicon_height = icon.height;
                data.records_revision += 1;
                true
            }
        };
        if changed {
            self.schedule_save();
        }
        Ok(changed)
    }

    /// Обновляем маленькие иконки при следующем посещении сайта.
    pub fn maybe_refresh_bookmark_icon(&self, url: &str) {
        // Дальше работаем с адресом самой закладки, а не адресом после редиректа.
        let target = match lock(&self.0.data) {
            Ok(data) => data
                .bookmarks
                .iter()
                .find(|bookmark| {
                    same_bookmark_page(&bookmark.url, url) && bookmark_quality(bookmark) < 64
                })
                .map(|bookmark| bookmark.url.clone()),
            Err(_) => return,
        };
        let Some(url) = target else {
            return;
        };
        // Иконка для этого адреса уже грузится: второй поток не нужен.
        if icon_fetch::is_fetching(&url) {
            return;
        }

        let state = self.clone();
        // Фоновая иконка необязательна: закладка уже сохранена.
        let _ = std::thread::Builder::new()
            .name("altro-icon".into())
            .spawn(move || {
                if let Some(icon) = icon_fetch::best_icon(&url) {
                    if state.apply_bookmark_icon(&url, &icon).unwrap_or(false) {
                        state.schedule_emit();
                    }
                }
            });
    }

    pub(crate) fn schedule_emit(&self) {
        self.schedule_update(Update::Browser);
    }

    fn schedule_update(&self, kind: Update) {
        if let Ok(mut pending) = self.0.pending.lock() {
            let first = pending.update.is_none();
            pending.queue(kind);
            if first {
                self.0.wake_worker.notify_one();
            }
        }
    }

    /// Восстановленная закреплённая вкладка ждёт первого выбора: WebView
    /// создаём только тогда, когда пользователь реально открыл её.
    fn pending_webview_url(&self, id: &str) -> AppResult<Option<String>> {
        let data = lock(&self.0.data)?;
        let Some(tab) = data.tabs.iter().find(|tab| tab.meta.id == id) else {
            return Ok(None);
        };
        if tab.webview.is_none() && tab.meta.load_error.is_none() && is_web_url(&tab.meta.url) {
            Ok(Some(tab.meta.url.clone()))
        } else {
            Ok(None)
        }
    }

    fn add_content_webview(
        &self, app: AppHandle, id: &str, target_url: Url, document: Option<Url>,
    ) -> AppResult<bool> {
        let private = {
            let data = lock(&self.0.data)?;
            let Some(tab) = data.tabs.iter().find(|t| t.meta.id == id) else { return Ok(false) };
            if tab.webview.is_some() {
                return Ok(false);
            }
            tab.meta.private
        };
        let blank = Url::parse("about:blank").expect("valid blank URL");
        #[cfg(windows)]
        if !private {
            // Среда WebView2 остаётся на UI-потоке. Между потоками идёт только результат.
            let chrome = lock(&self.0.chrome)?.clone()
                .ok_or_else(|| AppError::new("chrome is not attached"))?;
            let state = self.clone();
            let id = id.to_owned();
            let (tx, rx) = std::sync::mpsc::channel();
            chrome.with_webview(move |platform| {
                let builder = state.webview_builder(&id, &blank, document, false)
                    .with_environment(platform.environment());
                let _ = tx.send(state.attach_content(app, &id, target_url, builder, false));
            })?;
            return rx.recv().map_err(|_| AppError::new("chrome closed during tab creation"))?;
        }
        let builder = self.webview_builder(id, &blank, document, private);
        self.attach_content(app, id, target_url, builder, private)
    }

    #[cfg(windows)]
    pub(crate) fn new_popup(&self, app: AppHandle, source: &str, url: &Url, env: webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Environment) -> AppResult<Option<Webview>> {
        if url.as_str() != "about:blank" && !is_allowed_new_window(url) { return Ok(None); }
        let private = lock(&self.0.data)?.tabs.iter().find(|t| t.meta.id == source).map(|t| t.meta.private);
        let Some(private) = private else { return Ok(None) };
        let tab = self.insert_tab(private, true)?;
        let blank = Url::parse("about:blank").expect("valid blank URL");
        let builder = self.webview_builder(&tab.id, &blank, None, private).with_environment(env);
        let result = self.attach_content(app.clone(), &tab.id, blank, builder, private);
        if let Err(error) = result {
            self.host_error(&tab.id, url, "popup.create", "Не удалось открыть окно сайта.")?;
            app.emit_to("chrome", UPDATE_EVENT, self.snapshot()?)?;
            return Err(error);
        }
        self.mark_loading(&tab.id, url.as_str() != "about:blank", url.as_str())?;
        self.apply_visibility()?;
        self.schedule_emit();
        self.schedule_save();
        Ok(lock(&self.0.data)?.tabs.iter().find(|t| t.meta.id == tab.id).and_then(|t| t.webview.clone()))
    }

    fn attach_content(&self, app: AppHandle, id: &str, target_url: Url, builder: WebviewBuilder<Wry>, private: bool) -> AppResult<bool> {
        let window = self.window()?;
        let size: LogicalSize<f64> = window.inner_size()?.to_logical(window.scale_factor()?);
        let bounds = {
            let data = lock(&self.0.data)?;
            page_bounds(size, 0, data.browser_fullscreen, data.tab_sidebar)
        };
        let webview = window.add_child(builder, bounds.position, bounds.size)?;
        webview_tweaks::track_fullscreen(&webview, self.clone());
        webview_tweaks::disable_browser_accelerators(&webview);
        webview_tweaks::configure_context_menus(&webview, Some((self.clone(), app.clone())));
        webview_tweaks::track_accelerators(&webview, app.clone(), self.clone());
        webview_tweaks::track_navigation(&webview, self.clone(), app, id.to_string(), private);
        webview_tweaks::track_download_progress(&webview, self.clone(), private);
        webview_tweaks::track_favicon(&webview, self.clone(), id.to_string());
        // Set the flag before navigating. A fast completion must not be
        // overwritten when the WebView is attached below.
        if target_url.as_str() != "about:blank" {
            self.mark_loading(id, true, target_url.as_str())?;
            if let Err(error) = webview.navigate(target_url) {
                let _ = webview.close();
                return Err(error.into());
            }
        }

        let mut data = lock(&self.0.data)?;
        if let Some(tab) = data.tabs.iter_mut().find(|tab| tab.meta.id == id) {
            tab.webview = Some(webview);
            tab.suspended = false;
            tab.form_probe_pending = false;
            tab.form_probed_at = None;
            // Первое скрытие нового окна выполнит apply_visibility.
            tab.hidden_since = None;
            return Ok(true);
        }
        drop(data);
        // The tab may have been closed while WebView2 was being created.
        // Do not leave an orphan child WebView in the window.
        let _ = webview.close();
        Ok(false)
    }

    /// Выбор восстановленной вкладки должен сразу показать её WebView.
    pub fn select_tab_loaded(&self, app: AppHandle, id: &str) -> AppResult<bool> {
        if !self.select_tab(id)? {
            return Ok(false);
        }
        self.load_pending_webview(app, id)?;
        Ok(true)
    }

    /// Создаёт WebView только для запрошенной вкладки, если она ещё не загружена.
    pub fn load_pending_webview(&self, app: AppHandle, id: &str) -> AppResult<()> {
        if let Some(url) = self.pending_webview_url(id)? {
            self.navigate(app, id, &url)?;
        }
        Ok(())
    }

    fn webview_builder(&self, id: &str, url: &Url, document: Option<Url>, private: bool) -> WebviewBuilder<Wry> {
        let download_state = self.clone();
        let download_tab = id.to_string();

        let title_state = self.clone();
        let title_id = id.to_string();

        let builder = WebviewBuilder::new(id.to_string(), WebviewUrl::External(url.clone()));
        #[cfg(not(windows))]
        let builder = {
            use tauri::webview::PageLoadEvent;
            let load_state = self.clone();
            let load_id = id.to_string();
            let state = self.clone();
            let source = id.to_owned();
            builder.on_new_window(move |url, _| {
                if let Ok(window) = state.window() {
                    let _ = state.open_link(window.app_handle().clone(), &source, url, false);
                }
                tauri::webview::NewWindowResponse::Deny
            }).on_page_load(move |_, payload| {
                let started = matches!(payload.event(), PageLoadEvent::Started);
                let _ = load_state.mark_loading(&load_id, started, payload.url().as_str());
                load_state.schedule_emit();
            })
        };
        #[cfg(windows)]
        let builder = builder.initialization_script_for_all_frames(include_str!("../middle_click.js"));
        #[cfg(windows)]
        let builder = if private { builder } else {
            builder.initialization_script(include_str!("../password_forms.js"))
        };
        builder.zoom_hotkeys_enabled(true).incognito(private)
            .on_navigation(move |next| {
                if let Some(file) = &document {
                    let mut next = next.clone();
                    next.set_fragment(None);
                    if next == *file { return true; }
                }
                is_allowed_navigation(next)
            })
            .focused(false)
            .on_document_title_changed(move |_webview, title| {
                let _ = title_state.set_title(&title_id, &title);
            })
            .on_download(move |_webview, event| {
                match event {
                    DownloadEvent::Requested { url, destination } => {
                        // The native handler registers the final destination after the dialog.
                        #[cfg(windows)]
                        if download_state.ask_download_location() || download_state.download_folder().is_some() { return true; }
                        let _ = download_state.start_download(
                            &download_tab,
                            url.as_str(),
                            destination.as_path(),
                        );
                    }
                    // На Windows финал приходит из StateChanged конкретной
                    // DownloadOperation: wry теряет путь при ошибке.
                    #[cfg(not(windows))]
                    DownloadEvent::Finished { url, path, success } => {
                        let _ = download_state.finish_download(
                            url.as_str(),
                            path.as_deref(),
                            success,
                        );
                    }
                    #[cfg(windows)]
                    DownloadEvent::Finished { .. } => (),
                    _ => (),
                }
                // true — разрешить загрузку, false отменил бы её.
                true
            })
    }

    fn mark_loading(&self, id: &str, loading: bool, url: &str) -> AppResult<()> {
        let mut data = lock(&self.0.data)?;
        // При новой загрузке показываем иконку домена из кэша, пока WebView2
        // не пришлёт свежую. Это убирает мигание пустого места во вкладке.
        let cached = if loading {
            favicon_domain(url).and_then(|key| data.favicons.get(&key).cloned())
        } else {
            None
        };
        if let Some(tab) = data.tabs.iter_mut().find(|tab| tab.meta.id == id) {
            if tab.meta.load_error.is_some() { return Ok(()); }
            tab.navigation_id = None;
            tab.meta.loading = loading;
            // Закреплённая иконка хранится в store: временный сброс во время
            // загрузки не должен стирать последнюю сохранённую иконку.
            if loading && !tab.meta.pinned && favicon_domain(&tab.meta.url) != favicon_domain(url) {
                tab.meta.favicon = cached;
            }
            if url.starts_with("http://") || url.starts_with("https://") {
                tab.meta.url = url.to_string();
            }
        }
        Ok(())
    }

    #[cfg(windows)]
    pub(crate) fn navigation_started(&self, id: &str, navigation: u64) -> AppResult<()> {
        let mut data = lock(&self.0.data)?;
        let Some(tab) = data.tabs.iter_mut().find(|tab| tab.meta.id == id) else { return Ok(()) };
        if tab.meta.load_error.is_some() || (tab.webview.is_none() && tab.meta.url.starts_with("altro://")) {
            return Ok(());
        }
        tab.navigation_id = Some(navigation);
        tab.meta.loading = true;
        drop(data);
        self.schedule_emit();
        Ok(())
    }

    #[cfg(windows)]
    pub(crate) fn navigation_finished(&self, id: &str, navigation: Option<u64>, source: &str) -> AppResult<()> {
        let mut data = lock(&self.0.data)?;
        let cached = favicon_domain(source).and_then(|key| data.favicons.get(&key).cloned());
        let Some(tab) = data.tabs.iter_mut().find(|tab| tab.meta.id == id) else { return Ok(()) };
        if !tab.meta.loading || (navigation.is_some() && tab.navigation_id != navigation) {
            return Ok(());
        }
        tab.navigation_id = None;
        tab.meta.loading = false;
        // When the user stops a pending request, the old document can still
        // be on screen. Restore its address without recording another visit.
        if is_web_url(source) && tab.meta.url != source {
            if !tab.meta.pinned && favicon_domain(&tab.meta.url) != favicon_domain(source) {
                tab.meta.favicon = cached;
            }
            tab.meta.url = source.to_string();
        }
        drop(data);
        self.schedule_emit();
        self.schedule_save();
        Ok(())
    }

    /// Регистрирует загрузку, запрошенную страницей. путь берём из WebView2 —
    /// он уже содержит место по умолчанию (обычно папка «Загрузки»).
    pub(crate) fn start_download(
        &self,
        tab_id: &str,
        url: &str,
        destination: &Path,
    ) -> AppResult<()> {
        let file_name = file_name_for(url, destination);
        {
            let mut data = lock(&self.0.data)?;
            data.next_download_id += 1;
            let id = format!("d-{}", data.next_download_id);
            let path = destination.to_string_lossy().into_owned();
            data.downloads.push(DownloadEntry {
                id,
                tab_id: Some(tab_id.to_string()),
                file_name,
                url: url.to_string(),
                path: Some(path),
                state: "active".into(),
                received_bytes: 0,
                total_bytes: None,
                progress: None,
                speed: None,
                can_resume: false,
                failure_reason: None,
                deleted: false,
                started_at: unix_seconds(),
                finished_at: None,
            });
        }

        self.schedule_download_poll();
        self.schedule_update(Update::Downloads);
        self.schedule_save();
        Ok(())
    }

    /// id активной записи, которую движок может взять на себя вместо WebView2.
    /// Вызывается из обработчика `DownloadStarting` уже после `on_download` (wry),
    /// поэтому запись к этому моменту создана.
    #[cfg(windows)]
    pub fn download_for_engine(&self, path: &str, url: &str) -> Option<String> {
        let data = self.0.data.lock().ok()?;
        // OPERATIONS хранит только последнюю операцию для пути. Сначала ищем
        // её, затем проверяем URL и состояние, не возвращаясь к старым записям.
        data.downloads.iter().rev()
            .find(|item| item.path.as_deref() == Some(path))
            .filter(|item| item.state == "active" && item.url == url)
            .map(|item| item.id.clone())
    }

    /// Исходная операция продолжает работу, пока не готовы клиент и временный файл.
    #[cfg(windows)]
    pub fn start_engine_download(
        &self,
        id: &str,
        prepared: crate::download_engine::Prepared,
        take_over: impl FnOnce() -> bool,
    ) -> bool {
        use crate::download_engine::{self, Hooks};

        let started_state = self.clone();
        let started_id = id.to_string();
        let progress_state = self.clone();
        let progress_id = id.to_string();
        let finished_state = self.clone();
        let finished_id = id.to_string();
        let hooks = Hooks {
            started: Box::new(move |path, total| {
                let _ = started_state.engine_download_started(&started_id, path, total);
            }),
            progress: Box::new(move |received, total| {
                let _ = progress_state.engine_download_progress(&progress_id, received, total);
            }),
            finished: Box::new(move |finished| {
                let _ = finished_state.engine_download_finished(&finished_id, &finished);
            }),
        };
        download_engine::start_prepared(prepared, hooks, take_over)
    }

    #[cfg(windows)]
    fn engine_download_started(&self, id: &str, path: &Path, total: Option<u64>) -> AppResult<()> {
        {
            let mut data = lock(&self.0.data)?;
            let Some(item) = data.downloads.iter_mut().find(|item| item.id == id) else {
                return Ok(());
            };
            item.path = Some(path.to_string_lossy().into_owned());
            if let Some(name) = path.file_name().and_then(|value| value.to_str()) {
                if !name.is_empty() {
                    item.file_name = name.to_string();
                }
            }
            item.total_bytes = total;
            item.received_bytes = 0;
            item.progress = Some(0.0);
            item.speed = None;
            if item.state == "active" {
                item.can_resume = true;
            }
            data.download_samples.remove(id);
        }
        self.schedule_update(Update::Downloads);
        self.schedule_save();
        Ok(())
    }

    #[cfg(windows)]
    fn engine_download_progress(&self, id: &str, received: u64, total: Option<u64>) -> AppResult<()> {
        let mut data = lock(&self.0.data)?;
        let Some(index) = data.downloads.iter().position(|item| item.id == id) else {
            return Ok(());
        };
        if !matches!(data.downloads[index].state.as_str(), "active" | "paused") {
            return Ok(());
        }
        let paused = data.downloads[index].state == "paused";
        let speed = if paused { 0 } else { Self::record_download_speed(&mut data, id, received) };
        let item = &mut data.downloads[index];
        item.received_bytes = received;
        if total.is_some() {
            item.total_bytes = total;
        }
        item.progress = item.total_bytes.map(|value| {
            if value == 0 {
                100.0
            } else {
                (received as f64 / value as f64 * 100.).clamp(0., 100.) as f32
            }
        });
        item.speed = if paused { None } else { (speed > 0).then_some(speed) };
        drop(data);
        self.schedule_update(Update::Downloads);
        Ok(())
    }

    #[cfg(windows)]
    fn engine_download_finished(
        &self,
        id: &str,
        finished: &crate::download_engine::Finished,
    ) -> AppResult<()> {
        use crate::download_engine::Finished;

        let mut save = false;
        {
            let mut data = lock(&self.0.data)?;
            let Some(index) = data.downloads.iter().position(|item| item.id == id) else {
                return Ok(());
            };
            match finished {
                Finished::Completed { path, size } => {
                    // Completed возможен только после атомарной публикации.
                    // Если Cancel пришёл позже, файл уже сохранён.
                    data.download_samples.remove(id);
                    let item = &mut data.downloads[index];
                    item.state = "completed".into();
                    item.can_resume = false;
                    item.speed = None;
                    item.failure_reason = None;
                    item.deleted = false;
                    item.received_bytes = *size;
                    item.total_bytes = Some(*size);
                    item.progress = Some(100.0);
                    item.finished_at = Some(unix_seconds());
                    item.path = Some(path.to_string_lossy().into_owned());
                    if let Some(name) = path.file_name().and_then(|value| value.to_str()) {
                        if !name.is_empty() {
                            item.file_name = name.to_string();
                        }
                    }
                    save = true;
                }
                Finished::Failed { reason, can_resume } => {
                    if data.downloads[index].state == "active" {
                        data.download_samples.remove(id);
                        let item = &mut data.downloads[index];
                        item.state = "failed".into();
                        item.failure_reason = reason.map(str::to_owned);
                        item.can_resume = *can_resume;
                        item.speed = None;
                        item.finished_at = Some(unix_seconds());
                        save = true;
                    }
                }
                Finished::Paused { received } => {
                    if data.downloads[index].state == "paused" {
                        let item = &mut data.downloads[index];
                        item.received_bytes = *received;
                        item.can_resume = true;
                        item.speed = None;
                        item.progress = item.total_bytes.map(|value| {
                            if value == 0 {
                                100.0
                            } else {
                                (*received as f64 / value as f64 * 100.).clamp(0., 100.) as f32
                            }
                        });
                        self.schedule_save();
                    }
                }
                Finished::Cancelled => {}
            }
        }
        self.schedule_update(Update::Downloads);
        if save {
            self.save_store()?;
        }
        Ok(())
    }

    /// Ищет загрузку по пути из WebView2. URL может повторяться, поэтому
    /// он используется только как запасной ключ, когда активна одна загрузка.
    fn download_index(data: &Data, path: &str, url: &str) -> Option<usize> {
        if !path.is_empty() {
            if let Some(index) = data
                .downloads
                .iter()
                .rposition(|item| item.state == "active" && item.path.as_deref() == Some(path))
            {
                return Some(index);
            }
            let wanted = Path::new(path).file_name();
            if let Some(index) = data.downloads.iter().rposition(|item| {
                item.state == "active"
                    && item.url == url
                    && item
                        .path
                        .as_deref()
                        .and_then(|value| Path::new(value).file_name())
                        == wanted
            }) {
                return Some(index);
            }
        }

        let mut matches = data
            .downloads
            .iter()
            .enumerate()
            .filter(|(_, item)| item.state == "active" && item.url == url)
            .map(|(index, _)| index);
        let first = matches.next()?;
        matches.next().is_none().then_some(first)
    }

    /// Точный прогресс из WebView2: `BytesReceived` и `TotalBytesToReceive`.
    pub fn update_download_progress(
        &self,
        path: &str,
        url: &str,
        received: u64,
        total: i64,
    ) -> AppResult<()> {
        if self.apply_download_progress(path, url, received, total)? {
            // Не пишем store на каждое событие байтов: финальное состояние сохраняет finish_download.
            self.schedule_update(Update::Downloads);
        }
        Ok(())
    }

    fn apply_download_progress(
        &self,
        path: &str,
        url: &str,
        received: u64,
        total: i64,
    ) -> AppResult<bool> {
        let total = (total > 0).then_some(total as u64);
        let mut data = lock(&self.0.data)?;
        let Some(index) = Self::download_index(&data, path, url) else {
            return Ok(false);
        };
        let id = data.downloads[index].id.clone();
        let speed = Self::record_download_speed(&mut data, &id, received);
        let item = &mut data.downloads[index];
        item.received_bytes = received;
        item.total_bytes = total;
        item.progress = total.map(|value| (received as f64 / value as f64 * 100.).min(100.) as f32);
        item.speed = (speed > 0).then_some(speed);
        Ok(true)
    }

    /// Скорость считаем по дельте байтов между событиями и слегка сглаживаем,
    /// чтобы число не скакало на каждом пакете.
    fn record_download_speed(data: &mut Data, id: &str, received: u64) -> u64 {
        let now = Instant::now();
        let Some(sample) = data.download_samples.get_mut(id) else {
            data.download_samples.insert(
                id.to_owned(),
                DownloadSample { bytes: received, at: now, speed: 0 },
            );
            return 0;
        };
        if received < sample.bytes {
            *sample = DownloadSample { bytes: received, at: now, speed: 0 };
            return 0;
        }
        let seconds = now.saturating_duration_since(sample.at).as_secs_f64();
        // Обновляем время и счётчик вместе, иначе частые события теряют часть байтов.
        if seconds >= 0.2 {
            let delta = received.saturating_sub(sample.bytes);
            let instant = (delta as f64 / seconds).round() as u64;
            sample.speed = if sample.speed == 0 {
                instant
            } else {
                (sample.speed.saturating_mul(2).saturating_add(instant)) / 3
            };
            sample.at = now;
            sample.bytes = received;
        }
        sample.speed
    }

    /// Запасной вариант: читаем размер уже пишущегося файла, если WebView2
    /// не сообщил общий объём (например, сервер не прислал Content-Length).
    fn schedule_download_poll(&self) {
        if let Ok(mut pending) = self.0.pending.lock() {
            if pending.poll_at.is_none() {
                pending.poll_at = Some(Instant::now() + Duration::from_millis(250));
                self.0.wake_worker.notify_one();
            }
        }
    }

    fn poll_download_bytes(&self) {
        let unknown = |item: &DownloadEntry| item.state == "active" && item.total_bytes.is_none();
        let paths = {
            let Ok(data) = self.0.data.lock() else { return };
            data.downloads.iter().filter(|item| unknown(item))
                .filter_map(|item| Some((item.id.clone(), item.path.clone()?)))
                .collect::<Vec<_>>()
        };
        if paths.is_empty() {
            return;
        }
        for (id, path) in paths {
            let Ok(info) = fs::metadata(path) else { continue };
            let bytes = info.len();
            let Ok(mut data) = self.0.data.lock() else { return };
            let Some(index) = data.downloads.iter().rposition(|item| {
                item.id == id && unknown(item) && item.received_bytes < bytes
            }) else { continue };
            let speed = Self::record_download_speed(&mut data, &id, bytes);
            let item = &mut data.downloads[index];
            item.received_bytes = bytes;
            item.speed = (speed > 0).then_some(speed);
            drop(data);
            self.schedule_update(Update::Downloads);
        }
        self.schedule_download_poll();
    }

    #[cfg(not(windows))]
    fn finish_download(
        &self,
        url: &str,
        path: Option<&Path>,
        success: bool,
    ) -> AppResult<()> {
        let path_buf = path.map(|value| value.to_path_buf());
        let path = path
            .map(|value| value.to_string_lossy().into_owned())
            .unwrap_or_default();
        if self.apply_finish_download(url, &path, path_buf.as_deref(), success)? {
            self.schedule_update(Update::Downloads);
            self.save_store()?;
        }
        Ok(())
    }

    /// Финал конкретной операции WebView2: wry при неудаче отдаёт `path=None`,
    /// поэтому путь и успех берём из самой `DownloadOperation`.
    pub fn finish_download_operation(
        &self,
        path: &str,
        success: bool,
    ) -> AppResult<()> {
        if self.apply_finish_download_by_path(path, success)? {
            self.schedule_update(Update::Downloads);
            self.save_store()?;
        }
        Ok(())
    }

    /// Прерванная операция: `CanResume` говорит, можно ли предложить «Продолжить».
    /// Пауза и отмена уже выставили своё состояние — их не перетираем.
    pub fn finish_download_interrupted(
        &self,
        path: &str,
        can_resume: bool,
        reason: Option<&str>,
    ) -> AppResult<()> {
        if self.apply_download_interrupted_by_path(path, can_resume, reason)? {
            self.schedule_update(Update::Downloads);
            self.save_store()?;
        }
        Ok(())
    }

    fn apply_finish_download_by_path(&self, path: &str, success: bool) -> AppResult<bool> {
        if path.is_empty() {
            return Ok(false);
        }
        let mut data = lock(&self.0.data)?;
        let Some(index) = data.downloads.iter().rposition(|item| {
            matches!(item.state.as_str(), "active" | "paused") && item.path.as_deref() == Some(path)
        }) else {
            return Ok(false);
        };
        let id = data.downloads[index].id.clone();
        data.download_samples.remove(&id);
        let item = &mut data.downloads[index];
        item.speed = None;
        item.can_resume = false;
        item.state = if success { "completed" } else { "failed" }.into();
        item.finished_at = Some(unix_seconds());
        if success {
            if let Ok(info) = fs::metadata(path) {
                item.received_bytes = info.len();
                if item.total_bytes.is_none() {
                    item.total_bytes = Some(info.len());
                }
            }
            item.total_bytes = item.total_bytes.or(Some(item.received_bytes));
            item.progress = Some(100.0);
            item.deleted = false;
        }
        Ok(true)
    }

    fn apply_download_interrupted_by_path(&self, path: &str, can_resume: bool, reason: Option<&str>) -> AppResult<bool> {
        if path.is_empty() {
            return Ok(false);
        }
        let mut data = lock(&self.0.data)?;
        let Some(index) = data.downloads.iter().rposition(|item| {
            matches!(item.state.as_str(), "active" | "paused" | "cancelled")
                && item.path.as_deref() == Some(path)
        }) else {
            return Ok(false);
        };
        let id = data.downloads[index].id.clone();
        data.download_samples.remove(&id);
        let item = &mut data.downloads[index];
        item.speed = None;
        match item.state.as_str() {
            "active" => {
                item.state = "failed".into();
                item.finished_at = Some(unix_seconds());
                item.failure_reason = reason.map(str::to_owned);
                item.can_resume = can_resume;
            }
            // Пауза: сохраняем состояние, но запоминаем возможность продолжить.
            "paused" => item.can_resume = can_resume,
            // Отмена уже зафиксирована командой.
            _ => item.can_resume = false,
        }
        Ok(true)
    }

    #[cfg(any(not(windows), test))]
    fn apply_finish_download(
        &self,
        url: &str,
        path: &str,
        actual: Option<&Path>,
        success: bool,
    ) -> AppResult<bool> {
        let mut data = lock(&self.0.data)?;
        let Some(index) = Self::download_index(&data, path, url) else {
            return Ok(false);
        };
        let download = &mut data.downloads[index];
        download.speed = None;
        download.can_resume = false;
        download.state = if success { "completed" } else { "failed" }.into();
        download.finished_at = Some(unix_seconds());
        if let Some(actual) = actual {
            download.path = Some(actual.to_string_lossy().into_owned());
            download.file_name = file_name_for(url, actual);
            if let Ok(info) = fs::metadata(actual) {
                download.received_bytes = info.len();
                if download.total_bytes.is_none() {
                    download.total_bytes = Some(info.len());
                }
            }
        }
        if success {
            download.total_bytes = download.total_bytes.or(Some(download.received_bytes));
            download.progress = Some(100.0);
        }
        Ok(true)
    }

    /// Вызывается из `SourceChanged` / `HistoryChanged`: адрес уже финальный,
    /// флаги_back/forward приходят из самого WebView2.
    pub fn navigation_changed(
        &self,
        id: &str,
        url: &str,
        can_back: bool,
        can_forward: bool,
    ) -> AppResult<()> {
        if self.apply_navigation(id, url, can_back, can_forward)? {
            self.maybe_refresh_bookmark_icon(url);
        }
        self.schedule_emit();
        // Адрес вкладки и история входят в сессию: запись отложена на общий дебаунс.
        self.schedule_save();
        Ok(())
    }

    fn apply_navigation(
        &self,
        id: &str,
        url: &str,
        can_back: bool,
        can_forward: bool,
    ) -> AppResult<bool> {
        let mut data = lock(&self.0.data)?;
        let title = {
            let Data { tabs, favicons, .. } = &mut *data;
            let Some(tab) = tabs.iter_mut().find(|tab| tab.meta.id == id) else {
                return Ok(false);
            };
            tab.meta.can_back = can_back;
            tab.meta.can_forward = can_forward;
            if tab.meta.load_error.is_some() || !is_web_url(url) {
                return Ok(false);
            }
            if tab.meta.url != url {
                let domain = favicon_domain(url);
                if !tab.meta.pinned && favicon_domain(&tab.meta.url) != domain {
                    tab.meta.favicon = domain.and_then(|key| favicons.get(&key).cloned());
                }
                tab.meta.title = Url::parse(url)
                    .map(|parsed| title_from_url(&parsed))
                    .unwrap_or_else(|_| "Загрузка…".into());
                tab.meta.url = url.to_string();
            }
            if tab.meta.private {
                return Ok(false);
            }
            tab.meta.title.clone()
        };
        Ok(push_visit(&mut data, url, &title))
    }

    /// Принимает PNG иконки сайта от WebView2 уже в виде data: URL.
    /// Иконка сразу попадает в общий кэш по домену: история и закладки
    /// получают её без повторного запроса к сайту.
    pub fn set_favicon(&self, id: &str, data_url: &str) -> AppResult<()> {
        let (changed, bookmark_changed, pinned_changed, cache_changed) = {
            let mut data = lock(&self.0.data)?;
            let Some(tab) = data.tabs.iter_mut().find(|tab| tab.meta.id == id) else {
                return Ok(());
            };
            let changed = tab.meta.favicon.as_deref() != Some(data_url);
            if changed {
                tab.meta.favicon = Some(data_url.to_owned());
            }
            let url = tab.meta.url.clone();
            let pinned = tab.meta.pinned;
            let private = tab.meta.private;
            let pinned_changed = pinned && !private && changed;

            // Приватный режим не должен оставлять иконку в общем кэше.
            let mut cache_changed = false;
            let domain = favicon_domain(&url);
            if !private {
                if let Some(domain) = domain.clone() {
                    if data.favicons.get(&domain).map(String::as_str) != Some(data_url) {
                        if data.favicons.len() >= FAVICON_LIMIT && !data.favicons.contains_key(&domain) {
                            if let Some(oldest) = data.favicons.keys().next().cloned() {
                                data.favicons.remove(&oldest);
                            }
                        }
                        data.favicon_revision += 1;
                        data.favicons.insert(domain, data_url.to_string());
                        cache_changed = true;
                    }
                }
            }

            // Иконка может прийти уже после Ctrl+D — обновляем закладку,
            // но не затираем более качественную, найденную на сайте.
            let mut bookmark_changed = false;
            if !private {
                let dimensions = icon_fetch::data_url_dimensions(data_url);
                let incoming_quality = dimensions
                    .and_then(|(width, height)| width.zip(height))
                    .map(|(width, height)| width.max(height))
                    .unwrap_or(16);
                for bookmark in data.bookmarks.iter_mut() {
                    let same_page = bookmark.url == url
                        || (domain.is_some()
                            && bookmark.favicon.is_none()
                            && favicon_domain(&bookmark.url) == domain);
                    if !same_page {
                        continue;
                    }
                    if bookmark.favicon.is_none() || incoming_quality > bookmark_quality(bookmark) {
                        bookmark.favicon = Some(data_url.to_string());
                        bookmark.favicon_width = dimensions.and_then(|(width, _)| width);
                        bookmark.favicon_height = dimensions.and_then(|(_, height)| height);
                        bookmark_changed = true;
                    }
                }
            }
            if bookmark_changed {
                data.records_revision += 1;
            }
            (changed, bookmark_changed, pinned_changed, cache_changed)
        };
        if changed || bookmark_changed || cache_changed {
            self.schedule_emit();
        }
        if pinned_changed {
            self.save_store()?;
        } else if bookmark_changed || cache_changed {
            self.schedule_save();
        }
        Ok(())
    }

    fn set_title(&self, id: &str, title: &str) -> AppResult<()> {
        if title.trim().is_empty() {
            return Ok(());
        }

        {
            let mut data = lock(&self.0.data)?;
            let Some(tab) = data.tabs.iter_mut().find(|tab| tab.meta.id == id) else {
                return Ok(());
            };
            if tab.meta.title == title {
                return Ok(());
            }
            tab.meta.title = title.to_string();
            let url = tab.meta.url.clone();
            let private = tab.meta.private;

            if !private {
                if let Some(entry) = data.history.iter_mut().rev().find(|entry| entry.url == url) {
                    entry.title = title.to_string();
                    data.records_changed();
                }
            }
        }
        self.schedule_emit();
        self.schedule_save();
        Ok(())
    }

    /// Отмечает сессию изменённой. Фоновый поток запишет её, когда стихнут
    /// правки (500 мс), поэтому перетаскивание не создаёт запись на каждый кадр.
    fn schedule_save(&self) {
        if lock(&self.0.store_path)
            .map(|path| path.is_none())
            .unwrap_or(true)
        {
            return;
        }
        if let Ok(mut pending) = self.0.pending.lock() {
            let first = pending.save_at.is_none();
            pending.save_at = Some(Instant::now() + SAVE_DEBOUNCE);
            if first {
                self.0.wake_worker.notify_one();
            }
        }
    }

    pub(crate) fn save_store(&self) -> AppResult<()> {
        let path = match lock(&self.0.store_path)?.clone() {
            Some(path) => path,
            None => return Ok(()),
        };

        // Сериализуем запись: снимок берётся внутри блокировки, поэтому более
        // ранняя сохранённая версия не сможет перезаписать более новую.
        let _write = lock(&self.0.store_io)?;
        // Снимок сессии берём под одной блокировкой, чтобы порядок вкладок
        // и активная вкладка в файле всегда соответствовали друг другу.
        let store = {
            let data = lock(&self.0.data)?;
            Self::persisted(&data)
        };
        self.write_store(&path, &store)
    }

    fn persisted(data: &Data) -> PersistedStore {
        let tabs = data
            .tabs
            .iter()
            .filter(|tab| !tab.meta.private)
            .map(|tab| PersistedTab {
                id: tab.meta.id.clone(),
                title: tab.meta.title.clone(),
                url: tab.meta.url.clone(),
                favicon: tab.meta.favicon.clone(),
                pinned: tab.meta.pinned,
                private: false,
            })
            .collect::<Vec<_>>();
        let active = data
            .active_id
            .as_ref()
            .filter(|id| tabs.iter().any(|tab| &tab.id == *id))
            .cloned();
        let pinned_tabs = tabs
            .iter()
            .filter(|tab| tab.pinned)
            .cloned()
            .collect::<Vec<_>>();
        PersistedStore {
            download_folder: data.download_folder.clone(),
            ask_download_location: data.ask_download_location,
            search_engine: data.search_engine,
            extension_names: data.extension_names.clone(),
            zoom: data.zoom.clone(),
            history: data.history.clone(),
            bookmarks: data.bookmarks.clone(),
            downloads: data.downloads.clone(),
            favicons: data.favicons.clone(),
            next_record_id: data.next_record_id,
            next_download_id: data.next_download_id,
            tabs,
            active_tab_id: active,
            // Совместимость со старыми сборками: они знали только этот список.
            pinned_tabs,
        }
    }

    fn write_store(&self, path: &Path, store: &PersistedStore) -> AppResult<()> {
        // Сериализация большого кэша иконок не должна блокировать работу с вкладками.
        let json = serde_json::to_string(&store)?;

        let unchanged = {
            let saved = lock(&self.0.last_saved)?;
            saved.as_deref() == Some(json.as_str())
        };
        if unchanged {
            return Ok(());
        }

        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let temporary = path.with_extension(format!("tmp-{}", std::process::id()));
        fs::write(&temporary, json.as_bytes())?;
        replace_store_file(&temporary, path)?;
        *lock(&self.0.last_saved)? = Some(json);
        Ok(())
    }

    fn window(&self) -> AppResult<Window> {
        lock(&self.0.window)?
            .clone()
            .ok_or_else(|| AppError::new("browser window is not attached"))
    }

    fn apply_visibility(&self) -> AppResult<()> {
        self.leave_inactive_fullscreen()?;
        let items = {
            let mut data = lock(&self.0.data)?;
            let active_id = data.active_id.clone();
            let mut items = Vec::new();
            for tab in &mut data.tabs {
                let Some(webview) = &tab.webview else { continue };
                let active = Some(&tab.meta.id) == active_id.as_ref();
                if active {
                    tab.hidden_since = None;
                } else if tab.hidden_since.is_some() {
                    // Уже скрыт. Не отправляем повторные команды каждому фоновому WebView.
                    continue;
                } else {
                    tab.hidden_since = Some(Instant::now());
                }
                let wake = active && std::mem::take(&mut tab.suspended);
                items.push((webview.clone(), active && tab.meta.load_error.is_none(), wake));
            }
            items
        };

        let active_has_webview = items.iter().any(|(_, is_active, _)| *is_active);

        for (webview, is_active, wake) in items {
            if is_active {
                webview.show()?;
                webview_tweaks::set_page_activity(&webview, true, wake);
                webview.set_focus()?;
            } else {
                webview.hide()?;
                webview_tweaks::set_page_activity(&webview, false, false);
            }
        }

        // Новая вкладка рисуется хромом — фокус должен вернуться ему.
        if !active_has_webview {
            if let Some(chrome) = lock(&self.0.chrome)?.clone() {
                chrome.set_focus()?;
            }
        }
        Ok(())
    }

    /// Один проход фонового таймера: находит вкладки, которые уже можно
    /// проверить, и запускает асинхронную проверку. COM-вызовы делает
    /// `webview_tweaks` уже на главном потоке.
    fn sleep_tick(&self) {
        let candidates = {
            let Ok(mut data) = lock(&self.0.data) else {
                return;
            };
            let active_id = data.active_id.clone();
            let now = Instant::now();
            let busy = data
                .downloads
                .iter()
                .filter(|item| item.state == "active")
                .filter_map(|item| item.tab_id.clone())
                .collect::<Vec<_>>();

            let mut candidates = Vec::new();
            for tab in data.tabs.iter_mut() {
                let Some(webview) = &tab.webview else {
                    continue;
                };
                if Some(&tab.meta.id) == active_id.as_ref()
                    || tab.meta.loading
                    || tab.suspended
                    || tab.form_probe_pending
                {
                    continue;
                }
                let Some(hidden_since) = tab.hidden_since else {
                    continue;
                };
                if now.saturating_duration_since(hidden_since) < tab_sleep::SLEEP_AFTER {
                    continue;
                }
                if tab
                    .form_probed_at
                    .is_some_and(|at| now.saturating_duration_since(at) < tab_sleep::PROBE_INTERVAL)
                {
                    continue;
                }
                if busy.iter().any(|busy_id| busy_id == &tab.meta.id) {
                    continue;
                }
                tab.form_probe_pending = true;
                candidates.push((tab.meta.id.clone(), webview.clone()));
            }
            candidates
        };

        for (id, webview) in candidates {
            webview_tweaks::probe_and_suspend(&webview, self.clone(), id);
        }
    }

    /// Факты для решения о сне. `None` — вкладку уже закрыли.
    pub(crate) fn sleep_facts(
        &self,
        id: &str,
        audio: AudioState,
        form: FormState,
        supports_suspend: bool,
    ) -> AppResult<Option<SleepFacts>> {
        let data = lock(&self.0.data)?;
        let Some(tab) = data.tabs.iter().find(|tab| tab.meta.id == id) else {
            return Ok(None);
        };
        let active = data.active_id.as_deref() == Some(id);
        let downloading = data
            .downloads
            .iter()
            .any(|item| item.state == "active" && item.tab_id.as_deref() == Some(id));
        Ok(Some(SleepFacts {
            has_webview: tab.webview.is_some(),
            active,
            hidden_for: tab.hidden_since.map(|since| since.elapsed()),
            suspended: tab.suspended,
            supports_suspend,
            audio,
            form,
            downloading,
            loading: tab.meta.loading,
        }))
    }

    /// Проверка формы закончилась (успешно, отказом или ошибкой).
    pub(crate) fn finish_sleep_probe(&self, id: &str) {
        if let Ok(mut data) = lock(&self.0.data) {
            if let Some(tab) = data.tabs.iter_mut().find(|tab| tab.meta.id == id) {
                tab.form_probe_pending = false;
                tab.form_probed_at = Some(Instant::now());
            }
        }
    }

    /// Завершился `TrySuspend`: `false` — WebView2 сам отказался спать.
    pub(crate) fn finish_suspend(&self, id: &str, suspended: bool) {
        let (wake, restore) = {
            let Ok(mut data) = lock(&self.0.data) else {
                return;
            };
            let active_id = data.active_id.clone();
            let Some(tab) = data.tabs.iter_mut().find(|tab| tab.meta.id == id) else {
                return;
            };
            tab.form_probe_pending = false;
            tab.form_probed_at = Some(Instant::now());
            // Пользователь мог выбрать вкладку, пока TrySuspend летел.
            // Тогда не считаем её спящей и сразу будим.
            let became_active = active_id.as_deref() == Some(id) || tab.hidden_since.is_none();
            if suspended {
                if became_active {
                    (tab.webview.clone(), None)
                } else {
                    tab.suspended = true;
                    (None, None)
                }
            } else {
                // Вкладка осталась работать: возвращаем обычный уровень памяти.
                (None, tab.webview.clone())
            }
        };
        if let Some(webview) = wake {
            webview_tweaks::set_page_activity(&webview, true, true);
        }
        if let Some(webview) = restore {
            webview_tweaks::set_page_activity(&webview, true, false);
        }
    }

    pub(crate) fn browser_fullscreen(&self, enabled: bool) -> AppResult<bool> {
        let window = self.window()?;
        let video = {
            let mut data = lock(&self.0.data)?;
            let video = data.fullscreen_view.take();
            data.browser_fullscreen = enabled && video.is_none();
            video
        };
        if let Some(view) = video {
            self.leave_page_fullscreen(&view)?;
            return Ok(false);
        }
        window.set_fullscreen(enabled)?;
        self.sync_bounds(&window)?;
        Ok(enabled)
    }

    #[cfg(windows)]
    pub(crate) fn set_tab_fullscreen(&self, id: &str, enabled: bool) -> AppResult<()> {
        let changed = lock(&self.0.data)?.update_fullscreen(id, enabled);
        if changed {
            self.sync_fullscreen_layout(&self.window()?, enabled)?;
        }
        Ok(())
    }

    fn leave_inactive_fullscreen(&self) -> AppResult<()> {
        let fullscreen = {
            let mut data = lock(&self.0.data)?;
            if data.fullscreen_view.as_ref().is_some_and(|view| data.active_page(view.label()).is_some()) {
                return Ok(());
            }
            data.fullscreen_view.take()
        };
        if let Some(view) = fullscreen {
            self.leave_page_fullscreen(&view)?;
        }
        Ok(())
    }

    fn leave_page_fullscreen(&self, view: &Webview) -> AppResult<()> {
        let window = self.window()?;
        // A tab can be removed before its WebView can report a fullscreen exit.
        let browser_fullscreen = lock(&self.0.data)?.browser_fullscreen;
        window.set_fullscreen(browser_fullscreen)?;
        let _ = view.eval("if (document.fullscreenElement) document.exitFullscreen().catch(() => {});");
        self.sync_fullscreen_layout(&window, false)
    }

    fn sync_fullscreen_layout(&self, window: &Window, enabled: bool) -> AppResult<()> {
        let chrome = lock(&self.0.chrome)?.clone();
        if !enabled && lock(&self.0.data)?.browser_fullscreen {
            // Tauri exits native fullscreen when the video closes. Restore F11.
            window.set_fullscreen(true)?;
        }
        if let Some(chrome) = chrome {
            if enabled {
                chrome.hide()?;
            } else {
                chrome.show()?;
            }
        }
        self.sync_bounds(window)
    }

    fn sync_bounds(&self, window: &Window) -> AppResult<()> {
        let size: LogicalSize<f64> = window.inner_size()?.to_logical(window.scale_factor()?);
        let width = size.width.max(1.);

        if let Some(chrome) = lock(&self.0.chrome)?.clone() {
            chrome.set_bounds(tauri::Rect {
                position: LogicalPosition::new(0., 0.).into(),
                size: LogicalSize::new(width, size.height.max(1.)).into(),
            })?;
        }

        let webviews = {
            let data = lock(&self.0.data)?;
            data.tabs.iter().filter_map(|tab| {
                let view = tab.webview.clone()?;
                let fullscreen = data.browser_fullscreen || data.page_is_fullscreen(&tab.meta.id);
                Some((view, tab.dock_width, fullscreen, data.tab_sidebar))
            }).collect::<Vec<_>>()
        };

        for (webview, dock_width, fullscreen, sidebar) in webviews {
            webview.set_bounds(page_bounds(size, dock_width, fullscreen, sidebar))?;
        }
        Ok(())
    }
}

fn page_bounds(size: LogicalSize<f64>, dock_width: u32, fullscreen: bool, sidebar: bool) -> tauri::Rect {
    let (top, left, right) = if fullscreen { (0., 0., 0.) } else {
        (CHROME_H, if sidebar { TAB_SIDEBAR_W } else { 0. }, f64::from(dock_width))
    };
    let right = right.min((size.width - left - 1.).max(0.));
    tauri::Rect {
        position: LogicalPosition::new(left, top).into(),
        size: LogicalSize::new((size.width - left - right).max(1.), (size.height - top).max(1.)).into(),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        backup_corrupted_store, is_allowed_navigation, is_allowed_new_window, lock,
        AppState, DownloadEntry, PersistedStore, SAVE_DEBOUNCE,
    };
    use crate::{
        icon_fetch::FetchedIcon,
        tab_sleep::{self, AudioState, FormState},
    };
    use std::{
        fs,
        path::Path,
        time::Instant,
    };
    use tauri::Url;

    #[test]
    fn tab_sidebar_reserves_space_and_fullscreen_does_not() {
        let size = tauri::LogicalSize::new(1280.0, 800.0);
        let horizontal = super::page_bounds(size, 0, false, false);
        assert_eq!(horizontal.position.to_logical::<f64>(1.0), tauri::LogicalPosition::new(0.0, 84.0));
        assert_eq!(horizontal.size.to_logical::<f64>(1.0), tauri::LogicalSize::new(1280.0, 716.0));
        let vertical = super::page_bounds(size, 320, false, true);
        assert_eq!(vertical.position.to_logical::<f64>(1.0), tauri::LogicalPosition::new(224.0, 84.0));
        assert_eq!(vertical.size.to_logical::<f64>(1.0), tauri::LogicalSize::new(736.0, 716.0));
        let fullscreen = super::page_bounds(size, 320, true, true);
        assert_eq!(fullscreen.position.to_logical::<f64>(1.0), tauri::LogicalPosition::new(0.0, 0.0));
        assert_eq!(fullscreen.size.to_logical::<f64>(1.0), size);
    }

    fn test_download(id: &str, path: &str, state: &str) -> DownloadEntry {
        DownloadEntry {
            id: id.into(),
            tab_id: None,
            file_name: Path::new(path)
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| "file.bin".into()),
            url: "https://example.com/file.bin".into(),
            path: Some(path.into()),
            state: state.into(),
            received_bytes: 10,
            total_bytes: None,
            progress: None,
            speed: None,
            can_resume: false,
            failure_reason: None,
            deleted: false,
            started_at: 0,
            finished_at: None,
        }
    }

    #[test]
    fn updates_share_a_deadline_without_postponing_session_save() {
        use super::{Pending, Update, UPDATE_DELAY};
        let mut pending = Pending::default();
        assert_eq!(pending.next_deadline(), None);
        pending.queue(Update::Downloads);
        let first = pending.next_deadline().unwrap();
        let save = first + SAVE_DEBOUNCE;
        pending.save_at = Some(save);
        pending.queue(Update::Browser);
        pending.queue(Update::Downloads);
        assert_eq!(pending.next_deadline(), Some(first));
        assert_eq!(pending.take_due(first - UPDATE_DELAY), (None, false));
        assert_eq!(pending.take_due(first), (Some(Update::Browser), false));
        assert_eq!(pending.next_deadline(), Some(save));
        assert_eq!(pending.take_due(save), (None, true));
        assert_eq!(pending.next_deadline(), None);
    }

    #[cfg(windows)]
    #[test]
    fn download_probe_cannot_take_over_a_reused_native_path() {
        let state = AppState::new();
        let old = test_download("d-1", "same.bin", "active");
        let url = old.url.clone();
        lock(&state.0.data).unwrap().downloads.push(old);
        assert_eq!(state.download_for_engine("same.bin", &url).as_deref(), Some("d-1"));
        let mut newer = test_download("d-2", "same.bin", "active");
        newer.url.push_str("?other");
        let new_url = newer.url.clone();
        lock(&state.0.data).unwrap().downloads.push(newer);
        assert_eq!(state.download_for_engine("same.bin", &url), None);
        assert_eq!(state.download_for_engine("same.bin", &new_url).as_deref(), Some("d-2"));
        state.set_download_paused("d-2", true).unwrap();
        assert_eq!(state.download_for_engine("same.bin", &new_url), None);
        assert_eq!(state.download_for_engine("same.bin", &url), None);
    }

    #[test]
    fn download_poll_stops_when_idle_and_restarts_after_resume() {
        let state = AppState::new();
        let mut item = test_download("d-1", file!(), "active");
        item.total_bytes = None;
        item.path = Some(std::env::current_exe().unwrap().to_string_lossy().into_owned());
        lock(&state.0.data).unwrap().downloads.push(item);
        state.poll_download_bytes();
        assert!(state.snapshot().unwrap().downloads[0].received_bytes > 10);
        assert!(lock(&state.0.pending).unwrap().poll_at.take().is_some());
        state.set_download_paused("d-1", true).unwrap();
        state.poll_download_bytes();
        assert!(lock(&state.0.pending).unwrap().poll_at.is_none());
        state.set_download_paused("d-1", false).unwrap();
        assert!(lock(&state.0.pending).unwrap().poll_at.is_some());
    }

    #[test]
    fn download_progress_omits_unrelated_browser_data() {
        let state = AppState::new();
        state.create_tab().unwrap();
        {
            let mut data = lock(&state.0.data).unwrap();
            data.downloads.push(test_download("d-1", "active.bin", "active"));
            data.downloads.push(test_download("d-2", "done.bin", "completed"));
            data.favicons.insert("example.com".into(), "x".repeat(8192));
        }
        let full = state.snapshot().unwrap();
        state.update_download_progress("active.bin", "", 25, 100).unwrap();
        let progress = state.download_snapshot().unwrap();
        assert!(progress.sequence > full.sequence);
        assert_eq!(progress.downloads[0].progress, Some(25.0));
        assert_eq!(state.active_download_paths().unwrap(), vec!["active.bin"]);
        let json = serde_json::to_value(progress).unwrap();
        assert_eq!(json.as_object().unwrap().len(), 2);
        assert!(json.get("sequence").is_some() && json.get("downloads").is_some());
        assert_eq!(lock(&state.0.pending).unwrap().update.unwrap().1, super::Update::Downloads);
    }

    #[test]
    fn bulk_close_preserves_left_tabs_and_clears_last_private_zoom() {
        let state = AppState::new();
        let left = state.create_tab().unwrap();
        let target = state.create_tab().unwrap();
        let private = state.create_private_tab().unwrap();
        state.site_zoom(&private.id, "https://example.com", Some(1.5)).unwrap();
        assert!(state.close_tabs_to_right(&target.id).unwrap());
        let data = lock(&state.0.data).unwrap();
        assert!(data.private_zoom.is_empty());
        assert_eq!(data.tabs.len(), 2);
        assert_eq!(data.tabs[0].meta.id, left.id);
        assert_eq!(data.active_id.as_ref(), Some(&target.id));
    }

    #[test]
    fn background_insert_does_not_change_selection_or_focus_target() {
        let state = AppState::new();
        let first = state.create_tab().unwrap();
        let second = state.insert_tab(false, false).unwrap();
        let snapshot = state.snapshot().unwrap();
        assert_eq!(snapshot.active_tab_id, Some(first.id));
        assert_eq!(snapshot.tabs[1].id, second.id);
        assert!(state.snapshot().unwrap().sequence > snapshot.sequence);
    }

    #[test]
    fn zoom_is_scoped_to_origin_and_private_session() {
        let state = AppState::new();
        let first = state.create_tab().unwrap().id;
        let private = state.create_private_tab().unwrap().id;
        state.site_zoom(&first, "https://example.org", Some(1.5)).unwrap();
        assert_eq!(state.site_zoom(&private, "https://example.org", None).unwrap(), 1.);
        assert_eq!(state.site_zoom(&first, "http://example.org", None).unwrap(), 1.);
        assert_eq!(state.site_zoom(&first, "https://example.org", None).unwrap(), 1.5);
        state.site_zoom(&private, "https://example.org", Some(2.0)).unwrap();
        state.close_tab(&private, true).unwrap();
        let next = state.create_private_tab().unwrap().id;
        assert_eq!(state.site_zoom(&next, "https://example.org", None).unwrap(), 1.);
    }

    #[test]
    fn navigation_filter_blocks_internal_urls() {
        assert!(!is_allowed_navigation(
            &Url::parse("tauri://localhost").unwrap()
        ));
        assert!(!is_allowed_navigation(
            &Url::parse("https://tauri.localhost/").unwrap()
        ));
        assert!(is_allowed_navigation(
            &Url::parse("https://example.com/").unwrap()
        ));
        assert!(is_allowed_new_window(
            &Url::parse("https://example.com/oauth").unwrap()
        ));
        assert!(!is_allowed_new_window(
            &Url::parse("tauri://localhost/").unwrap()
        ));
        assert!(!is_allowed_new_window(
            &Url::parse("data:text/html,hi").unwrap()
        ));
    }

    #[test]
    fn navigation_filter_allows_public_web_sites() {
        let allowed = [
            "https://spiderssense.com/",
            "https://www.google.com/search?q=altro",
            "https://youtube.com/watch?v=abc123",
            "https://github.com/Steiger-dot/Altro-Browser",
            "https://docs.github.com:443/en",
            "http://example123.com:8080/path",
            "https://sub.domain-with-digits42.example.com/",
            "https://xn--d1acufc.xn--p1ai/",
            "https://[2606:4700:4700::1111]/dns-query",
            "http://93.184.216.34:80/",
            "https://example.com/redirect-301",
            "http://example.com/http-to-https",
        ];

        for value in allowed {
            let url = Url::parse(value).unwrap();
            assert!(is_allowed_navigation(&url), "{value}");
        }
    }

    #[test]
    fn navigation_allows_local_web_sites() {
        for value in [
            "http://localhost/",
            "http://127.0.0.1:8080/",
            "http://192.168.1.1/",
            "http://10.1.2.3/",
            "http://172.16.0.1/",
            "http://169.254.10.20/",
            "http://[::1]/",
            "http://[fd00::1]/",
            "http://printer.local/",
            "https://service.internal/",
        ] {
            let url = Url::parse(value).unwrap();
            assert!(is_allowed_navigation(&url), "{value}");
            assert!(is_allowed_new_window(&url), "{value}");
        }
    }

    #[test]
    fn creates_unique_tabs_and_tracks_active() {
        let state = AppState::new();
        let a = state.create_tab().unwrap();
        let b = state.create_tab().unwrap();
        assert_ne!(a.id, b.id);
        assert_eq!(
            state.snapshot().unwrap().active_tab_id.as_deref(),
            Some(b.id.as_str())
        );
    }

    #[test]
    fn closes_only_requested_tab() {
        let state = AppState::new();
        let a = state.create_tab().unwrap();
        let b = state.create_tab().unwrap();
        assert!(state.close_tab(&a.id, true).unwrap());
        assert!(!state.close_tab(&a.id, true).unwrap());
        let snapshot = state.snapshot().unwrap();
        assert_eq!(snapshot.tabs.len(), 1);
        assert_eq!(snapshot.tabs[0].id, b.id);
    }

    #[test]
    fn pinning_keeps_pinned_tabs_first_and_unpin_moves_to_regular_start() {
        let state = AppState::new();
        let a = state.create_tab().unwrap();
        let b = state.create_tab().unwrap();
        let c = state.create_tab().unwrap();

        state.set_pinned(&b.id, true).unwrap();
        state.set_pinned(&a.id, true).unwrap();
        let ids = state
            .snapshot()
            .unwrap()
            .tabs
            .iter()
            .map(|tab| tab.id.clone())
            .collect::<Vec<_>>();
        assert_eq!(ids, vec![b.id.clone(), a.id.clone(), c.id.clone()]);

        state.set_pinned(&b.id, false).unwrap();
        let snapshot = state.snapshot().unwrap();
        let ids = snapshot
            .tabs
            .iter()
            .map(|tab| tab.id.clone())
            .collect::<Vec<_>>();
        assert_eq!(ids, vec![a.id.clone(), b.id.clone(), c.id.clone()]);
        assert!(snapshot.tabs[0].pinned);
        assert!(!snapshot.tabs[1].pinned);
        assert_eq!(
            snapshot.active_tab_id.as_deref(),
            Some(c.id.as_str()),
            "закрепление не должно менять активную вкладку"
        );
    }

    #[test]
    fn hotkey_close_skips_pinned_but_menu_close_works() {
        let state = AppState::new();
        let pinned = state.create_tab().unwrap();
        state.set_pinned(&pinned.id, true).unwrap();
        assert!(!state.close_tab(&pinned.id, false).unwrap());
        assert_eq!(state.snapshot().unwrap().tabs.len(), 1);
        assert!(state.close_tab(&pinned.id, true).unwrap());
        assert!(state.snapshot().unwrap().tabs.is_empty());
    }

    #[test]
    fn closing_active_tab_leaves_pinned_tab_pending_as_active() {
        let state = AppState::new();
        let first = state.create_tab().unwrap();
        let last = state.create_tab().unwrap();
        let active = state.create_tab().unwrap();
        state.set_pinned(&first.id, true).unwrap();
        state.set_pinned(&last.id, true).unwrap();
        {
            let mut data = lock(&state.0.data).unwrap();
            for (id, url) in [
                (first.id.as_str(), "https://one.example/"),
                (last.id.as_str(), "https://two.example/"),
            ] {
                data.tabs
                    .iter_mut()
                    .find(|tab| tab.meta.id == id)
                    .unwrap()
                    .meta
                    .url = url.into();
            }
        }

        assert!(state.close_tab(&active.id, true).unwrap());
        let snapshot = state.snapshot().unwrap();
        assert_eq!(snapshot.active_tab_id.as_deref(), Some(last.id.as_str()));
        assert_eq!(
            state.pending_webview_url(&last.id).unwrap().as_deref(),
            Some("https://two.example/")
        );
    }

    #[test]
    fn mass_close_keeps_pinned_tabs_and_target_active() {
        let others = AppState::new();
        let pinned = others.create_tab().unwrap();
        let a = others.create_tab().unwrap();
        let _b = others.create_tab().unwrap();
        let _c = others.create_tab().unwrap();
        others.set_pinned(&pinned.id, true).unwrap();
        others.select_tab(&a.id).unwrap();
        assert!(others.close_other_tabs(&a.id).unwrap());
        let snapshot = others.snapshot().unwrap();
        assert_eq!(snapshot.tabs.len(), 2);
        assert_eq!(snapshot.tabs[0].id, pinned.id);
        assert_eq!(snapshot.tabs[1].id, a.id);
        assert_eq!(snapshot.active_tab_id.as_deref(), Some(a.id.as_str()));

        let right = AppState::new();
        let pinned = right.create_tab().unwrap();
        let a = right.create_tab().unwrap();
        let _b = right.create_tab().unwrap();
        let _c = right.create_tab().unwrap();
        right.set_pinned(&pinned.id, true).unwrap();
        right.select_tab(&a.id).unwrap();
        assert!(right.close_tabs_to_right(&a.id).unwrap());
        let snapshot = right.snapshot().unwrap();
        assert_eq!(snapshot.tabs.len(), 2);
        assert_eq!(snapshot.tabs[0].id, pinned.id);
        assert_eq!(snapshot.tabs[1].id, a.id);
        assert_eq!(snapshot.active_tab_id.as_deref(), Some(a.id.as_str()));

        right.select_tab(&a.id).unwrap();
        assert!(!right.close_tabs_to_right(&_c.id).unwrap());
    }

    #[test]
    fn mass_close_can_leave_pinned_target_pending_as_active() {
        let state = AppState::new();
        let before = state.create_tab().unwrap();
        let target = state.create_tab().unwrap();
        let other = state.create_tab().unwrap();
        state.set_pinned(&before.id, true).unwrap();
        state.set_pinned(&target.id, true).unwrap();
        {
            let mut data = lock(&state.0.data).unwrap();
            for (id, url) in [
                (before.id.as_str(), "https://before.example/"),
                (target.id.as_str(), "https://target.example/"),
            ] {
                data.tabs
                    .iter_mut()
                    .find(|tab| tab.meta.id == id)
                    .unwrap()
                    .meta
                    .url = url.into();
            }
        }

        assert!(state.close_other_tabs(&target.id).unwrap());
        let snapshot = state.snapshot().unwrap();
        assert_eq!(snapshot.tabs.len(), 2);
        assert_eq!(snapshot.active_tab_id.as_deref(), Some(target.id.as_str()));
        assert_eq!(
            state.pending_webview_url(&target.id).unwrap().as_deref(),
            Some("https://target.example/")
        );
        // Остальная закреплённая вкладка остаётся без WebView до своего выбора.
        assert!(lock(&state.0.data)
            .unwrap()
            .tabs
            .iter()
            .find(|tab| tab.meta.id == before.id)
            .unwrap()
            .webview
            .is_none());
        assert_ne!(other.id, target.id);
    }

    #[test]
    fn old_store_without_pinned_tabs_keeps_history_and_bookmarks() {
        let state = AppState::new();
        let old = r#"{
            "history": [{"id":"h-1","title":"Old","url":"https://old.example/","visitedAt":1}],
            "bookmarks": [{"id":"b-1","title":"Bookmark","url":"https://bm.example/"}],
            "downloads": []
        }"#;
        let persisted: PersistedStore = serde_json::from_str(old).unwrap();
        state.apply_persisted(persisted).unwrap();

        let snapshot = state.snapshot().unwrap();
        assert_eq!(snapshot.history.len(), 1);
        assert_eq!(snapshot.history[0].title, "Old");
        assert_eq!(snapshot.bookmarks.len(), 1);
        assert_eq!(snapshot.bookmarks[0].url, "https://bm.example/");
        assert_eq!(snapshot.bookmarks[0].favicon, None);
        assert_eq!(snapshot.bookmarks[0].favicon_width, None);
        assert_eq!(snapshot.bookmarks[0].favicon_height, None);
        assert!(snapshot.tabs.is_empty());
        assert_eq!(state.create_tab().unwrap().id, "tab-1");
    }

    #[test]
    fn tab_navigation_is_saved_with_title_url_and_active_tab() {
        let state = AppState::new();
        let tab = state.create_tab().unwrap();
        state.set_pinned(&tab.id, true).unwrap();
        state
            .apply_navigation(&tab.id, "https://example.com/", false, false)
            .unwrap();
        state.set_title(&tab.id, "Example").unwrap();

        let directory = std::env::temp_dir().join(format!(
            "altro-pinned-test-{}-{}",
            std::process::id(),
            super::unix_seconds()
        ));
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("altro-store.json");
        *lock(&state.0.store_path).unwrap() = Some(path.clone());
        state.save_store().unwrap();

        let text = fs::read_to_string(&path).unwrap();
        let saved: PersistedStore = serde_json::from_str(&text).unwrap();
        assert_eq!(saved.tabs.len(), 1);
        assert_eq!(saved.tabs[0].id, tab.id);
        assert_eq!(saved.tabs[0].title, "Example");
        assert_eq!(saved.tabs[0].url, "https://example.com/");
        assert!(saved.tabs[0].pinned);
        assert_eq!(saved.active_tab_id.as_deref(), Some(tab.id.as_str()));
        // Старый список закреплённых пишется для совместимости со старыми сборками.
        assert_eq!(saved.pinned_tabs.len(), 1);

        state.close_tab(&tab.id, true).unwrap();
        state.save_store().unwrap();
        let saved: PersistedStore =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert!(saved.tabs.is_empty());
        assert!(saved.pinned_tabs.is_empty());
        fs::remove_dir_all(&directory).ok();
    }

    #[test]
    fn pinned_tab_favicon_is_saved_and_restored() {
        const ICON: &str = "data:image/png;base64,QUJD";
        let state = AppState::new();
        let tab = state.create_tab().unwrap();
        state.set_pinned(&tab.id, true).unwrap();
        {
            let mut data = lock(&state.0.data).unwrap();
            data.tabs
                .iter_mut()
                .find(|item| item.meta.id == tab.id)
                .unwrap()
                .meta
                .url = "https://example.com/".into();
        }

        let directory = std::env::temp_dir().join(format!(
            "altro-pinned-icon-test-{}-{}",
            std::process::id(),
            super::unix_seconds()
        ));
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("altro-store.json");
        *lock(&state.0.store_path).unwrap() = Some(path.clone());
        state.set_favicon(&tab.id, ICON).unwrap();
        let saved: PersistedStore =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(saved.pinned_tabs.len(), 1);
        assert_eq!(saved.pinned_tabs[0].favicon.as_deref(), Some(ICON));

        let restored = AppState::new();
        restored.apply_persisted(saved).unwrap();
        assert_eq!(
            restored.snapshot().unwrap().tabs[0].favicon.as_deref(),
            Some(ICON)
        );
        fs::remove_dir_all(&directory).ok();
    }

    #[test]
    fn mark_loading_keeps_saved_pinned_favicon() {
        const ICON: &str = "data:image/png;base64,REVG";
        let state = AppState::new();
        let tab = state.create_tab().unwrap();
        state.set_pinned(&tab.id, true).unwrap();
        {
            let mut data = lock(&state.0.data).unwrap();
            data.tabs
                .iter_mut()
                .find(|item| item.meta.id == tab.id)
                .unwrap()
                .meta
                .url = "https://example.com/".into();
        }

        let directory = std::env::temp_dir().join(format!(
            "altro-loading-icon-test-{}-{}",
            std::process::id(),
            super::unix_seconds()
        ));
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("altro-store.json");
        *lock(&state.0.store_path).unwrap() = Some(path.clone());
        state.set_favicon(&tab.id, ICON).unwrap();
        state
            .mark_loading(&tab.id, true, "https://example.com/")
            .unwrap();

        assert_eq!(
            state.snapshot().unwrap().tabs[0].favicon.as_deref(),
            Some(ICON)
        );
        let saved: PersistedStore =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(saved.pinned_tabs[0].favicon.as_deref(), Some(ICON));

        state
            .mark_loading(&tab.id, false, "https://example.com/")
            .unwrap();
        assert_eq!(
            state.snapshot().unwrap().tabs[0].favicon.as_deref(),
            Some(ICON)
        );
        fs::remove_dir_all(&directory).ok();
    }

    #[test]
    fn restores_pinned_tabs_without_active_tab_or_webviews() {
        let state = AppState::new();
        let stored = r#"{
            "history": [],
            "bookmarks": [],
            "downloads": [],
            "pinned_tabs": [
                {"id":"tab-1","title":"First","url":"https://one.example/"},
                {"id":"tab-2","title":"Second","url":"https://two.example/"}
            ]
        }"#;
        let persisted: PersistedStore = serde_json::from_str(stored).unwrap();
        state.apply_persisted(persisted).unwrap();

        let snapshot = state.snapshot().unwrap();
        assert_eq!(snapshot.tabs.len(), 2);
        assert!(snapshot.tabs.iter().all(|tab| tab.pinned));
        assert_eq!(snapshot.tabs[0].title, "First");
        assert_eq!(snapshot.tabs[0].favicon, None);
        assert_eq!(snapshot.tabs[1].url, "https://two.example/");
        assert_eq!(snapshot.active_tab_id, None);
        assert!(lock(&state.0.data)
            .unwrap()
            .tabs
            .iter()
            .all(|tab| tab.webview.is_none()));
        assert_eq!(state.create_tab().unwrap().id, "tab-3");
    }

    #[test]
    fn restores_full_session_in_order_with_active_tab() {
        let state = AppState::new();
        let stored = r#"{
            "history": [],
            "bookmarks": [],
            "downloads": [],
            "tabs": [
                {"id":"tab-1","title":"Pinned","url":"https://one.example/","pinned":true},
                {"id":"tab-2","title":"New","url":"altro://newtab"},
                {"id":"tab-3","title":"Third","url":"https://three.example/"}
            ],
            "active_tab_id": "tab-2"
        }"#;
        let persisted: PersistedStore = serde_json::from_str(stored).unwrap();
        state.apply_persisted(persisted).unwrap();

        let snapshot = state.snapshot().unwrap();
        let ids = snapshot
            .tabs
            .iter()
            .map(|tab| tab.id.as_str())
            .collect::<Vec<_>>();
        assert_eq!(ids, vec!["tab-1", "tab-2", "tab-3"]);
        assert!(snapshot.tabs[0].pinned);
        assert_eq!(snapshot.tabs[1].url, "altro://newtab");
        assert_eq!(snapshot.active_tab_id.as_deref(), Some("tab-2"));
        // WebView'ы не создаются до первого выбора вкладки.
        assert!(lock(&state.0.data)
            .unwrap()
            .tabs
            .iter()
            .all(|tab| tab.webview.is_none()));
        assert_eq!(state.create_tab().unwrap().id, "tab-4");
    }

    #[test]
    fn moving_tab_keeps_active_tab_and_pin_group_order() {
        let state = AppState::new();
        let a = state.create_tab().unwrap();
        let b = state.create_tab().unwrap();
        let c = state.create_tab().unwrap();
        let d = state.create_tab().unwrap();

        assert!(state.move_tab(&d.id, 1).unwrap());
        let ids = state
            .snapshot()
            .unwrap()
            .tabs
            .iter()
            .map(|tab| tab.id.clone())
            .collect::<Vec<_>>();
        assert_eq!(
            ids,
            vec![a.id.clone(), d.id.clone(), b.id.clone(), c.id.clone()]
        );
        assert_eq!(
            state.snapshot().unwrap().active_tab_id.as_deref(),
            Some(d.id.as_str())
        );

        state.set_pinned(&a.id, true).unwrap();
        // Обычная вкладка не может встать перед закреплённой.
        assert!(state.move_tab(&c.id, 0).unwrap());
        let ids = state
            .snapshot()
            .unwrap()
            .tabs
            .iter()
            .map(|tab| tab.id.clone())
            .collect::<Vec<_>>();
        assert_eq!(
            ids,
            vec![a.id.clone(), c.id.clone(), d.id.clone(), b.id.clone()]
        );
        assert_eq!(
            state.snapshot().unwrap().active_tab_id.as_deref(),
            Some(d.id.as_str())
        );
    }

    #[test]
    fn private_tabs_are_not_saved() {
        let state = AppState::new();
        let tab = state.create_tab().unwrap();
        {
            let mut data = lock(&state.0.data).unwrap();
            data.tabs[0].meta.private = true;
        }
        let directory = std::env::temp_dir().join(format!(
            "altro-private-test-{}-{}",
            std::process::id(),
            super::unix_seconds()
        ));
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("altro-store.json");
        *lock(&state.0.store_path).unwrap() = Some(path.clone());
        state.save_store().unwrap();

        let saved: PersistedStore =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert!(saved.tabs.is_empty());
        assert_eq!(saved.active_tab_id, None);
        assert!(saved.pinned_tabs.is_empty());
        assert_ne!(tab.id, "");
        fs::remove_dir_all(&directory).ok();
    }

    #[test]
    fn session_changes_wait_for_debounce_before_saving() {
        let state = AppState::new();
        let directory = std::env::temp_dir().join(format!(
            "altro-debounce-test-{}-{}",
            std::process::id(),
            super::unix_seconds()
        ));
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("altro-store.json");
        *lock(&state.0.store_path).unwrap() = Some(path.clone());

        let tab = state.create_tab().unwrap();
        let mut pending = lock(&state.0.pending).unwrap();
        let first = pending.save_at.unwrap();
        assert!(!pending.take_due(first - SAVE_DEBOUNCE).1);
        assert!(!path.exists());
        drop(pending);
        state.schedule_save();
        let mut pending = lock(&state.0.pending).unwrap();
        let due = pending.save_at.unwrap();
        assert!(due >= first);
        assert!(pending.take_due(due).1);
        assert!(pending.next_deadline().is_none());
        drop(pending);
        state.save_store().unwrap();
        let saved: PersistedStore =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(saved.tabs.len(), 1);
        assert_eq!(saved.tabs[0].id, tab.id);
        assert_eq!(saved.active_tab_id.as_deref(), Some(tab.id.as_str()));
        fs::remove_dir_all(&directory).ok();
    }

    #[test]
    fn tab_snapshot_requires_matching_records_and_history_range() {
        let state = AppState::new();
        let id = state.create_tab().unwrap().id;
        let url = "https://example.com/";
        state.apply_navigation(&id, url, false, false).unwrap();
        state.toggle_bookmark(&id).unwrap();
        let full = state.snapshot().unwrap();
        let cached = state.snapshot_for_tab(None, Some(full.records_revision)).unwrap();
        assert!(cached.history.is_empty() && cached.bookmarks.is_empty());
        state.set_favicon(&id, "data:image/png;base64,QUJD").unwrap();
        let changed = state.snapshot_for_tab(None, Some(full.records_revision)).unwrap();
        assert!(changed.bookmarks[0].favicon.is_some());
        state.set_title(&id, "New title").unwrap();
        let updated = state.snapshot_for_tab(None, Some(changed.records_revision)).unwrap();
        assert_eq!(updated.history[0].title, "New title");
        {
            let mut data = lock(&state.0.data).unwrap();
            for i in 0..super::RECENT_HISTORY {
                super::push_visit(&mut data, &format!("https://example.com/{i}"), "Page");
            }
        }
        let recent = state.snapshot().unwrap();
        assert_eq!(recent.history.len(), super::RECENT_HISTORY);
        lock(&state.0.data).unwrap().tabs[0].meta.url = "altro://history".into();
        let all = state.snapshot_for_tab(None, Some(recent.records_revision)).unwrap();
        assert_eq!(all.history.len(), super::RECENT_HISTORY + 1);
        state.create_tab().unwrap();
        let recent = state.snapshot_for_tab(None, Some(all.records_revision)).unwrap();
        assert_eq!(recent.history.len(), super::RECENT_HISTORY);
        state.clear_history().unwrap();
        assert_ne!(state.snapshot().unwrap().records_revision, recent.records_revision);
    }

    #[test]
    fn tab_snapshot_reuses_only_current_icon_cache() {
        let state = AppState::new();
        let tab = state.create_tab().unwrap();
        let before = state.snapshot().unwrap();
        state.apply_navigation(&tab.id, "https://example.com/", false, false).unwrap();
        state.set_favicon(&tab.id, "data:image/png;base64,QUJD").unwrap();
        let changed = state.snapshot_for_tab(Some(before.favicon_revision), None).unwrap();
        assert!(changed.favicons.contains_key("example.com"));
        let cached = state.snapshot_for_tab(Some(changed.favicon_revision), None).unwrap();
        assert!(cached.favicons.is_empty());
        assert_eq!(cached.favicon_revision, changed.favicon_revision);
        assert_eq!(state.snapshot().unwrap().favicons, changed.favicons);
    }

    #[test]
    fn download_failure_reason_survives_serialization() {
        let state = AppState::new();
        {
            let mut data = lock(&state.0.data).unwrap();
            data.downloads.push(test_download("old", "test.zip", "cancelled"));
            data.downloads.push(test_download("new", "test.zip", "active"));
        }
        state.apply_download_interrupted_by_path("test.zip", false, Some("antivirus")).unwrap();
        let items = state.snapshot().unwrap().downloads;
        assert_eq!(items[0].state, "cancelled");
        assert_eq!(items[1].state, "failed");
        let json = serde_json::to_value(&items[1]).unwrap();
        assert_eq!(json["failureReason"], "antivirus");
        let saved: DownloadEntry = serde_json::from_value(json).unwrap();
        assert_eq!(saved.failure_reason.as_deref(), Some("antivirus"));
    }

    #[test]
    #[ignore = "manual IPC payload benchmark"]
    fn measure_tab_snapshot() {
        let state = AppState::new();
        let tabs = [state.create_tab().unwrap(), state.create_tab().unwrap()];
        {
            let mut data = lock(&state.0.data).unwrap();
            for i in 0..128 {
                data.favicons.insert(format!("{i}.example"), "a".repeat(4096));
            }
        }
        for revision in [None, Some(state.snapshot().unwrap().favicon_revision)] {
            let start = Instant::now();
            let mut bytes = 0;
            for i in 0..50 {
                state.select_tab(&tabs[i % 2].id).unwrap();
                bytes += serde_json::to_vec(&state.snapshot_for_tab(revision, None).unwrap()).unwrap().len();
            }
            println!("revision={revision:?} bytes={} mean={:?}", bytes / 50, start.elapsed() / 50);
        }
    }

    #[test]
    fn selects_existing_tab() {
        let state = AppState::new();
        let a = state.create_tab().unwrap();
        let _b = state.create_tab().unwrap();
        assert!(state.select_tab(&a.id).unwrap());
        assert_eq!(
            state.snapshot().unwrap().active_tab_id.as_deref(),
            Some(a.id.as_str())
        );
    }

    #[test]
    #[cfg(windows)]
    fn only_current_navigation_finishes_the_loading_indicator() {
        let state = AppState::new();
        let id = state.create_tab().unwrap().id;
        let url = "https://example.com/";
        state.mark_loading(&id, true, url).unwrap();
        state.navigation_started(&id, 1).unwrap();
        state.navigation_started(&id, 2).unwrap();
        state.navigation_finished(&id, Some(1), "https://old.example/").unwrap();
        let tab = &state.snapshot().unwrap().tabs[0];
        assert!(tab.loading);
        assert_eq!(tab.url, url);
        state.navigation_finished(&id, Some(2), url).unwrap();
        assert!(!state.snapshot().unwrap().tabs[0].loading);
        state.navigation_started(&id, 3).unwrap();
        state.navigation_finished(&id, Some(3), "").unwrap();
        assert!(!state.snapshot().unwrap().tabs[0].loading);
    }

    #[test]
    #[cfg(windows)]
    fn stopped_navigation_restores_source_and_keeps_other_tabs_loading() {
        let state = AppState::new();
        let first = state.create_tab().unwrap().id;
        let second = state.create_tab().unwrap().id;
        let original = "https://example.com/";
        state.apply_navigation(&first, original, false, false).unwrap();
        state.set_favicon(&first, "data:image/png;base64,QUJD").unwrap();
        for id in [&first, &second] {
            state.mark_loading(id, true, "https://other.example/").unwrap();
            state.navigation_started(id, 7).unwrap();
        }
        state.navigation_finished(&first, None, original).unwrap();
        state.navigation_finished(&first, Some(7), "https://other.example/").unwrap();
        let snapshot = state.snapshot().unwrap();
        assert!(!snapshot.tabs[0].loading);
        assert_eq!(snapshot.tabs[0].url, original);
        assert!(snapshot.tabs[0].favicon.is_some());
        assert!(snapshot.tabs[1].loading);
        assert_eq!(snapshot.history.len(), 1);
    }

    #[test]
    fn www_alias_only_applies_to_the_host() {
        use super::same_bookmark_page;
        assert!(same_bookmark_page("https://www.example.org/x", "https://example.org/x"));
        assert!(!same_bookmark_page("http://www.example.org", "https://example.org"));
        assert!(!same_bookmark_page("https://a.org/?q=https://www.b.org", "https://a.org/?q=https://b.org"));
    }

    #[test]
    fn history_removal_keeps_other_visits_to_same_page() {
        let state = AppState::new();
        let id = state.create_tab().unwrap().id;
        for url in ["https://a.example/", "https://b.example/", "https://a.example/"] {
            state.apply_navigation(&id, url, false, false).unwrap();
        }
        let first = state.snapshot().unwrap().history[0].id.clone();
        state.remove_history_entry(&first).unwrap();
        let visits = state.snapshot().unwrap().history;
        assert_eq!(visits.len(), 2);
        assert_eq!(visits[1].url, "https://a.example/");
        assert_ne!(visits[1].id, first);
    }

    #[test]
    fn records_and_clears_history() {
        let state = AppState::new();
        let tab = state.create_tab().unwrap();
        state
            .apply_navigation(&tab.id, "https://example.com/", false, false)
            .unwrap();
        assert_eq!(state.snapshot().unwrap().history.len(), 1);
        state.clear_history().unwrap();
        assert!(state.snapshot().unwrap().history.is_empty());
    }

    #[test]
    fn navigation_records_actual_visits_and_flags() {
        let state = AppState::new();
        let tab = state.create_tab().unwrap();

        assert!(state
            .apply_navigation(&tab.id, "https://a.example/", true, false)
            .unwrap());
        assert!(state
            .apply_navigation(&tab.id, "https://b.example/", true, true)
            .unwrap());
        assert_eq!(state.snapshot().unwrap().history.len(), 2);

        // SourceChanged и HistoryChanged могут прийти для одного адреса.
        assert!(!state
            .apply_navigation(&tab.id, "https://b.example/", true, true)
            .unwrap());
        assert_eq!(state.snapshot().unwrap().history.len(), 2);

        assert!(state
            .apply_navigation(&tab.id, "https://a.example/", false, true)
            .unwrap());
        let snapshot = state.snapshot().unwrap();
        assert_eq!(snapshot.history.len(), 3);
        assert_eq!(snapshot.tabs[0].url, "https://a.example/");
        assert!(!snapshot.tabs[0].can_back);
        assert!(snapshot.tabs[0].can_forward);
    }

    #[test]
    fn suggestions_rank_domain_prefix_then_frequency_and_recency() {
        let state = AppState::new();
        let tab = state.create_tab().unwrap();

        // Домен с началом запроса и тремя визитами.
        for _ in 0..3 {
            state
                .apply_navigation(&tab.id, "https://chatgpt.com/", false, false)
                .unwrap();
        }
        // Домен с началом запроса, но одним визитом.
        state
            .apply_navigation(&tab.id, "https://chat.example.org/", false, false)
            .unwrap();
        // Совпадение по URL, не по началу домена: два визита.
        state
            .apply_navigation(&tab.id, "https://example.com/chat", false, false)
            .unwrap();
        state
            .apply_navigation(&tab.id, "https://example.com/chat", false, false)
            .unwrap();

        let found = state.suggest("chat", 6).unwrap();
        let urls = found
            .iter()
            .map(|item| item.url.as_str())
            .collect::<Vec<_>>();
        assert_eq!(urls[0], "https://chatgpt.com/");
        assert_eq!(urls[1], "https://chat.example.org/");
        assert_eq!(urls[2], "https://example.com/chat");
        assert!(found
            .iter()
            .all(|item| item.title.to_lowercase().contains("chat")
                || item.url.to_lowercase().contains("chat")));
        assert_eq!(found[0].visit_count, 3);
    }

    #[test]
    fn suggestions_include_bookmarks_and_stop_at_six() {
        let state = AppState::new();
        let tab = state.create_tab().unwrap();
        for index in 0..7 {
            state
                .apply_navigation(
                    &tab.id,
                    &format!("https://site{index}.example/"),
                    false,
                    false,
                )
                .unwrap();
        }
        state
            .save_bookmark(None, "Site bookmark", "https://bookmark.example/site")
            .unwrap();

        let found = state.suggest("site", 6).unwrap();
        assert_eq!(found.len(), 6);
        let all = state.suggest("site", usize::MAX).unwrap();
        for (item, expected) in found.iter().zip(all) {
            assert_eq!(item.url, expected.url);
        }
        let bookmarks = state.suggest("bookmark", 6).unwrap();
        assert_eq!(bookmarks.len(), 1);
        assert!(bookmarks[0].bookmark);
        assert!(state.suggest("", 6).unwrap().is_empty());
    }

    #[test]
    fn private_tabs_do_not_write_history_or_suggestions() {
        let state = AppState::new();
        let tab = state.create_private_tab().unwrap();
        assert!(tab.private);
        state
            .apply_navigation(&tab.id, "https://secret.example/", false, false)
            .unwrap();

        let snapshot = state.snapshot().unwrap();
        assert!(snapshot.history.is_empty());
        assert!(state.suggest("secret", 6).unwrap().is_empty());
    }

    #[test]
    fn back_and_forward_delegate_to_webview() {
        let state = AppState::new();
        let tab = state.create_tab().unwrap();
        // Без WebView команды безопасны и не ломают состояние.
        state.back(&tab.id).unwrap();
        state.forward(&tab.id).unwrap();
        assert_eq!(state.snapshot().unwrap().tabs[0].url, "altro://newtab");
    }

    #[test]
    fn save_store_writes_only_changed_snapshots() {
        let state = AppState::new();
        let tab = state.create_tab().unwrap();
        let directory = std::env::temp_dir().join(format!(
            "altro-store-test-{}-{}",
            std::process::id(),
            super::unix_seconds()
        ));
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("altro-store.json");
        *lock(&state.0.store_path).unwrap() = Some(path.clone());

        state
            .apply_navigation(&tab.id, "https://example.com/", false, false)
            .unwrap();
        state.save_store().unwrap();
        let first = fs::read_to_string(&path).unwrap();

        state.save_store().unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), first);
        assert!(!fs::read_dir(&directory)
            .unwrap()
            .filter_map(Result::ok)
            .any(|entry| entry.file_name().to_string_lossy().contains(".tmp")));

        state.clear_history().unwrap();
        assert_ne!(fs::read_to_string(&path).unwrap(), first);
        fs::remove_dir_all(&directory).ok();
    }

    #[test]
    fn corrupted_store_is_kept_as_backup() {
        let directory = std::env::temp_dir().join(format!(
            "altro-backup-test-{}-{}",
            std::process::id(),
            super::unix_seconds()
        ));
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("altro-store.json");
        fs::write(&path, "not json").unwrap();

        backup_corrupted_store(&path);

        assert!(!path.exists());
        assert!(fs::read_dir(&directory)
            .unwrap()
            .filter_map(Result::ok)
            .any(|entry| entry
                .file_name()
                .to_string_lossy()
                .starts_with("altro-store.corrupt-")));
        fs::remove_dir_all(&directory).ok();
    }

    #[test]
    fn downloads_with_same_url_are_distinguished_by_path() {
        let state = AppState::new();
        let url = "https://example.com/file.bin";
        {
            let mut data = lock(&state.0.data).unwrap();
            for (id, path) in [("d-1", "C:\\tmp\\one.bin"), ("d-2", "C:\\tmp\\two.bin")] {
                data.downloads.push(DownloadEntry {
                    id: id.into(),
                    tab_id: None,
                    file_name: Path::new(path)
                        .file_name()
                        .unwrap()
                        .to_string_lossy()
                        .into_owned(),
                    url: url.into(),
                    path: Some(path.into()),
                    state: "active".into(),
                    received_bytes: 0,
                    total_bytes: None,
                    progress: None,
                    speed: None,
                    can_resume: false,
                    failure_reason: None,
                    deleted: false,
                    started_at: 0,
                    finished_at: None,
                });
            }
        }

        state
            .apply_download_progress("C:\\tmp\\two.bin", url, 40, 100)
            .unwrap();
        state
            .apply_finish_download(
                url,
                "C:\\tmp\\one.bin",
                Some(Path::new("C:\\tmp\\one.bin")),
                true,
            )
            .unwrap();

        let snapshot = state.snapshot().unwrap();
        assert_eq!(snapshot.downloads[0].state, "completed");
        assert_eq!(snapshot.downloads[1].state, "active");
        assert_eq!(snapshot.downloads[1].received_bytes, 40);
        assert_eq!(snapshot.downloads[1].progress, Some(40.0));
    }

    #[test]
    fn failed_operation_finishes_only_its_own_same_url_download() {
        let state = AppState::new();
        let url = "https://example.com/install.exe";
        {
            let mut data = lock(&state.0.data).unwrap();
            for (id, path) in [
                ("d-1", "C:\\tmp\\a\\install.exe"),
                ("d-2", "C:\\tmp\\b\\install.exe"),
            ] {
                data.downloads.push(DownloadEntry {
                    id: id.into(),
                    tab_id: None,
                    file_name: "install.exe".into(),
                    url: url.into(),
                    path: Some(path.into()),
                    state: "active".into(),
                    received_bytes: 10,
                    total_bytes: None,
                    progress: None,
                    speed: None,
                    can_resume: false,
                    failure_reason: None,
                    deleted: false,
                    started_at: 0,
                    finished_at: None,
                });
            }
        }

        // wry отдаёт Finished { path: None, success: false } — завершаем по пути операции.
        assert!(state
            .apply_finish_download_by_path("C:\\tmp\\b\\install.exe", false)
            .unwrap());
        // Повторное событие StateChanged ничего не меняет.
        assert!(!state
            .apply_finish_download_by_path("C:\\tmp\\b\\install.exe", false)
            .unwrap());

        let snapshot = state.snapshot().unwrap();
        assert_eq!(snapshot.downloads[0].state, "active");
        assert_eq!(snapshot.downloads[0].finished_at, None);
        assert_eq!(snapshot.downloads[1].state, "failed");
        assert_eq!(snapshot.downloads[1].received_bytes, 10);
        assert!(snapshot.downloads[1].finished_at.is_some());
    }

    #[test]
    fn toggles_bookmark_for_active_tab() {
        let state = AppState::new();
        let tab = state.create_tab().unwrap();
        {
            let mut data = lock(&state.0.data).unwrap();
            let entry = data
                .tabs
                .iter_mut()
                .find(|item| item.meta.id == tab.id)
                .unwrap();
            entry.meta.url = "https://example.com/".into();
            entry.meta.title = "Example".into();
            entry.meta.favicon = Some("data:image/png;base64,AAAA".into());
        }
        assert!(state.toggle_bookmark(&tab.id).unwrap());
        let snapshot = state.snapshot().unwrap();
        assert_eq!(snapshot.bookmarks.len(), 1);
        assert_eq!(
            snapshot.bookmarks[0].favicon.as_deref(),
            Some("data:image/png;base64,AAAA")
        );
        assert!(!state.toggle_bookmark(&tab.id).unwrap());
        assert!(state.snapshot().unwrap().bookmarks.is_empty());
    }

    #[test]
    fn page_title_changes_preserve_bookmark_names() {
        let state = AppState::new();
        let tab = state.create_tab().unwrap();
        let url = "https://example.com/";
        {
            let mut data = lock(&state.0.data).unwrap();
            let entry = data.tabs.iter_mut().find(|t| t.meta.id == tab.id).unwrap();
            entry.meta.url = url.into();
        }
        state.set_title(&tab.id, "Example").unwrap();
        state.toggle_bookmark(&tab.id).unwrap();
        state.set_title(&tab.id, "Inbox").unwrap();
        let snapshot = state.snapshot().unwrap();
        assert_eq!(snapshot.bookmarks[0].title, "Example");
        let id = &snapshot.bookmarks[0].id;
        state.save_bookmark(Some(id), "Почта", url).unwrap();
        state.set_title(&tab.id, "(1) Inbox").unwrap();
        let snapshot = state.snapshot().unwrap();
        assert_eq!(snapshot.bookmarks[0].title, "Почта");
        assert!(snapshot.tabs.iter().any(|t| t.id == tab.id && t.title == "(1) Inbox"));
    }

    #[test]
    fn late_favicon_updates_existing_bookmark() {
        let state = AppState::new();
        let tab = state.create_tab().unwrap();
        {
            let mut data = lock(&state.0.data).unwrap();
            let entry = data
                .tabs
                .iter_mut()
                .find(|item| item.meta.id == tab.id)
                .unwrap();
            entry.meta.url = "https://example.com/".into();
            entry.meta.title = "Example".into();
        }
        state.toggle_bookmark(&tab.id).unwrap();
        assert_eq!(state.snapshot().unwrap().bookmarks[0].favicon, None);

        state
            .set_favicon(&tab.id, "data:image/png;base64,BBBB")
            .unwrap();
        assert_eq!(
            state.snapshot().unwrap().bookmarks[0].favicon.as_deref(),
            Some("data:image/png;base64,BBBB")
        );
    }

    #[test]
    fn bookmark_import_filters_and_deduplicates() {
        let state = AppState::new();
        let rows = vec![
            ("".to_owned(), "https://EXAMPLE.org".to_owned(), vec![]),
            ("Duplicate".to_owned(), "https://example.org/".to_owned(), vec![]),
            ("Unsafe".to_owned(), "javascript:void(0)".to_owned(), vec![]),
        ];
        assert_eq!(state.import_links(rows.clone(), false).unwrap(), 1);
        assert_eq!(state.import_links(rows, false).unwrap(), 0);
        assert_eq!(state.snapshot().unwrap().bookmarks[0].title, "example.org");
    }

    #[test]
    fn bookmark_save_normalizes_validates_and_persists() {
        let state = AppState::new();
        let directory = std::env::temp_dir().join(format!(
            "altro-bookmark-save-{}-{}",
            std::process::id(),
            super::unix_seconds()
        ));
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("altro-store.json");
        *lock(&state.0.store_path).unwrap() = Some(path.clone());

        let url = state
            .save_bookmark(None, "  ", " example.com/path ")
            .unwrap();
        assert_eq!(url, "https://example.com/path");
        let snapshot = state.snapshot().unwrap();
        assert_eq!(snapshot.bookmarks[0].title, "example.com");
        assert_eq!(snapshot.bookmarks[0].url, url);
        assert!(state
            .save_bookmark(None, "Дубль", "https://example.com/path")
            .is_err());
        assert!(state.save_bookmark(None, "Плохо", "file:///C:/x").is_err());

        let saved: PersistedStore =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(saved.bookmarks.len(), 1);
        assert_eq!(saved.bookmarks[0].url, url);

        let id = snapshot.bookmarks[0].id.clone();
        state
            .save_bookmark(Some(&id), "Новое", "https://other.example/")
            .unwrap();
        let after = state.snapshot().unwrap();
        assert_eq!(after.bookmarks[0].title, "Новое");
        assert!(after.bookmarks[0].favicon.is_none());

        state.remove_bookmark(&id).unwrap();
        assert!(state.snapshot().unwrap().bookmarks.is_empty());
        fs::remove_dir_all(&directory).ok();
    }

    #[test]
    fn weaker_icons_do_not_replace_saved_bookmark_icon() {
        let state = AppState::new();
        let url = state
            .save_bookmark(None, "Example", "https://example.com/")
            .unwrap();
        let small = FetchedIcon {
            data_url: "data:image/png;base64,QUJD".into(),
            width: Some(16),
            height: Some(16),
            quality: 16,
        };
        // Пустой закладке подходит любая безопасно полученная иконка.
        assert!(state.apply_bookmark_icon(&url, &small).unwrap());

        let large = FetchedIcon {
            data_url: "data:image/png;base64,REVG".into(),
            width: Some(180),
            height: Some(180),
            quality: 180,
        };
        assert!(state.apply_bookmark_icon(&url, &large).unwrap());
        assert_eq!(
            state.snapshot().unwrap().bookmarks[0].favicon.as_deref(),
            Some("data:image/png;base64,REVG")
        );
        assert!(!state.apply_bookmark_icon(&url, &small).unwrap());

        let svg = FetchedIcon {
            data_url: "data:image/svg+xml;base64,R0lGOD".into(),
            width: None,
            height: None,
            quality: 512,
        };
        assert!(state.apply_bookmark_icon(&url, &svg).unwrap());
        assert!(!state.apply_bookmark_icon(&url, &large).unwrap());
    }

    #[test]
    fn active_download_of_tab_blocks_its_sleep() {
        let state = AppState::new();
        let tab = state.create_tab().unwrap();
        {
            let mut data = lock(&state.0.data).unwrap();
            data.downloads.push(DownloadEntry {
                id: "d-1".into(),
                tab_id: Some(tab.id.clone()),
                file_name: "file.bin".into(),
                url: "https://example.com/file.bin".into(),
                path: Some("C:\\tmp\\file.bin".into()),
                state: "active".into(),
                received_bytes: 10,
                total_bytes: None,
                progress: None,
                speed: None,
                can_resume: false,
                failure_reason: None,
                deleted: false,
                started_at: 0,
                finished_at: None,
            });
        }

        let facts = state
            .sleep_facts(&tab.id, AudioState::Silent, FormState::Clean, true)
            .unwrap()
            .unwrap();
        assert!(facts.downloading);
        assert!(!facts.has_webview);
        assert_eq!(tab_sleep::decide(facts), tab_sleep::SleepAction::None);
    }

    #[test]
    fn old_downloads_without_tab_id_still_load() {
        let old = r#"{
            "id": "d-1",
            "fileName": "file.bin",
            "url": "https://example.com/file.bin",
            "path": "C:\\tmp\\file.bin",
            "state": "completed",
            "receivedBytes": 1,
            "totalBytes": 1,
            "progress": 100.0,
            "startedAt": 1,
            "finishedAt": 2
        }"#;
        let download: DownloadEntry = serde_json::from_str(old).unwrap();
        assert_eq!(download.tab_id, None);
        assert_eq!(download.speed, None);
        assert!(!download.can_resume);
        assert!(!download.deleted);
    }

    #[test]
    fn download_pause_resume_cancel_and_delete_update_only_their_record() {
        let state = AppState::new();
        {
            let mut data = lock(&state.0.data).unwrap();
            data.downloads
                .push(test_download("d-1", "C:\\tmp\\one.bin", "active"));
            data.downloads
                .push(test_download("d-2", "C:\\tmp\\two.bin", "completed"));
        }

        state.set_download_paused("d-1", true).unwrap();
        let snapshot = state.snapshot().unwrap();
        assert_eq!(snapshot.downloads[0].state, "paused");
        assert!(snapshot.downloads[0].can_resume);

        state.set_download_paused("d-1", false).unwrap();
        let snapshot = state.snapshot().unwrap();
        assert_eq!(snapshot.downloads[0].state, "active");
        assert!(!snapshot.downloads[0].can_resume);

        state.mark_download_cancelled("d-1").unwrap();
        state.mark_download_deleted("d-2").unwrap();
        let snapshot = state.snapshot().unwrap();
        assert_eq!(snapshot.downloads[0].state, "cancelled");
        assert!(snapshot.downloads[0].finished_at.is_some());
        assert!(snapshot.downloads[1].deleted);
        assert_eq!(snapshot.downloads[1].path, None);
        // Соседняя запись не должна менять состояние.
        assert_eq!(snapshot.downloads[1].state, "completed");
    }

    #[test]
    fn favicon_cache_is_shared_by_tabs_bookmarks_and_history() {
        let state = AppState::new();
        let tab = state.create_tab().unwrap();
        state
            .apply_navigation(&tab.id, "https://www.example.com/page", false, false)
            .unwrap();
        state
            .set_favicon(&tab.id, "data:image/png;base64,QUJD")
            .unwrap();

        let snapshot = state.snapshot().unwrap();
        assert_eq!(
            snapshot.favicons.get("example.com").map(String::as_str),
            Some("data:image/png;base64,QUJD")
        );
        assert_eq!(
            snapshot.tabs[0].favicon.as_deref(),
            Some("data:image/png;base64,QUJD")
        );
        assert!(snapshot
            .history
            .iter()
            .any(|entry| entry.url == "https://www.example.com/page"));

        // Новая закладка того же домена получает иконку из общего кэша.
        let url = state
            .save_bookmark(None, "Example", "https://example.com/other")
            .unwrap();
        assert_eq!(url, "https://example.com/other");
        let snapshot = state.snapshot().unwrap();
        assert_eq!(
            snapshot.bookmarks[0].favicon.as_deref(),
            Some("data:image/png;base64,QUJD")
        );
    }

    #[test]
    fn private_tabs_do_not_fill_the_favicon_cache() {
        let state = AppState::new();
        let tab = state.create_private_tab().unwrap();
        state
            .apply_navigation(&tab.id, "https://private.example/page", false, false)
            .unwrap();
        state
            .set_favicon(&tab.id, "data:image/png;base64,QUJD")
            .unwrap();

        let snapshot = state.snapshot().unwrap();
        assert!(!snapshot.favicons.contains_key("private.example"));
        assert_eq!(
            snapshot.tabs[0].favicon.as_deref(),
            Some("data:image/png;base64,QUJD")
        );
    }

    #[test]
    fn sleep_probe_and_suspend_flags_are_reset_safely() {
        let state = AppState::new();
        let tab = state.create_tab().unwrap();
        // Вторая вкладка активна, поэтому первая может спать.
        let other = state.create_tab().unwrap();
        assert_ne!(other.id, tab.id);
        {
            let mut data = lock(&state.0.data).unwrap();
            let entry = data
                .tabs
                .iter_mut()
                .find(|item| item.meta.id == tab.id)
                .unwrap();
            entry.hidden_since = Some(Instant::now() - tab_sleep::SLEEP_AFTER);
            entry.form_probe_pending = true;
        }

        state.finish_sleep_probe(&tab.id);
        {
            let data = lock(&state.0.data).unwrap();
            let entry = data
                .tabs
                .iter()
                .find(|item| item.meta.id == tab.id)
                .unwrap();
            assert!(!entry.form_probe_pending);
            assert!(entry.form_probed_at.is_some());
            assert!(!entry.suspended);
        }

        state.finish_suspend(&tab.id, true);
        {
            let data = lock(&state.0.data).unwrap();
            let entry = data
                .tabs
                .iter()
                .find(|item| item.meta.id == tab.id)
                .unwrap();
            assert!(entry.suspended);
        }
        // Без WebView тик ничего не делает и не паникует.
        state.sleep_tick();
    }
}
