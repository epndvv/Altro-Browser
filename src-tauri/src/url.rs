use crate::error::{AppError, AppResult};
use tauri::Url;

/// Куда ведёт введённая в омнибокс строка.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NavTarget {
    /// Встроенная страница: новая вкладка, история, загрузки или настройки.
    Internal(&'static str),
    /// Обычный http(s)- адрес или поисковый запрос.
    Web(String),
}

use crate::models::SearchEngine;

/// Канонический адрес встроенной страницы. Предыдущую схему `lumen://`
/// принимаем как алиас для сохранённых сессий и внешних ссылок.
pub fn canonical_internal_url(value: &str) -> Option<&'static str> {
    let lower = value.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("lumen://")
        .or_else(|| lower.strip_prefix("altro://"))?;
    match rest {
        "newtab" => Some("altro://newtab"),
        "history" => Some("altro://history"),
        "downloads" => Some("altro://downloads"),
        "settings" => Some("altro://settings"),
        _ => None,
    }
}

/// Превращает то, что пользователь набрал, в адрес или поисковый запрос.
#[cfg(test)]
pub fn normalize_input(input: &str) -> NavTarget {
    normalize_with_engine(input, SearchEngine::Google)
}

pub fn normalize_with_engine(input: &str, engine: SearchEngine) -> NavTarget {
    let (home, search) = match engine {
        SearchEngine::Google => ("https://www.google.com/", "search?q="),
        SearchEngine::Bing => ("https://www.bing.com/", "search?q="),
        SearchEngine::Yandex => ("https://yandex.ru/", "search/?text="),
        SearchEngine::DuckDuckGo => ("https://duckduckgo.com/", "?q="),
        SearchEngine::Brave => ("https://search.brave.com/", "search?q="),
        SearchEngine::Yahoo => ("https://search.yahoo.com/", "search?p="),
        SearchEngine::Ecosia => ("https://www.ecosia.org/", "search?q="),
    };
    let value = input.trim();
    if value.is_empty() {
        return NavTarget::Web(home.to_string());
    }

    if let Some(page) = canonical_internal_url(value) {
        return NavTarget::Internal(page);
    }

    // Уже полноценный адрес.
    if let Ok(url) = Url::parse(value) {
        if matches!(url.scheme(), "http" | "https") && url.has_host() {
            return NavTarget::Web(url.to_string());
        }
    }

    // Обычный домен без схемы: example.com/path → https://example.com/path.
    if !value.contains(char::is_whitespace) && value.contains('.') && !value.starts_with('/') {
        if let Ok(url) = Url::parse(&format!("https://{value}")) {
            if url.has_host() {
                return NavTarget::Web(url.to_string());
            }
        }
    }

    // Всё остальное — поиск.
    NavTarget::Web(format!("{home}{search}{}", percent_encode(value)))
}

/// Адрес закладки: без схемы дополняем https, всё остальное, кроме http(s), запрещено.
pub fn normalize_bookmark_url(input: &str) -> AppResult<String> {
    let value = input.trim();
    if value.is_empty() {
        return Err(AppError::new("Введите адрес"));
    }
    let candidate = if value.contains("://") {
        value.to_string()
    } else {
        format!("https://{value}")
    };
    let url = Url::parse(&candidate).map_err(|_| AppError::new("Некорректный адрес"))?;
    if !matches!(url.scheme(), "http" | "https") || !url.has_host() {
        return Err(AppError::new("Разрешены только http и https"));
    }
    Ok(url.to_string())
}

/// Домен для пустого названия закладки.
pub fn host_of_url(url: &str) -> String {
    Url::parse(url)
        .ok()
        .and_then(|parsed| parsed.host_str().map(str::to_string))
        .unwrap_or_else(|| url.to_string())
}

fn percent_encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for &byte in value.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{
        canonical_internal_url, host_of_url, normalize_bookmark_url, normalize_input, NavTarget,
    };

    #[test]
    fn keeps_valid_http_urls() {
        let target = normalize_input("https://example.com/path?a=1");
        assert_eq!(
            target,
            NavTarget::Web("https://example.com/path?a=1".into())
        );
    }

    #[test]
    fn adds_https_to_domains() {
        let target = normalize_input("example.com");
        assert_eq!(target, NavTarget::Web("https://example.com/".into()));
    }

    #[test]
    fn searches_for_plain_text() {
        let target = normalize_input("тихий океан");
        assert!(matches!(
            target,
            NavTarget::Web(url)
                if url.starts_with("https://www.google.com/search?q=")
                    && url.contains("q=%D1%82%D0%B8%D1%85%D0%B8%D0%B9")
        ));
    }

    #[test]
    fn empty_input_opens_google() {
        let target = normalize_input("   ");
        assert_eq!(target, NavTarget::Web("https://www.google.com/".into()));
    }

    #[test]
    fn recognises_newtab_page() {
        assert_eq!(
            normalize_input(" altro://newtab "),
            NavTarget::Internal("altro://newtab")
        );
    }

    #[test]
    fn legacy_internal_scheme_redirects_to_altro() {
        assert_eq!(
            normalize_input("lumen://history"),
            NavTarget::Internal("altro://history")
        );
        assert_eq!(
            canonical_internal_url("LUMEN://Settings"),
            Some("altro://settings")
        );
        assert_eq!(
            canonical_internal_url("altro://downloads"),
            Some("altro://downloads")
        );
        assert_eq!(canonical_internal_url("lumen://unknown"), None);
    }

    #[test]
    fn bookmark_urls_require_http_or_https() {
        assert_eq!(
            normalize_bookmark_url(" example.com/path ").unwrap(),
            "https://example.com/path"
        );
        assert_eq!(
            normalize_bookmark_url("http://example.com/").unwrap(),
            "http://example.com/"
        );
        assert!(normalize_bookmark_url("file:///C:/temp").is_err());
        assert!(normalize_bookmark_url("").is_err());
        assert_eq!(host_of_url("https://example.com/path"), "example.com");
    }
}
