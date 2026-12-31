use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Полное состояние браузера, которым хром синхронизируется с Rust.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserSnapshot {
    pub sequence: u64,
    pub ask_download_location: bool,
    pub download_folder: Option<String>,
    pub system_download_folder: Option<String>,
    pub search_engine: SearchEngine,
    pub history_total: usize,
    pub records_revision: u64,
    pub extension_names: Vec<String>,
    pub tabs: Vec<TabMeta>,
    pub active_tab_id: Option<String>,
    pub history: Vec<HistoryEntry>,
    pub bookmarks: Vec<Bookmark>,
    pub downloads: Vec<DownloadEntry>,
    /// Общий кэш иконок по домену (без `www.`): `site.com` → data: URL.
    /// По нему рисуются иконки в истории; вкладки и закладки берут его как fallback.
    pub favicon_revision: u64,
    pub favicons: HashMap<String, String>,
}

/// Частые события загрузок обходятся без истории и кэша иконок.
#[derive(Clone, Serialize)]
pub struct DownloadSnapshot {
    pub sequence: u64,
    pub downloads: Vec<DownloadEntry>,
}

/// То, что хром-WebView знает о вкладке.
/// Настоящие WebView-хендлы живут только в Rust.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TabMeta {
    pub id: String,
    pub title: String,
    pub url: String,
    pub loading: bool,
    /// Иконка сайта из WebView2 в виде data: URL. `None` — пока не получена.
    pub favicon: Option<String>,
    /// Доступность кнопок «назад»/«вперёд» приходит из журнала в Rust.
    pub can_back: bool,
    pub can_forward: bool,
    /// Закреплённые вкладки всегда идут слева и не закрываются хоткеями.
    pub pinned: bool,
    /// Приватные вкладки не попадают в сохранённую сессию.
    #[serde(default)]
    pub private: bool,
    /// Host errors only. HTTP responses and TLS interstitials stay in WebView2.
    pub load_error: Option<String>,
}

fn one_visit() -> u64 {
    1
}

/// Запись истории посещений. Сохраняется в JSON рядом с данными приложения.
/// `visited_at` — время последнего визита, `visit_count` — сколько раз открывали.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntry {
    pub id: String,
    pub title: String,
    pub url: String,
    pub visited_at: u64,
    /// В старых store этого поля нет: считаем такой визит одним.
    #[serde(default = "one_visit")]
    pub visit_count: u64,
}

/// Подсказка адресной строки: история и закладки, сведённые по URL.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Suggestion {
    pub url: String,
    pub title: String,
    /// Домен без `www.`: по нему считается приоритет начала домена.
    pub host: String,
    pub visit_count: u64,
    pub last_visit: u64,
    /// URL сохранён в закладках — в списке показываем звезду.
    pub bookmark: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bookmark {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub folder: Vec<String>,
    pub id: String,
    pub title: String,
    pub url: String,
    /// Локальный data: URL лучшей найденной иконки. Старые записи читаются как `None`.
    #[serde(default)]
    pub favicon: Option<String>,
    /// Натуральный размер иконки: маленькую не растягиваем в интерфейсе.
    #[serde(default)]
    pub favicon_width: Option<u32>,
    #[serde(default)]
    pub favicon_height: Option<u32>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SearchEngine {
    #[default]
    Google,
    Bing,
    Yandex,
    DuckDuckGo,
    Brave,
    Yahoo,
    Ecosia,
}

/// Загрузка, которую видит хром. Процент приходит из WebView2;
/// опрос файла остаётся запасным вариантом, когда размер неизвестен.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadEntry {
    pub id: String,
    /// Вкладка, из которой началась загрузка. `None` у старых записей и
    /// загрузок хрома; нужен, чтобы не усыплять вкладку с активной загрузкой.
    #[serde(default)]
    pub tab_id: Option<String>,
    pub file_name: String,
    pub url: String,
    /// Куда WebView2 положил (или собирается положить) файл.
    pub path: Option<String>,
    /// active | paused | completed | failed | cancelled.
    pub state: String,
    pub received_bytes: u64,
    /// Общий размер из WebView2. `None` — сервер не прислал Content-Length.
    pub total_bytes: Option<u64>,
    /// 0..100, если `total_bytes` известен.
    pub progress: Option<f32>,
    /// Текущая скорость в байтах в секунду. `None` — загрузка стоит или завершена.
    #[serde(default)]
    pub speed: Option<u64>,
    /// WebView2 разрешает продолжить прерванную загрузку.
    #[serde(default)]
    pub can_resume: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure_reason: Option<String>,
    /// Файл уже удалён с устройства (в корзину) после завершения.
    #[serde(default)]
    pub deleted: bool,
    pub started_at: u64,
    pub finished_at: Option<u64>,
}

impl DownloadEntry {
    pub fn controllable(&self) -> bool {
        matches!(self.state.as_str(), "active" | "paused")
            || (self.state == "failed" && self.can_resume)
    }
}

impl TabMeta {
    pub fn new_tab(id: String) -> Self {
        Self {
            id,
            title: "Новая вкладка".into(),
            url: "altro://newtab".into(),
            loading: false,
            favicon: None,
            can_back: false,
            can_forward: false,
            pinned: false,
            private: false,
            load_error: None,
        }
    }
}
