use crate::{
    error::{AppError, AppResult},
    icon_fetch::{self, FetchedIcon},
    models::{Bookmark, BrowserSnapshot, DownloadEntry, HistoryEntry, TabMeta},
    tab_sleep::{self, AudioState, FormState, SleepFacts},
    url::{host_of_url, normalize_bookmark_url, normalize_input, NavTarget},
    webview_tweaks,
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, MutexGuard,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tauri::{
    webview::{DownloadEvent, NewWindowResponse, PageLoadEvent, WebviewBuilder},
    AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, Url, Webview, WebviewUrl, Window,
    WindowEvent, Wry,
};

const CHROME_H: f64 = 84.0;
const UPDATE_EVENT: &str = "tab://updated";
/// Хром receives shortcut names from tab WebViews, which have no IPC access.
pub const HOTKEY_EVENT: &str = "lumen://hotkey";
const HISTORY_LIMIT: usize = 500;
const DOWNLOAD_LIMIT: usize = 100;
const STORE_FILE: &str = "lumen-store.json";

struct BrowserTab {
    meta: TabMeta,
    webview: Option<Webview>,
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
            webview: None,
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
    fn key(value: &str) -> String {
        value.replacen("://www.", "://", 1)
    }
    key(a) == key(b)
}

/// Контентные WebView не должны попадать во внутренние страницы хрома.
fn is_allowed_navigation(url: &Url) -> bool {
    let host = url.host_str();
    url.scheme() != "tauri"
        && host != Some("tauri.localhost")
        && !(cfg!(dev) && host == Some("localhost") && url.port() == Some(1420))
}

/// `target="_blank"` и `window.open` превращаем в обычную вкладку только для веб-адресов.
fn is_allowed_new_window(url: &Url) -> bool {
    (url.scheme() == "http" || url.scheme() == "https") && is_allowed_navigation(url)
}

/// Добавляет визит, если это не повтор того же адреса подряд.
/// Возвращает `true`, когда история действительно изменилась.
fn push_visit(data: &mut Data, url: &str, title: &str) -> bool {
    if data.history.last().map(|entry| entry.url.as_str()) == Some(url) {
        if let Some(entry) = data.history.last_mut() {
            entry.visited_at = unix_seconds();
        }
        return false;
    }

    data.next_record_id += 1;
    data.history.push(HistoryEntry {
        id: format!("h-{}", data.next_record_id),
        title: title.to_string(),
        url: url.to_string(),
        visited_at: unix_seconds(),
    });
    if data.history.len() > HISTORY_LIMIT {
        data.history.remove(0);
    }
    true
}

struct Data {
    tabs: Vec<BrowserTab>,
    active_id: Option<String>,
    next_id: u64,
    history: Vec<HistoryEntry>,
    bookmarks: Vec<Bookmark>,
    downloads: Vec<DownloadEntry>,
    next_record_id: u64,
    next_download_id: u64,
}

/// Закреплённые вкладки восстанавливаются без WebView: страница грузится
/// только при первом выборе вкладки.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct PersistedPinnedTab {
    id: String,
    title: String,
    url: String,
    /// Отсутствует в старых store: иконки просто не будет до нового события.
    #[serde(default)]
    favicon: Option<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct PersistedStore {
    history: Vec<HistoryEntry>,
    bookmarks: Vec<Bookmark>,
    downloads: Vec<DownloadEntry>,
    next_record_id: u64,
    next_download_id: u64,
    /// Отсутствует в старых store — serde default оставляет историю и закладки.
    pinned_tabs: Vec<PersistedPinnedTab>,
}

struct Inner {
    data: Mutex<Data>,
    window: Mutex<Option<Window>>,
    chrome: Mutex<Option<Webview>>,
    store_path: Mutex<Option<PathBuf>>,
    /// Отдельный mutex: снимок и запись не должны перемешиваться.
    store_io: Mutex<()>,
    last_saved: Mutex<Option<String>>,
    emit_scheduled: AtomicBool,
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

/// Сохраняем нечитаемый store, чтобы пользователь не потерял историю.
fn backup_corrupted_store(path: &Path) {
    let name = format!(
        "lumen-store.corrupt-{}-{}.json",
        unix_seconds(),
        std::process::id()
    );
    let backup = path.with_file_name(name);
    if let Err(error) = fs::rename(path, &backup) {
        eprintln!(
            "lumen: could not back up {}: {error}",
            path.display()
        );
    }
}

impl Default for AppState {
    fn default() -> Self {
        Self(Arc::new(Inner {
            data: Mutex::new(Data {
                tabs: Vec::new(),
                active_id: None,
                next_id: 0,
                history: Vec::new(),
                bookmarks: Vec::new(),
                downloads: Vec::new(),
                next_record_id: 0,
                next_download_id: 0,
            }),
            window: Mutex::new(None),
            chrome: Mutex::new(None),
            store_path: Mutex::new(None),
            store_io: Mutex::new(()),
            last_saved: Mutex::new(None),
            emit_scheduled: AtomicBool::new(false),
        }))
    }
}

impl AppState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Загружает историю и закладки из каталога данных приложения.
    pub fn load(&self, app: &AppHandle) -> AppResult<()> {
        let directory = app.path().app_data_dir()?;
        fs::create_dir_all(&directory)?;
        let path = directory.join(STORE_FILE);

        let persisted = if path.exists() {
            match fs::read_to_string(&path)
                .ok()
                .and_then(|text| serde_json::from_str::<PersistedStore>(&text).ok())
            {
                Some(store) => store,
                None => {
                    eprintln!("lumen: ignoring corrupted store at {}", path.display());
                    backup_corrupted_store(&path);
                    PersistedStore::default()
                }
            }
        } else {
            PersistedStore::default()
        };

        self.apply_persisted(persisted)?;
        *lock(&self.0.store_path)? = Some(path);
        Ok(())
    }

    /// Разбор store вынесен отдельно, чтобы проверить чтение старого формата
    /// без реального AppHandle.
    fn apply_persisted(&self, persisted: PersistedStore) -> AppResult<()> {
        let next_id = persisted
            .pinned_tabs
            .iter()
            .filter_map(|tab| tab.id.strip_prefix("tab-")?.parse::<u64>().ok())
            .max()
            .unwrap_or(0);
        let tabs = persisted
            .pinned_tabs
            .into_iter()
            .map(|item| {
                BrowserTab::new(TabMeta {
                    id: item.id,
                    title: item.title,
                    url: item.url,
                    loading: false,
                    progress: 0.0,
                    favicon: item.favicon,
                    can_back: false,
                    can_forward: false,
                    pinned: true,
                })
            })
            .collect();

        let mut data = lock(&self.0.data)?;
        data.tabs = tabs;
        data.active_id = None;
        data.next_id = next_id;
        data.history = persisted.history;
        data.bookmarks = persisted.bookmarks;
        // Незавершённые загрузки после перезапуска уже неактуальны.
        data.downloads = persisted
            .downloads
            .into_iter()
            .map(|mut download| {
                if download.state == "active" {
                    download.state = "failed".into();
                    download.finished_at = Some(unix_seconds());
                }
                download
            })
            .collect();
        data.next_record_id = persisted.next_record_id;
        data.next_download_id = persisted.next_download_id;
        Ok(())
    }

    /// Привязывает окно и хром-WebView, синхронизирует bounds при ресайзе.
    pub fn attach(&self, window: Window, chrome: Webview) -> AppResult<()> {
        *lock(&self.0.window)? = Some(window.clone());
        *lock(&self.0.chrome)? = Some(chrome);

        let state = self.clone();
        let window_for_events = window.clone();
        window.on_window_event(move |event| {
            if matches!(event, &WindowEvent::Resized(_)) {
                if let Err(error) = state.sync_bounds(&window_for_events) {
                    eprintln!("lumen: resize sync failed: {error}");
                }
            }
        });

        self.sync_bounds(&window)?;
        self.start_sleep_timer();
        Ok(())
    }

    /// Фоновый поток только будит проверку; сам он не трогает COM.
    fn start_sleep_timer(&self) {
        let state = self.clone();
        let spawned = std::thread::Builder::new()
            .name("lumen-tab-sleep".into())
            .spawn(move || loop {
                std::thread::sleep(tab_sleep::TICK);
                state.sleep_tick();
            });
        if spawned.is_err() {
            eprintln!("lumen: could not start tab sleep timer");
        }
    }

    pub fn snapshot(&self) -> AppResult<BrowserSnapshot> {
        let data = lock(&self.0.data)?;
        Ok(BrowserSnapshot {
            tabs: data.tabs.iter().map(|tab| tab.meta.clone()).collect(),
            active_tab_id: data.active_id.clone(),
            history: data.history.clone(),
            bookmarks: data.bookmarks.clone(),
            downloads: data.downloads.clone(),
        })
    }

    pub fn create_tab(&self) -> AppResult<TabMeta> {
        let mut data = lock(&self.0.data)?;
        data.next_id += 1;
        let id = format!("tab-{}", data.next_id);
        let tab = BrowserTab::new(TabMeta::new_tab(id.clone()));
        data.tabs.push(tab);
        data.active_id = Some(id);
        let created = data.tabs.last().unwrap().meta.clone();
        drop(data);
        self.apply_visibility()?;
        Ok(created)
    }

    pub fn close_tab(&self, id: &str) -> AppResult<bool> {
        let (webview, was_pinned) = {
            let mut data = lock(&self.0.data)?;
            let Some(index) = data.tabs.iter().position(|tab| tab.meta.id == id) else {
                return Ok(false);
            };
            let tab = data.tabs.remove(index);
            let was_pinned = tab.meta.pinned;
            if data.active_id.as_deref() == Some(id) {
                data.active_id = data.tabs.last().map(|tab| tab.meta.id.clone());
            }
            (tab.webview, was_pinned)
        };

        if let Some(webview) = webview {
            webview.close()?;
        }
        self.apply_visibility()?;
        if was_pinned {
            self.save_store()?;
        }
        Ok(true)
    }

    /// Закрытие через крестик/Ctrl+W/меню может сделать активной закреплённую
    /// вкладку, восстановленную без WebView. Грузим только её.
    pub fn close_tab_loaded(&self, app: AppHandle, id: &str) -> AppResult<bool> {
        if !self.close_tab(id)? {
            return Ok(false);
        }
        let active = lock(&self.0.data)?.active_id.clone();
        if let Some(id) = active {
            self.load_pending_webview(app, &id)?;
        }
        Ok(true)
    }

    /// Ctrl+W и средний клик не должны закрывать закреплённую вкладку.
    pub fn close_unpinned_tab(&self, id: &str) -> AppResult<bool> {
        let pinned = lock(&self.0.data)?
            .tabs
            .iter()
            .find(|tab| tab.meta.id == id)
            .map(|tab| tab.meta.pinned)
            .unwrap_or(false);
        if pinned {
            return Ok(false);
        }
        self.close_tab(id)
    }

    /// Обычное закрытие, которое сразу загружает новую активную вкладку.
    pub fn close_unpinned_tab_loaded(&self, app: AppHandle, id: &str) -> AppResult<bool> {
        if !self.close_unpinned_tab(id)? {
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
        let index = {
            let data = lock(&self.0.data)?;
            let Some(index) = data.tabs.iter().position(|tab| tab.meta.id == id) else {
                return Ok(false);
            };
            if data.tabs[index].meta.pinned == pinned {
                return Ok(true);
            }
            index
        };

        let mut data = lock(&self.0.data)?;
        let mut tab = data.tabs.remove(index);
        tab.meta.pinned = pinned;
        let insert_at = if pinned {
            data.tabs
                .iter()
                .rposition(|item| item.meta.pinned)
                .map_or(0, |last| last + 1)
        } else {
            data.tabs
                .iter()
                .position(|item| !item.meta.pinned)
                .unwrap_or(data.tabs.len())
        };
        data.tabs.insert(insert_at, tab);
        drop(data);
        self.save_store()?;
        Ok(true)
    }

    /// Массовые закрытия не трогают закреплённые вкладки и оставляют активной
    /// ту, относительно которой считались «другие»/«справа».
    pub fn close_other_tabs(&self, id: &str) -> AppResult<bool> {
        let ids = {
            let data = lock(&self.0.data)?;
            if !data.tabs.iter().any(|tab| tab.meta.id == id) {
                return Ok(false);
            }
            data.tabs
                .iter()
                .filter(|tab| tab.meta.id != id && !tab.meta.pinned)
                .map(|tab| tab.meta.id.clone())
                .collect::<Vec<_>>()
        };
        self.close_keeping(id, ids)
    }

    pub fn close_tabs_to_right(&self, id: &str) -> AppResult<bool> {
        let ids = {
            let data = lock(&self.0.data)?;
            let Some(index) = data.tabs.iter().position(|tab| tab.meta.id == id) else {
                return Ok(false);
            };
            data.tabs[index + 1..]
                .iter()
                .filter(|tab| !tab.meta.pinned)
                .map(|tab| tab.meta.id.clone())
                .collect::<Vec<_>>()
        };
        self.close_keeping(id, ids)
    }

    fn close_keeping(&self, id: &str, ids: Vec<String>) -> AppResult<bool> {
        if ids.is_empty() {
            return Ok(false);
        }
        self.select_tab(id)?;
        for target in ids {
            self.close_tab(&target)?;
        }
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
        Ok(true)
    }

    pub fn navigate(&self, app: AppHandle, id: &str, input: &str) -> AppResult<()> {
        let target = normalize_input(input);

        {
            let mut data = lock(&self.0.data)?;
            if !data.tabs.iter().any(|tab| tab.meta.id == id) {
                return Ok(());
            }
            data.active_id = Some(id.to_string());
        }

        match target {
            NavTarget::Internal(page) => {
                let webview = {
                    let mut data = lock(&self.0.data)?;
                    let Some(tab) = data.tabs.iter_mut().find(|tab| tab.meta.id == id) else {
                        return Ok(());
                    };
                    let pinned = tab.meta.pinned;
                    tab.meta = match page {
                        "lumen://history" => TabMeta {
                            id: id.to_string(),
                            title: "История".into(),
                            url: page.into(),
                            loading: false,
                            progress: 0.0,
                            favicon: None,
                            can_back: false,
                            can_forward: false,
                            pinned,
                        },
                        "lumen://downloads" => TabMeta {
                            id: id.to_string(),
                            title: "Загрузки".into(),
                            url: page.into(),
                            loading: false,
                            progress: 0.0,
                            favicon: None,
                            can_back: false,
                            can_forward: false,
                            pinned,
                        },
                        "lumen://settings" => TabMeta {
                            id: id.to_string(),
                            title: "Настройки".into(),
                            url: page.into(),
                            loading: false,
                            progress: 0.0,
                            favicon: None,
                            can_back: false,
                            can_forward: false,
                            pinned,
                        },
                        _ => {
                            let mut meta = TabMeta::new_tab(id.to_string());
                            meta.pinned = pinned;
                            meta
                        }
                    };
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
                if self.ensure_webview(app.clone(), id, url.as_ref())? {
                    let mut data = lock(&self.0.data)?;
                    if let Some(tab) = data.tabs.iter_mut().find(|tab| tab.meta.id == id) {
                        tab.meta.url = url.to_string();
                        tab.meta.title = title_from_url(&url);
                        tab.meta.loading = true;
                        tab.meta.progress = 25.0;
                    }
                } else {
                    self.mark_loading(id, true, url.as_ref())?;
                    let webview = lock(&self.0.data)?
                        .tabs
                        .iter()
                        .find(|tab| tab.meta.id == id)
                        .and_then(|tab| tab.webview.clone());
                    if let Some(webview) = webview {
                        webview.navigate(url)?;
                    }
                }
            }
        }

        self.apply_visibility()?;
        Ok(())
    }

    /// Открывает адрес из `window.open` новой вкладкой.
    pub fn open_in_new_tab(&self, app: AppHandle, url: Url) -> AppResult<()> {
        let tab = self.create_tab()?;
        self.navigate(app.clone(), &tab.id, url.as_str())?;
        self.schedule_emit(app);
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
        let webview = lock(&self.0.data)?
            .tabs
            .iter()
            .find(|tab| tab.meta.id == id)
            .and_then(|tab| tab.webview.clone());
        if let Some(webview) = webview {
            webview.reload()?;
        }
        Ok(())
    }

    /// Нативный фокус хрому: действия из вкладки должны сразу попадать
    /// в omnibox или поле палитры, а не оставаться в странице.
    pub fn focus_chrome(&self) -> AppResult<()> {
        if let Some(chrome) = lock(&self.0.chrome)?.clone() {
            chrome.set_focus()?;
        }
        Ok(())
    }

    /// Возвращает нативный фокус активной вкладке после закрытия палитры.
    pub fn focus_active_tab(&self) -> AppResult<()> {
        let webview = {
            let data = lock(&self.0.data)?;
            let Some(id) = data.active_id.as_deref() else {
                return Ok(());
            };
            data.tabs
                .iter()
                .find(|tab| tab.meta.id == id)
                .and_then(|tab| tab.webview.clone())
        };
        if let Some(webview) = webview {
            webview.set_focus()?;
        }
        Ok(())
    }

    /// Поднимает хром над WebView вкладок: панели меню, палитры и загрузок
    /// оказываются поверх страницы, но сама страница остаётся видимой.
    pub fn show_overlay(&self) -> AppResult<()> {
        if let Some(chrome) = lock(&self.0.chrome)?.clone() {
            webview_tweaks::set_webview_zorder(&chrome, true);
        }
        Ok(())
    }

    /// Возвращает хром под WebView вкладок, чтобы страница снова получала клики.
    pub fn hide_overlay(&self) -> AppResult<()> {
        if let Some(chrome) = lock(&self.0.chrome)?.clone() {
            webview_tweaks::set_webview_zorder(&chrome, false);
        }
        Ok(())
    }

    pub fn clear_history(&self) -> AppResult<()> {
        lock(&self.0.data)?.history.clear();
        self.save_store()
    }

    pub fn clear_downloads(&self) -> AppResult<()> {
        lock(&self.0.data)?.downloads.clear();
        self.save_store()
    }

    pub fn remove_download(&self, id: &str) -> AppResult<()> {
        let mut data = lock(&self.0.data)?;
        data.downloads.retain(|download| download.id != id);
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

    /// Возвращает `true`, если закладка была добавлена, `false` — удалена.
    pub fn toggle_bookmark(&self, id: &str) -> AppResult<bool> {
        let (title, url, favicon) = {
            let data = lock(&self.0.data)?;
            let Some(tab) = data.tabs.iter().find(|tab| tab.meta.id == id) else {
                return Ok(false);
            };
            if tab.meta.url == "lumen://newtab" {
                return Ok(false);
            }
            (
                tab.meta.title.clone(),
                tab.meta.url.clone(),
                tab.meta.favicon.clone(),
            )
        };

        let added = {
            let mut data = lock(&self.0.data)?;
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
                    .any(|(other, bookmark)| other != index && bookmark.url == url)
                {
                    return Err(AppError::new("Такая закладка уже есть"));
                }
                let url_changed = data.bookmarks[index].url != url;
                let bookmark = &mut data.bookmarks[index];
                bookmark.title = if title.is_empty() {
                    host_of_url(&url)
                } else {
                    title.to_string()
                };
                // При смене адреса старая иконка уже не имеет отношения к сайту.
                if url_changed {
                    bookmark.url = url.clone();
                    bookmark.favicon = None;
                    bookmark.favicon_width = None;
                    bookmark.favicon_height = None;
                }
            } else {
                if data.bookmarks.iter().any(|bookmark| bookmark.url == url) {
                    return Err(AppError::new("Такая закладка уже есть"));
                }
                let favicon = data
                    .active_id
                    .as_deref()
                    .and_then(|active| data.tabs.iter().find(|tab| tab.meta.id == active))
                    .filter(|tab| tab.meta.url == url)
                    .and_then(|tab| tab.meta.favicon.clone());
                let (favicon_width, favicon_height) = favicon
                    .as_deref()
                    .and_then(icon_fetch::data_url_dimensions)
                    .unwrap_or((None, None));
                data.next_record_id += 1;
                let bookmark_id = format!("b-{}", data.next_record_id);
                data.bookmarks.push(Bookmark {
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

    pub fn remove_bookmark(&self, id: &str) -> AppResult<()> {
        {
            let mut data = lock(&self.0.data)?;
            let Some(index) = data.bookmarks.iter().position(|bookmark| bookmark.id == id) else {
                return Ok(());
            };
            data.bookmarks.remove(index);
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
                true
            }
        };
        if changed {
            self.save_store()?;
        }
        Ok(changed)
    }

    /// Обновляем маленькие иконки при следующем посещении сайта.
    pub fn maybe_refresh_bookmark_icon(&self, app: AppHandle, url: &str) {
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
            .name("lumen-icon".into())
            .spawn(move || {
                if let Some(icon) = icon_fetch::best_icon(&url) {
                    if state.apply_bookmark_icon(&url, &icon).unwrap_or(false) {
                        state.schedule_emit(app);
                    }
                }
            });
    }

    /// Сглаживает частые изменения: события летят пачкой через ~100 мс.
    pub fn schedule_emit(&self, app: AppHandle) {
        if self.0.emit_scheduled.swap(true, Ordering::AcqRel) {
            return;
        }

        let state = self.clone();
        let spawned = std::thread::Builder::new()
            .name("lumen-emit".into())
            .spawn(move || {
                std::thread::sleep(Duration::from_millis(100));
                // Сначала открываем окно для новой записи: изменения, сделанные
                // во время snapshot(), всё равно догонят следующим событием.
                state.0.emit_scheduled.store(false, Ordering::Release);
                if let Ok(snapshot) = state.snapshot() {
                    let _ = app.emit(UPDATE_EVENT, snapshot);
                }
            });

        if spawned.is_err() {
            self.0.emit_scheduled.store(false, Ordering::Release);
        }
    }

    /// Восстановленная закреплённая вкладка ждёт первого выбора: WebView
    /// создаём только тогда, когда пользователь реально открыл её.
    fn pending_webview_url(&self, id: &str) -> AppResult<Option<String>> {
        let data = lock(&self.0.data)?;
        let Some(tab) = data.tabs.iter().find(|tab| tab.meta.id == id) else {
            return Ok(None);
        };
        if tab.webview.is_none() && is_web_url(&tab.meta.url) {
            Ok(Some(tab.meta.url.clone()))
        } else {
            Ok(None)
        }
    }

    /// Создаёт WebView вкладки, если его ещё нет. Возвращает `true`, если создал.
    fn ensure_webview(&self, app: AppHandle, id: &str, url: &str) -> AppResult<bool> {
        let existing = lock(&self.0.data)?
            .tabs
            .iter()
            .find(|tab| tab.meta.id == id)
            .and_then(|tab| tab.webview.clone());
        if existing.is_some() {
            return Ok(false);
        }

        let parsed = Url::parse(url)
            .map_err(|error| AppError::new(format!("invalid URL: {error}")))?;
        let builder = self.webview_builder(app.clone(), id, &parsed);
        let window = self.window()?;
        let size: LogicalSize<f64> = window.inner_size()?.to_logical(window.scale_factor()?);
        let webview = window.add_child(
            builder,
            LogicalPosition::new(0., CHROME_H),
            LogicalSize::new(size.width.max(1.), (size.height - CHROME_H).max(1.)),
        )?;
        webview_tweaks::disable_browser_accelerators(&webview);
        webview_tweaks::track_accelerators(&webview, app.clone(), self.clone());
        webview_tweaks::track_navigation(&webview, self.clone(), app.clone(), id.to_string());
        webview_tweaks::track_download_progress(&webview, self.clone(), app.clone());
        webview_tweaks::track_favicon(&webview, self.clone(), app.clone(), id.to_string());

        let mut data = lock(&self.0.data)?;
        let active = data.active_id.as_deref() == Some(id);
        if let Some(tab) = data.tabs.iter_mut().find(|tab| tab.meta.id == id) {
            tab.webview = Some(webview);
            tab.meta.loading = true;
            tab.meta.progress = 25.0;
            tab.suspended = false;
            tab.form_probe_pending = false;
            tab.form_probed_at = None;
            tab.hidden_since = if active { None } else { Some(Instant::now()) };
            return Ok(true);
        }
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
    fn load_pending_webview(&self, app: AppHandle, id: &str) -> AppResult<()> {
        if let Some(url) = self.pending_webview_url(id)? {
            self.ensure_webview(app, id, &url)?;
            self.apply_visibility()?;
        }
        Ok(())
    }

    fn webview_builder(&self, app: AppHandle, id: &str, url: &Url) -> WebviewBuilder<Wry> {
        let load_state = self.clone();
        let load_app = app.clone();
        let load_id = id.to_string();

        let download_state = self.clone();
        let download_app = app.clone();
        let download_tab = id.to_string();

        let new_window_state = self.clone();
        let new_window_app = app.clone();

        let title_state = self.clone();
        let title_app = app;
        let title_id = id.to_string();

        WebviewBuilder::new(id.to_string(), WebviewUrl::External(url.clone()))
            .on_navigation(is_allowed_navigation)
            // wry 0.57.4 не пробрасывает IsUserInitiated в NewWindowFeatures,
            // поэтому отфильтровать popup без жеста пользователя здесь нельзя.
            .on_new_window(move |url, _features| {
                if is_allowed_new_window(&url) {
                    let state = new_window_state.clone();
                    let app = new_window_app.clone();
                    let app_for_tab = app.clone();
                    // Не создаём WebView внутри COM-события: это ведёт к deadlock.
                    let _ = app.run_on_main_thread(move || {
                        let _ = state.open_in_new_tab(app_for_tab, url);
                    });
                }
                // Окно не нужно: вкладку открываем сами, остальное запрещено.
                NewWindowResponse::Deny
            })
            .focused(false)
            .on_page_load(move |webview, payload| {
                match payload.event() {
                    PageLoadEvent::Started => {
                        let _ = load_state.mark_loading(&load_id, true, payload.url().as_str());
                    }
                    PageLoadEvent::Finished => {
                        let loaded_url = webview
                            .url()
                            .map(|url| url.to_string())
                            .unwrap_or_else(|_| payload.url().to_string());
                        let _ = load_state.mark_loading(&load_id, false, &loaded_url);
                    }
                }
                load_state.schedule_emit(load_app.clone());
            })
            .on_document_title_changed(move |_webview, title| {
                let _ = title_state.set_title(&title_id, &title);
                title_state.schedule_emit(title_app.clone());
            })
            .on_download(move |_webview, event| {
                match event {
                    DownloadEvent::Requested { url, destination } => {
                        let _ = download_state.start_download(
                            download_app.clone(),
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
                            download_app.clone(),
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
        if let Some(tab) = data.tabs.iter_mut().find(|tab| tab.meta.id == id) {
            tab.meta.loading = loading;
            tab.meta.progress = if loading { 25.0 } else { 0.0 };
            // Закреплённая иконка хранится в store: временный сброс во время
            // загрузки не должен стирать последнюю сохранённую иконку.
            if loading && !tab.meta.pinned {
                tab.meta.favicon = None;
            }
            if url.starts_with("http://") || url.starts_with("https://") {
                tab.meta.url = url.to_string();
            }
        }
        Ok(())
    }

    /// Регистрирует загрузку, запрошенную страницей. путь берём из WebView2 —
    /// он уже содержит место по умолчанию (обычно папка «Загрузки»).
    fn start_download(
        &self,
        app: AppHandle,
        tab_id: &str,
        url: &str,
        destination: &Path,
    ) -> AppResult<()> {
        let file_name = file_name_for(url, destination);
        let destination = destination.to_path_buf();

        let (id, path) = {
            let mut data = lock(&self.0.data)?;
            data.next_download_id += 1;
            let id = format!("d-{}", data.next_download_id);
            let path = destination.to_string_lossy().into_owned();
            data.downloads.push(DownloadEntry {
                id: id.clone(),
                tab_id: Some(tab_id.to_string()),
                file_name,
                url: url.to_string(),
                path: Some(path.clone()),
                state: "active".into(),
                received_bytes: 0,
                total_bytes: None,
                progress: None,
                started_at: unix_seconds(),
                finished_at: None,
            });
            if data.downloads.len() > DOWNLOAD_LIMIT {
                data.downloads.remove(0);
            }
            (id, destination)
        };

        self.poll_download_bytes(app.clone(), id, path)?;
        self.schedule_emit(app);
        self.save_store()
    }

    /// Ищет загрузку по пути из WebView2. URL может повторяться, поэтому
    /// он используется только как запасной ключ, когда активна одна загрузка.
    fn download_index(data: &Data, path: &str, url: &str) -> Option<usize> {
        if !path.is_empty() {
            if let Some(index) = data.downloads.iter().rposition(|item| {
                item.state == "active" && item.path.as_deref() == Some(path)
            }) {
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
        app: AppHandle,
        path: &str,
        url: &str,
        received: u64,
        total: i64,
    ) -> AppResult<()> {
        if self.apply_download_progress(path, url, received, total)? {
            // Не пишем store на каждое событие байтов: финальное состояние сохраняет finish_download.
            self.schedule_emit(app);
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
        let item = &mut data.downloads[index];
        item.received_bytes = received;
        item.total_bytes = total;
        item.progress =
            total.map(|value| (received as f64 / value as f64 * 100.).min(100.) as f32);
        Ok(true)
    }

    /// Запасной вариант: читаем размер уже пишущегося файла, если WebView2
    /// не сообщил общий объём (например, сервер не прислал Content-Length).
    fn poll_download_bytes(&self, app: AppHandle, id: String, path: PathBuf) -> AppResult<()> {
        let state = self.clone();
        std::thread::Builder::new()
            .name("lumen-download".into())
            .spawn(move || loop {
                std::thread::sleep(Duration::from_millis(250));

                let active = lock(&state.0.data)
                    .map(|data| {
                        data.downloads
                            .iter()
                            .any(|item| item.id == id && item.state == "active")
                    })
                    .unwrap_or(false);
                if !active {
                    break;
                }

                let bytes = fs::metadata(&path).map(|info| info.len()).unwrap_or(0);
                let changed = match lock(&state.0.data) {
                    Ok(mut data) => {
                        if let Some(item) = data
                            .downloads
                            .iter_mut()
                            .find(|item| item.id == id && item.state == "active")
                            .filter(|item| {
                                item.total_bytes.is_none() && item.received_bytes != bytes
                            })
                        {
                            item.received_bytes = bytes;
                            true
                        } else {
                            false
                        }
                    }
                    Err(_) => false,
                };
                if changed {
                    state.schedule_emit(app.clone());
                }
            })?;
        Ok(())
    }

    #[cfg_attr(windows, allow(dead_code))]
    fn finish_download(
        &self,
        app: AppHandle,
        url: &str,
        path: Option<&Path>,
        success: bool,
    ) -> AppResult<()> {
        let path_buf = path.map(|value| value.to_path_buf());
        let path = path
            .map(|value| value.to_string_lossy().into_owned())
            .unwrap_or_default();
        if self.apply_finish_download(url, &path, path_buf.as_deref(), success)? {
            self.schedule_emit(app);
            self.save_store()?;
        }
        Ok(())
    }

    /// Финал конкретной операции WebView2: wry при неудаче отдаёт `path=None`,
    /// поэтому путь и успех берём из самой `DownloadOperation`.
    pub fn finish_download_operation(
        &self,
        app: AppHandle,
        path: &str,
        success: bool,
    ) -> AppResult<()> {
        if self.apply_finish_download_by_path(path, success)? {
            self.schedule_emit(app);
            self.save_store()?;
        }
        Ok(())
    }

    fn apply_finish_download_by_path(&self, path: &str, success: bool) -> AppResult<bool> {
        if path.is_empty() {
            return Ok(false);
        }
        let mut data = lock(&self.0.data)?;
        let Some(item) = data
            .downloads
            .iter_mut()
            .rev()
            .find(|item| item.state == "active" && item.path.as_deref() == Some(path))
        else {
            return Ok(false);
        };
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
        }
        Ok(true)
    }

    #[cfg_attr(windows, allow(dead_code))]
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
        app: AppHandle,
        id: &str,
        url: &str,
        can_back: bool,
        can_forward: bool,
    ) -> AppResult<()> {
        let visited = self.apply_navigation(id, url, can_back, can_forward)?;
        if is_web_url(url) {
            self.maybe_refresh_bookmark_icon(app.clone(), url);
        }
        self.schedule_emit(app);
        if visited {
            self.save_store()?;
        }
        Ok(())
    }

    fn apply_navigation(
        &self,
        id: &str,
        url: &str,
        can_back: bool,
        can_forward: bool,
    ) -> AppResult<bool> {
        let (title, url_changed) = {
            let mut data = lock(&self.0.data)?;
            let Some(tab) = data.tabs.iter_mut().find(|tab| tab.meta.id == id) else {
                return Ok(false);
            };
            tab.meta.can_back = can_back;
            tab.meta.can_forward = can_forward;
            if !is_web_url(url) {
                return Ok(false);
            }
            let url_changed = tab.meta.url != url;
            if url_changed {
                tab.meta.title = Url::parse(url)
                    .map(|parsed| title_from_url(&parsed))
                    .unwrap_or_else(|_| "Загрузка…".into());
                tab.meta.url = url.to_string();
            }
            (tab.meta.title.clone(), url_changed)
        };

        if url_changed {
            self.save_store()?;
        }

        let mut data = lock(&self.0.data)?;
        Ok(push_visit(&mut data, url, &title))
    }

    /// Принимает PNG иконки сайта от WebView2 уже в виде data: URL.
    pub fn set_favicon(&self, id: &str, data_url: &str) -> AppResult<()> {
        let (bookmark_changed, pinned_changed) = {
            let mut data = lock(&self.0.data)?;
            let Some(tab) = data.tabs.iter_mut().find(|tab| tab.meta.id == id) else {
                return Ok(());
            };
            let previous = tab.meta.favicon.clone();
            tab.meta.favicon = Some(data_url.to_string());
            let url = tab.meta.url.clone();
            let pinned = tab.meta.pinned;
            let pinned_changed = pinned && previous.as_deref() != Some(data_url);

            // Иконка может прийти уже после Ctrl+D — обновляем и закладку,
            // но не затираем более качественную, найденную на сайте.
            let mut bookmark_changed = false;
            if let Some(bookmark) = data.bookmarks.iter_mut().find(|item| item.url == url) {
                let dimensions = icon_fetch::data_url_dimensions(data_url);
                let incoming_quality = dimensions
                    .and_then(|(width, height)| width.zip(height))
                    .map(|(width, height)| width.max(height))
                    .unwrap_or(16);
                if bookmark.favicon.is_none() || incoming_quality > bookmark_quality(bookmark) {
                    bookmark.favicon = Some(data_url.to_string());
                    bookmark.favicon_width = dimensions.and_then(|(width, _)| width);
                    bookmark.favicon_height = dimensions.and_then(|(_, height)| height);
                    bookmark_changed = true;
                }
            }
            (bookmark_changed, pinned_changed)
        };
        if bookmark_changed || pinned_changed {
            self.save_store()?;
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
            tab.meta.title = title.to_string();
            let url = tab.meta.url.clone();

            if let Some(entry) = data.history.iter_mut().rev().find(|entry| entry.url == url) {
                entry.title = title.to_string();
            }
            if let Some(bookmark) = data.bookmarks.iter_mut().find(|item| item.url == url) {
                bookmark.title = title.to_string();
            }
        }
        self.save_store()
    }

    fn save_store(&self) -> AppResult<()> {
        let path = match lock(&self.0.store_path)?.clone() {
            Some(path) => path,
            None => return Ok(()),
        };

        // Сериализуем запись: снимок берётся внутри блокировки, поэтому более
        // ранняя сохранённая версия не сможет перезаписать более новую.
        let _write = lock(&self.0.store_io)?;
        let json = {
            let data = lock(&self.0.data)?;
            serde_json::to_string_pretty(&PersistedStore {
                history: data.history.clone(),
                bookmarks: data.bookmarks.clone(),
                downloads: data.downloads.clone(),
                next_record_id: data.next_record_id,
                next_download_id: data.next_download_id,
                pinned_tabs: data
                    .tabs
                    .iter()
                    .filter(|tab| tab.meta.pinned)
                    .map(|tab| PersistedPinnedTab {
                        id: tab.meta.id.clone(),
                        title: tab.meta.title.clone(),
                        url: tab.meta.url.clone(),
                        favicon: tab.meta.favicon.clone(),
                    })
                    .collect(),
            })?
        };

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
        fs::rename(&temporary, &path)?;
        *lock(&self.0.last_saved)? = Some(json);
        Ok(())
    }

    fn window(&self) -> AppResult<Window> {
        lock(&self.0.window)?
            .clone()
            .ok_or_else(|| AppError::new("browser window is not attached"))
    }

    fn apply_visibility(&self) -> AppResult<()> {
        let items = {
            let mut data = lock(&self.0.data)?;
            let active_id = data.active_id.clone();
            let mut items = Vec::with_capacity(data.tabs.len());
            for tab in data.tabs.iter_mut() {
                let is_active = Some(&tab.meta.id) == active_id.as_ref();
                let mut wake = false;
                if is_active {
                    tab.hidden_since = None;
                    if tab.suspended {
                        tab.suspended = false;
                        wake = true;
                    }
                } else if tab.webview.is_some() && tab.hidden_since.is_none() {
                    tab.hidden_since = Some(Instant::now());
                }
                if let Some(webview) = tab.webview.clone() {
                    items.push((tab.meta.id.clone(), webview, is_active, wake));
                }
            }
            items
        };

        let active_has_webview = items.iter().any(|(_, _, is_active, _)| *is_active);

        for (_, webview, is_active, wake) in items {
            if is_active {
                webview.show()?;
                webview.set_focus()?;
                if wake {
                    // Не даём ошибке Resume сломать переключение вкладок:
                    // show() и сам по себе будит WebView2.
                    webview_tweaks::resume(&webview);
                }
            } else {
                webview.hide()?;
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
                let Some(webview) = tab.webview.clone() else {
                    continue;
                };
                if Some(&tab.meta.id) == active_id.as_ref()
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
                candidates.push((tab.meta.id.clone(), webview));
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
        let wake = {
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
            let became_active =
                active_id.as_deref() == Some(id) || tab.hidden_since.is_none();
            if suspended {
                if became_active {
                    tab.webview.clone()
                } else {
                    tab.suspended = true;
                    None
                }
            } else {
                None
            }
        };
        if let Some(webview) = wake {
            webview_tweaks::resume(&webview);
        }
    }

    fn sync_bounds(&self, window: &Window) -> AppResult<()> {
        let size: LogicalSize<f64> = window.inner_size()?.to_logical(window.scale_factor()?);
        let width = size.width.max(1.);
        let content_height = (size.height - CHROME_H).max(1.);

        if let Some(chrome) = lock(&self.0.chrome)?.clone() {
            chrome.set_position(LogicalPosition::new(0., 0.))?;
            chrome.set_size(LogicalSize::new(width, size.height.max(1.)))?;
        }

        let webviews = lock(&self.0.data)?
            .tabs
            .iter()
            .filter_map(|tab| tab.webview.clone())
            .collect::<Vec<_>>();

        for webview in webviews {
            webview.set_position(LogicalPosition::new(0., CHROME_H))?;
            webview.set_size(LogicalSize::new(width, content_height))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{
        backup_corrupted_store, is_allowed_navigation, is_allowed_new_window, lock, AppState,
        DownloadEntry, PersistedStore,
    };
    use crate::{
        icon_fetch::FetchedIcon,
        tab_sleep::{self, AudioState, FormState},
    };
    use std::{fs, path::Path, time::Instant};
    use tauri::Url;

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
        assert!(state.close_tab(&a.id).unwrap());
        assert!(!state.close_tab(&a.id).unwrap());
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
        assert!(!state.close_unpinned_tab(&pinned.id).unwrap());
        assert_eq!(state.snapshot().unwrap().tabs.len(), 1);
        assert!(state.close_tab(&pinned.id).unwrap());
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

        assert!(state.close_tab(&active.id).unwrap());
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
    fn pinned_tab_navigation_is_saved_with_title_and_url() {
        let state = AppState::new();
        let tab = state.create_tab().unwrap();
        state.set_pinned(&tab.id, true).unwrap();
        state
            .apply_navigation(&tab.id, "https://example.com/", false, false)
            .unwrap();
        state.set_title(&tab.id, "Example").unwrap();

        let directory = std::env::temp_dir().join(format!(
            "lumen-pinned-test-{}-{}",
            std::process::id(),
            super::unix_seconds()
        ));
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("lumen-store.json");
        *lock(&state.0.store_path).unwrap() = Some(path.clone());
        state.save_store().unwrap();

        let text = fs::read_to_string(&path).unwrap();
        let saved: PersistedStore = serde_json::from_str(&text).unwrap();
        assert_eq!(saved.pinned_tabs.len(), 1);
        assert_eq!(saved.pinned_tabs[0].id, tab.id);
        assert_eq!(saved.pinned_tabs[0].title, "Example");
        assert_eq!(saved.pinned_tabs[0].url, "https://example.com/");

        // Закрытие через меню должно сразу убрать вкладку из сохранённого порядка.
        state.close_tab(&tab.id).unwrap();
        let saved: PersistedStore =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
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
            "lumen-pinned-icon-test-{}-{}",
            std::process::id(),
            super::unix_seconds()
        ));
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("lumen-store.json");
        *lock(&state.0.store_path).unwrap() = Some(path.clone());
        state.set_favicon(&tab.id, ICON).unwrap();

        let saved: PersistedStore = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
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
            "lumen-loading-icon-test-{}-{}",
            std::process::id(),
            super::unix_seconds()
        ));
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("lumen-store.json");
        *lock(&state.0.store_path).unwrap() = Some(path.clone());
        state.set_favicon(&tab.id, ICON).unwrap();
        state
            .mark_loading(&tab.id, true, "https://example.com/")
            .unwrap();

        assert_eq!(
            state.snapshot().unwrap().tabs[0].favicon.as_deref(),
            Some(ICON)
        );
        let saved: PersistedStore = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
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
    fn back_and_forward_delegate_to_webview() {
        let state = AppState::new();
        let tab = state.create_tab().unwrap();
        // Без WebView команды безопасны и не ломают состояние.
        state.back(&tab.id).unwrap();
        state.forward(&tab.id).unwrap();
        assert_eq!(state.snapshot().unwrap().tabs[0].url, "lumen://newtab");
    }

    #[test]
    fn save_store_writes_only_changed_snapshots() {
        let state = AppState::new();
        let tab = state.create_tab().unwrap();
        let directory = std::env::temp_dir().join(format!(
            "lumen-store-test-{}-{}",
            std::process::id(),
            super::unix_seconds()
        ));
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("lumen-store.json");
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
            "lumen-backup-test-{}-{}",
            std::process::id(),
            super::unix_seconds()
        ));
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("lumen-store.json");
        fs::write(&path, "not json").unwrap();

        backup_corrupted_store(&path);

        assert!(!path.exists());
        assert!(fs::read_dir(&directory)
            .unwrap()
            .filter_map(Result::ok)
            .any(|entry| entry
                .file_name()
                .to_string_lossy()
                .starts_with("lumen-store.corrupt-")));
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
    fn bookmark_save_normalizes_validates_and_persists() {
        let state = AppState::new();
        let directory = std::env::temp_dir().join(format!(
            "lumen-bookmark-save-{}-{}",
            std::process::id(),
            super::unix_seconds()
        ));
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("lumen-store.json");
        *lock(&state.0.store_path).unwrap() = Some(path.clone());

        let url = state.save_bookmark(None, "  ", " example.com/path ").unwrap();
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
