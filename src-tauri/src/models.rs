use serde::{Deserialize, Serialize};

/// Полное состояние браузера, которым хром синхронизируется с Rust.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserSnapshot {
    pub tabs: Vec<TabMeta>,
    pub active_tab_id: Option<String>,
    pub history: Vec<HistoryEntry>,
    pub bookmarks: Vec<Bookmark>,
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
    pub progress: f32,
    /// Иконка сайта из WebView2 в виде data: URL. `None` — пока не получена.
    pub favicon: Option<String>,
    /// Доступность кнопок «назад»/«вперёд» приходит из журнала в Rust.
    pub can_back: bool,
    pub can_forward: bool,
    /// Закреплённые вкладки всегда идут слева и не закрываются хоткеями.
    pub pinned: bool,
}

/// Запись истории посещений. Сохраняется в JSON рядом с данными приложения.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntry {
    pub id: String,
    pub title: String,
    pub url: String,
    pub visited_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bookmark {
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
    /// active | completed | failed.
    pub state: String,
    pub received_bytes: u64,
    /// Общий размер из WebView2. `None` — сервер не прислал Content-Length.
    pub total_bytes: Option<u64>,
    /// 0..100, если `total_bytes` известен.
    pub progress: Option<f32>,
    pub started_at: u64,
    pub finished_at: Option<u64>,
}

impl TabMeta {
    pub fn new_tab(id: String) -> Self {
        Self {
            id,
            title: "Новая вкладка".into(),
            url: "lumen://newtab".into(),
            loading: false,
            progress: 0.0,
            favicon: None,
            can_back: false,
            can_forward: false,
            pinned: false,
        }
    }
}
