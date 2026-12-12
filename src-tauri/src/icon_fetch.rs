//! Безопасный локальный поиск лучшей иконки сайта для закладок.
//!
//! Страница не получает доступа к IPC: весь HTTP-трафик идёт из Rust через
//! WinHTTP. Разрешены только публичные http(s)-адреса, редиректы проверяются
//! заново, ответы ограничены по размеру и времени ожидания. Иконка
//! возвращается data: URL и сохраняется в локальный store.
//!
//! Защита от DNS rebinding: адрес назначения проверяется до запроса.
//! Для http подключение идёт прямо на проверенный адрес — имя повторно не
//! разрешается, поэтому подменить его между проверкой и запросом нельзя.
//! Для https SNI и проверку сертификата делает Windows: подменённый на
//! локальный адрес не сможет предъявить сертификат для этого имени, и
//! запрос до внутреннего сервиса не дойдёт. Прокси учитывается так же:
//! мы обращаемся к прокси по адресу, а имя остаётся в заголовке Host.

use std::{
    collections::{HashMap, HashSet},
    net::{IpAddr, SocketAddr},
    sync::{Condvar, Mutex, OnceLock},
    time::{Duration, Instant},
};
use tauri::Url;
use windows_http::http_get;

const MAX_HTML_BYTES: usize = 256 * 1024;
const MAX_MANIFEST_BYTES: usize = 64 * 1024;
const MAX_ICON_BYTES: usize = 512 * 1024;
const MAX_REDIRECTS: usize = 3;
const MAX_CANDIDATES: usize = 4;
const CONNECT_TIMEOUT_MS: u32 = 4_000;
const RECEIVE_TIMEOUT_MS: u32 = 6_000;

/// Общий лимит времени на всю загрузку иконки: страница, манифест и сами
/// картинки вместе не могут занять больше этого времени.
const TOTAL_BUDGET: Duration = Duration::from_secs(15);

/// Как долго не повторяем заведомо неудачную загрузку.
const FAILURE_COOLDOWN: Duration = Duration::from_secs(600);

/// Сколько ждать занятого загрузчика иконок, прежде чем отказаться.
const QUEUE_WAIT: Duration = Duration::from_millis(800);

/// Значение заголовка Accept: подходит и для страницы, и для картинки.
const ACCEPT_HEADER: &str =
    "Accept: image/avif,image/webp,image/svg+xml,image/png,image/*,*/*;q=0.8,text/html,application/json";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    AppleTouch,
    Link,
    Svg,
    Manifest,
    Fallback,
}

#[derive(Debug, Clone)]
struct Candidate {
    url: Url,
    score: u32,
    kind: Kind,
}

/// Иконка, пригодная для сохранения в закладке.
#[derive(Debug, Clone)]
pub struct FetchedIcon {
    pub data_url: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    /// Максимальный размер растровой иконки; SVG считается масштабируемой.
    pub quality: u32,
}

/// Подробности загрузки — для сетевого теста и диагностики. В обычной
/// работе эти поля никто не читает, поэтому лишнее предупреждение не нужно.
#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct IconReport {
    pub icon: FetchedIcon,
    pub page_url: String,
    pub page_status: u16,
    pub page_bytes: usize,
    pub candidates: usize,
    pub icon_url: String,
    pub icon_status: u16,
    pub icon_bytes: usize,
    pub format: &'static str,
}

/// Общий отсчёт времени на одну загрузку иконки.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Deadline {
    end: Instant,
}

impl Deadline {
    fn new() -> Self {
        Self {
            end: Instant::now() + TOTAL_BUDGET,
        }
    }

    fn left(self) -> Duration {
        self.end.saturating_duration_since(Instant::now())
    }

    fn expired(self) -> bool {
        self.left().is_zero()
    }

    /// Таймаут одного запроса: не больше общего остатка.
    fn slice(self, cap: Duration) -> Duration {
        self.left().min(cap)
    }
}

/// Загрузчик иконок: одновременно работает только один, чтобы страницы не
/// забирали сеть друг у друга и не копили загрузки.
struct IconGate {
    busy: Mutex<bool>,
    signal: Condvar,
}

impl IconGate {
    /// Занять загрузчик. `false`, если он занят дольше, чем ждали.
    fn acquire(&self, wait: Duration) -> bool {
        let Ok(mut busy) = self.busy.lock() else {
            return false;
        };
        if *busy {
            let Ok((guard, result)) = self.signal.wait_timeout(busy, wait) else {
                return false;
            };
            busy = guard;
            if result.timed_out() || *busy {
                return false;
            }
        }
        *busy = true;
        true
    }

    fn release(&self) {
        if let Ok(mut busy) = self.busy.lock() {
            *busy = false;
        }
        self.signal.notify_one();
    }
}

static ICON_GATE: IconGate = IconGate {
    busy: Mutex::new(false),
    signal: Condvar::new(),
};

/// Адреса, которые грузятся прямо сейчас: повторять то же самое не нужно.
fn inflight() -> &'static Mutex<HashSet<String>> {
    static INFLIGHT: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    INFLIGHT.get_or_init(|| Mutex::new(HashSet::new()))
}

/// Адреса, которые не удалось загрузить: повторяем не раньше, чем через
/// [`FAILURE_COOLDOWN`], иначе браузер будет бесконечно долбить один и тот
/// же сайт.
fn failed_until() -> &'static Mutex<HashMap<String, Instant>> {
    static FAILED: OnceLock<Mutex<HashMap<String, Instant>>> = OnceLock::new();
    FAILED.get_or_init(|| Mutex::new(HashMap::new()))
}

fn failed_recently(key: &str) -> bool {
    failed_until()
        .lock()
        .map(|map| map.get(key).is_some_and(|until| Instant::now() < *until))
        .unwrap_or(false)
}

fn mark_failed(key: &str) {
    if let Ok(mut map) = failed_until().lock() {
        map.insert(key.to_string(), Instant::now() + FAILURE_COOLDOWN);
        // Чистим протухшие записи, чтобы карта не росла бесконечно.
        let now = Instant::now();
        map.retain(|_, until| *until > now);
    }
}

fn begin_fetch(key: &str) -> bool {
    match inflight().lock() {
        Ok(mut set) => set.insert(key.to_string()),
        Err(_) => true,
    }
}

fn end_fetch(key: &str) {
    if let Ok(mut set) = inflight().lock() {
        set.remove(key);
    }
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

fn attr(tag: &str, lower: &str, name: &str) -> Option<String> {
    let needle = format!("{name}=");
    let mut from = 0;
    while let Some(found) = lower[from..].find(&needle) {
        let absolute = from + found;
        let previous = if absolute == 0 {
            None
        } else {
            Some(lower.as_bytes()[absolute - 1])
        };
        if previous.is_some_and(|byte| !byte.is_ascii_whitespace() && byte != b'<') {
            from = absolute + needle.len();
            continue;
        }

        let rest = &tag[absolute + needle.len()..];
        let bytes = rest.as_bytes();
        let mut index = 0;
        while index < bytes.len() && bytes[index].is_ascii_whitespace() {
            index += 1;
        }
        if index >= bytes.len() {
            return None;
        }
        if bytes[index] == b'"' || bytes[index] == b'\'' {
            let quote = bytes[index];
            index += 1;
            let start = index;
            while index < bytes.len() && bytes[index] != quote {
                index += 1;
            }
            return Some(rest[start..index].trim().to_string());
        }
        let start = index;
        while index < bytes.len() && !bytes[index].is_ascii_whitespace() && bytes[index] != b'>' {
            index += 1;
        }
        return Some(rest[start..index].trim().to_string());
    }
    None
}

fn sizes_score(sizes: &str) -> u32 {
    sizes
        .split_whitespace()
        .filter_map(|token| {
            let mut parts = token.split('x');
            let width = parts.next()?.parse::<u32>().ok()?;
            let height = parts
                .next()
                .and_then(|value| value.parse::<u32>().ok())
                .unwrap_or(width);
            Some(width.max(height))
        })
        .max()
        .unwrap_or(0)
}

/// Политика адресов: `true`, если до адреса можно ходить извне.
///
/// Заблокированы сам компьютер, локальные сети, link-local (включая
/// 169.254.169.254 из облачных метаданных), CGNAT, multicast и служебные
/// диапазоны.
///
/// Диапазон 198.18.0.0/15 разрешён намеренно: в режиме fake-IP (sing-box,
/// Clash, mihomo) именно в нём живут подставные адреса сайтов, и без него
/// не заработала бы ни одна иконка. Локальные адреса, которые действительно
/// опасны, закрыты остальными правилами.
pub(crate) fn address_allowed(ip: IpAddr) -> bool {
    use std::net::Ipv4Addr;
    match ip {
        IpAddr::V4(ip) => {
            let octets = ip.octets();
            let [a, b, c, d] = octets;
            !(a == 0
                || a == 10
                || a == 127
                || (a == 100 && (64..=127).contains(&b))
                || (a == 169 && b == 254)
                || (a == 172 && (16..=31).contains(&b))
                || (a == 192 && b == 168)
                || (a == 192 && b == 0 && (c == 0 || c == 2))
                || (a == 192 && b == 88 && c == 99)
                || (a == 198 && b == 51 && c == 100)
                || (a == 203 && b == 0 && c == 113)
                || a >= 224
                || (a == 255 && b == 255 && c == 255 && d == 255))
        }
        IpAddr::V6(ip) => {
            let segments = ip.segments();
            if ip.is_loopback() || ip.is_unspecified() {
                return false;
            }
            if (segments[0] & 0xfe00) == 0xfc00 || (segments[0] & 0xffc0) == 0xfe80 {
                return false;
            }
            // multicast, NAT64 и 6to4: за ними может быть локальный IPv4.
            if ip.is_multicast()
                || (segments[0] == 0x0064 && segments[1] == 0xff9b)
                || segments[0] == 0x2002
            {
                return false;
            }
            if segments[0] == 0x2001 && segments[1] == 0x0db8 {
                return false;
            }
            // 2001::/32 Teredo: внутри зашит IPv4, он может быть локальным.
            if segments[0] == 0x2001 && segments[1] == 0x0000 {
                return false;
            }
            // 100::/64 discard.
            if segments[0] == 0x0100 && segments[1] == 0 && segments[2] == 0 && segments[3] == 0 {
                return false;
            }
            // ::ffff:a.b.c.d
            if segments[0] == 0
                && segments[1] == 0
                && segments[2] == 0
                && segments[3] == 0
                && segments[4] == 0
                && segments[5] == 0xffff
            {
                return address_allowed(std::net::IpAddr::V4(Ipv4Addr::new(
                    (segments[6] >> 8) as u8,
                    segments[6] as u8,
                    (segments[7] >> 8) as u8,
                    segments[7] as u8,
                )));
            }
            true
        }
    }
}

/// Форма адреса без обращения к сети: только http(s), без credentials и без
/// локальных имён.
pub(crate) fn url_shape_allowed(url: &Url) -> bool {
    if !matches!(url.scheme(), "http" | "https") || !url.has_host() {
        return false;
    }
    if !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    let Some(host) = url.host_str() else {
        return false;
    };
    let host = host.trim_start_matches('[').trim_end_matches(']');
    let lower = host.to_ascii_lowercase();
    if lower == "localhost"
        || lower.ends_with(".localhost")
        || lower.ends_with(".local")
        || lower.ends_with(".internal")
    {
        return false;
    }
    // Буквальный адрес проверяем сразу, без DNS.
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        return address_allowed(ip);
    }
    true
}

/// Разрешает имя один раз. Пустой ответ или ошибка DNS — запрос не делаем.
fn resolve_once(host: &str, port: u16) -> Option<Vec<SocketAddr>> {
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        return address_allowed(ip).then(|| vec![SocketAddr::new(ip, port)]);
    }
    use std::net::ToSocketAddrs;
    let addresses: Vec<SocketAddr> = (host, port).to_socket_addrs().ok()?.collect();
    if addresses.is_empty() {
        return None;
    }
    // Хотя бы один запрещённый адрес — весь хост считаем недоступным.
    if !addresses
        .iter()
        .all(|address| address_allowed(address.ip()))
    {
        return None;
    }
    Some(addresses)
}

/// Разрешает имя и проверяет адреса.
///
/// Для https имя разрешается дважды: ответ с TTL=0 может отличаться между
/// запросами, и это признак подмены адреса (DNS rebinding). Расхождение
/// наборов адресов означает, что доверять нельзя ни одному из них.
fn resolve_checked(host: &str, port: u16, strict: bool) -> Option<Vec<SocketAddr>> {
    let first = resolve_once(host, port)?;
    if strict {
        let second = resolve_once(host, port)?;
        let mut left = first.iter().map(SocketAddr::ip).collect::<Vec<_>>();
        let mut right = second.iter().map(SocketAddr::ip).collect::<Vec<_>>();
        left.sort();
        right.sort();
        if left != right {
            return None;
        }
    }
    Some(first)
}

/// Только публичный http(s). Адреса локальной сети, file: и данные с
/// пользовательскими credentials отклоняются до любого сетевого запроса.
pub(crate) fn is_public_url(url: &Url) -> bool {
    if !url_shape_allowed(url) {
        return false;
    }
    let Some(host) = url.host_str() else {
        return false;
    };
    let host = host.trim_start_matches('[').trim_end_matches(']');
    let port = url.port_or_known_default().unwrap_or(80);
    resolve_once(host, port).is_some()
}

fn extract_candidates(html: &str, page: &Url) -> Vec<Candidate> {
    let lower = html.to_ascii_lowercase();
    let mut candidates: Vec<Candidate> = Vec::new();

    for (start, _) in lower.match_indices("<link") {
        let Some(end_rel) = lower[start..].find('>') else {
            continue;
        };
        let end = start + end_rel;
        let tag = &html[start..=end];
        let tag_lower = &lower[start..=end];
        let Some(rel) = attr(tag, tag_lower, "rel") else {
            continue;
        };
        let rels: Vec<&str> = rel.split_whitespace().collect();
        let is_manifest = rels
            .iter()
            .any(|item| item.eq_ignore_ascii_case("manifest"));
        let is_apple = rels
            .iter()
            .any(|item| item.eq_ignore_ascii_case("apple-touch-icon"));
        let is_icon = rels.iter().any(|item| item.eq_ignore_ascii_case("icon"));
        if !is_manifest && !is_apple && !is_icon {
            continue;
        }
        let Some(href) = attr(tag, tag_lower, "href") else {
            continue;
        };
        let href = href.trim();
        if href.is_empty() || href.starts_with("data:") || href.starts_with("javascript:") {
            continue;
        }
        let Ok(url) = page.join(href) else {
            continue;
        };
        // Адрес проверяется перед самым запросом: здесь только форма.
        if !url_shape_allowed(&url) {
            continue;
        }

        let kind = if is_manifest {
            Kind::Manifest
        } else if is_apple {
            Kind::AppleTouch
        } else {
            let mime = attr(tag, tag_lower, "type").unwrap_or_default();
            if mime.eq_ignore_ascii_case("image/svg+xml") || url.path().ends_with(".svg") {
                Kind::Svg
            } else {
                Kind::Link
            }
        };
        let sizes = attr(tag, tag_lower, "sizes").unwrap_or_default();
        let score = match kind {
            Kind::AppleTouch => 180,
            Kind::Svg => 512,
            Kind::Link => sizes_score(&sizes).max(32),
            Kind::Manifest | Kind::Fallback => 0,
        };
        candidates.push(Candidate { url, score, kind });
    }

    if let Ok(fallback) = page.join("/favicon.ico") {
        if url_shape_allowed(&fallback) {
            candidates.push(Candidate {
                url: fallback,
                score: 16,
                kind: Kind::Fallback,
            });
        }
    }

    candidates.sort_by_key(|item| std::cmp::Reverse(item.score));
    candidates.dedup_by(|a, b| a.url.as_str() == b.url.as_str());
    candidates
}

fn manifest_candidates(manifest: &Url, deadline: Deadline) -> Vec<Candidate> {
    let Some(response) = http_get(manifest, MAX_MANIFEST_BYTES, deadline) else {
        return Vec::new();
    };
    if !(200..300).contains(&response.status) || response.truncated {
        return Vec::new();
    }
    let Ok(json) = serde_json::from_slice::<serde_json::Value>(&response.body) else {
        return Vec::new();
    };
    let Some(icons) = json.get("icons").and_then(|value| value.as_array()) else {
        return Vec::new();
    };

    let mut candidates = Vec::new();
    for icon in icons {
        let Some(src) = icon.get("src").and_then(|value| value.as_str()) else {
            continue;
        };
        let Ok(url) = manifest.join(src) else {
            continue;
        };
        if !url_shape_allowed(&url) {
            continue;
        }
        let mime = icon
            .get("type")
            .and_then(|value| value.as_str())
            .unwrap_or_default();
        let sizes = icon
            .get("sizes")
            .and_then(|value| value.as_str())
            .unwrap_or_default();
        let kind = if mime.eq_ignore_ascii_case("image/svg+xml") || url.path().ends_with(".svg") {
            Kind::Svg
        } else {
            Kind::Link
        };
        let score = match kind {
            Kind::Svg => 512,
            _ => sizes_score(sizes).max(192),
        };
        candidates.push(Candidate { url, score, kind });
    }
    candidates
}

fn png_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let signature = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    if bytes.len() < 24 || bytes[..8] != signature || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
    let height = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
    if width == 0 || height == 0 || width > 4096 || height > 4096 {
        return None;
    }
    Some((width, height))
}

fn jpeg_size(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 4 || bytes[0] != 0xff || bytes[1] != 0xd8 {
        return None;
    }
    let mut index = 2;
    while index + 9 < bytes.len() {
        if bytes[index] != 0xff {
            index += 1;
            continue;
        }
        let marker = bytes[index + 1];
        if matches!(marker, 0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf) {
            let height = u16::from_be_bytes(bytes[index + 5..index + 7].try_into().ok()?) as u32;
            let width = u16::from_be_bytes(bytes[index + 7..index + 9].try_into().ok()?) as u32;
            if width > 0 && height > 0 {
                return Some((width, height));
            }
            return None;
        }
        let length = u16::from_be_bytes(bytes[index + 2..index + 4].try_into().ok()?) as usize;
        if length < 2 {
            return None;
        }
        index += 2 + length;
    }
    None
}

fn ico_size(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 6 {
        return None;
    }
    let count = u16::from_le_bytes(bytes[4..6].try_into().ok()?) as usize;
    let mut best = None;
    for index in 0..count {
        let offset = 6 + index * 16;
        if offset + 8 > bytes.len() {
            break;
        }
        let width = if bytes[offset] == 0 {
            256
        } else {
            bytes[offset] as u32
        };
        let height = if bytes[offset + 1] == 0 {
            256
        } else {
            bytes[offset + 1] as u32
        };
        if best.map_or(true, |(w, h): (u32, u32)| width.max(height) > w.max(h)) {
            best = Some((width, height));
        }
    }
    best
}

/// Размер иконки из уже сохранённого data: URL. Возвращает `None`, если
/// формат неизвестен или данные повреждены.
pub(crate) fn data_url_dimensions(data_url: &str) -> Option<(Option<u32>, Option<u32>)> {
    use base64::Engine;
    let body = data_url.strip_prefix("data:")?;
    let (mime, payload) = body.split_once(";base64,")?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(payload)
        .ok()?;
    match mime {
        "image/png" => png_size(&bytes).map(|(w, h)| (Some(w), Some(h))),
        "image/jpeg" => jpeg_size(&bytes).map(|(w, h)| (Some(w), Some(h))),
        "image/svg+xml" => Some((None, None)),
        _ => None,
    }
}

struct Loaded {
    icon: FetchedIcon,
    url: String,
    status: u16,
    bytes: usize,
    format: &'static str,
}

fn fetch_icon(url: &Url, deadline: Deadline) -> Option<Loaded> {
    let response = http_get(url, MAX_ICON_BYTES, deadline)?;
    if !(200..300).contains(&response.status) || response.truncated {
        return None;
    }
    let mime = response.content_type.as_str();
    let (width, height, quality, format) = match mime {
        "image/png" => {
            let (w, h) = png_size(&response.body)?;
            (Some(w), Some(h), w.max(h), "png")
        }
        "image/jpeg" => {
            let (w, h) = jpeg_size(&response.body).unwrap_or((64, 64));
            (Some(w), Some(h), w.max(h), "jpeg")
        }
        "image/x-icon" | "image/vnd.microsoft.icon" => {
            let (w, h) = ico_size(&response.body).unwrap_or((32, 32));
            (Some(w), Some(h), w.max(h), "ico")
        }
        "image/svg+xml" => {
            let lower = String::from_utf8_lossy(&response.body).to_ascii_lowercase();
            if !lower.contains("<svg") || lower.contains("<script") {
                return None;
            }
            (None, None, 512, "svg")
        }
        "image/webp" => (None, None, 96, "webp"),
        _ => return None,
    };
    use base64::Engine;
    let data_url = format!(
        "data:{mime};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(&response.body)
    );
    Some(Loaded {
        icon: FetchedIcon {
            data_url,
            width,
            height,
            quality,
        },
        url: url.to_string(),
        status: response.status,
        bytes: response.body.len(),
        format,
    })
}

/// Лучшая доступная иконка сайта: apple-touch-icon, крупный rel=icon,
/// SVG или иконка из web manifest. Без сторонних сервисов.
pub fn best_icon(page_url: &str) -> Option<FetchedIcon> {
    best_icon_report(page_url).map(|report| report.icon)
}

/// То же, но с подробностями загрузки — для сетевого теста.
pub fn best_icon_report(page_url: &str) -> Option<IconReport> {
    // Бюджет начинается до ожидания очереди: вся операция, включая
    // ожидание загрузчика, укладывается в общий лимит времени.
    let deadline = Deadline::new();
    // Один загрузчик на всё приложение: параллельные загрузки не нужны.
    if !ICON_GATE.acquire(deadline.slice(QUEUE_WAIT)) {
        return None;
    }
    let result = best_icon_locked(page_url, deadline);
    ICON_GATE.release();
    result
}

/// Идёт ли сейчас загрузка иконки для этого адреса.
pub fn is_fetching(page_url: &str) -> bool {
    inflight()
        .lock()
        .map(|set| set.contains(page_url))
        .unwrap_or(false)
}

fn best_icon_locked(page_url: &str, deadline: Deadline) -> Option<IconReport> {
    // Тот же адрес уже грузится или недавно не удался: не повторяем.
    if failed_recently(page_url) || !begin_fetch(page_url) {
        return None;
    }
    let result = best_icon_inner(page_url, deadline);
    end_fetch(page_url);
    if result.is_none() {
        mark_failed(page_url);
    }
    result
}

fn best_icon_inner(page_url: &str, deadline: Deadline) -> Option<IconReport> {
    let page = Url::parse(page_url).ok()?;
    if !is_public_url(&page) {
        return None;
    }
    let html = http_get(&page, MAX_HTML_BYTES, deadline)?;
    if !(200..300).contains(&html.status) {
        return None;
    }
    let page_bytes = html.body.len();
    let text = String::from_utf8_lossy(&html.body);
    let mut candidates = extract_candidates(&text, &page);

    let manifests: Vec<Url> = candidates
        .iter()
        .filter(|item| item.kind == Kind::Manifest)
        .map(|item| item.url.clone())
        .take(2)
        .collect();
    for manifest in manifests {
        candidates.extend(manifest_candidates(&manifest, deadline));
    }
    candidates.retain(|item| item.kind != Kind::Manifest);
    candidates.sort_by_key(|item| std::cmp::Reverse(item.score));
    candidates.dedup_by(|a, b| a.url.as_str() == b.url.as_str());
    candidates.truncate(MAX_CANDIDATES);
    let candidate_count = candidates.len();

    let mut best: Option<Loaded> = None;
    for candidate in candidates {
        if deadline.expired() {
            break;
        }
        let Some(loaded) = fetch_icon(&candidate.url, deadline) else {
            continue;
        };
        if best
            .as_ref()
            .map_or(true, |current| loaded.icon.quality > current.icon.quality)
        {
            best = Some(loaded);
        }
        if best.as_ref().is_some_and(|icon| icon.icon.quality >= 180) {
            break;
        }
    }

    let best = best?;
    Some(IconReport {
        icon: best.icon,
        page_url: page.to_string(),
        page_status: html.status,
        page_bytes,
        candidates: candidate_count,
        icon_url: best.url,
        icon_status: best.status,
        icon_bytes: best.bytes,
        format: best.format,
    })
}

#[cfg(windows)]
mod windows_http {
    use super::*;
    use std::ffi::c_void;
    use windows::core::PCWSTR;
    use windows::Win32::Networking::WinHttp::{
        WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders,
        WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetOption,
        WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_OPEN_REQUEST_FLAGS,
        WINHTTP_OPTION_CONNECT_TIMEOUT, WINHTTP_OPTION_RECEIVE_TIMEOUT,
        WINHTTP_OPTION_REDIRECT_POLICY, WINHTTP_OPTION_REDIRECT_POLICY_NEVER,
        WINHTTP_OPTION_SEND_TIMEOUT, WINHTTP_QUERY_CONTENT_TYPE, WINHTTP_QUERY_FLAG_NUMBER,
        WINHTTP_QUERY_LOCATION, WINHTTP_QUERY_STATUS_CODE,
    };

    /// Как подключаться к проверенному адресу.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Route {
        /// По имени: SNI и проверку сертификата делает Windows.
        ByName,
        /// По проверенному адресу: имя повторно не разрешается, поэтому
        /// подменить его между проверкой и запросом нельзя.
        ByAddress,
    }

    struct Response {
        status: u16,
        content_type: String,
        body: Vec<u8>,
        location: Option<String>,
        truncated: bool,
    }

    /// Все хендлы закрываются даже при ошибке.
    struct Handles {
        session: *mut c_void,
        connect: *mut c_void,
        request: *mut c_void,
    }

    impl Drop for Handles {
        fn drop(&mut self) {
            unsafe {
                if !self.request.is_null() {
                    let _ = WinHttpCloseHandle(self.request);
                }
                if !self.connect.is_null() {
                    let _ = WinHttpCloseHandle(self.connect);
                }
                if !self.session.is_null() {
                    let _ = WinHttpCloseHandle(self.session);
                }
            }
        }
    }

    fn set_u32(handle: *const c_void, option: u32, value: u32) -> bool {
        let bytes = value.to_ne_bytes();
        unsafe { WinHttpSetOption(Some(handle), option, Some(&bytes[..])).is_ok() }
    }

    fn query_string(handle: *mut c_void, level: u32) -> Option<String> {
        let mut length = 0u32;
        unsafe {
            let _ = WinHttpQueryHeaders(
                handle,
                level,
                PCWSTR::null(),
                None,
                &mut length,
                std::ptr::null_mut(),
            );
        }
        if length == 0 || length > 8192 {
            return None;
        }
        let mut buffer = vec![0u16; length as usize / 2 + 1];
        let mut actual = length;
        unsafe {
            WinHttpQueryHeaders(
                handle,
                level,
                PCWSTR::null(),
                Some(buffer.as_mut_ptr() as *mut c_void),
                &mut actual,
                std::ptr::null_mut(),
            )
            .ok()?;
        }
        Some(String::from_utf16_lossy(&buffer[..actual as usize / 2]))
    }

    fn query_status(handle: *mut c_void) -> Option<u16> {
        let mut status = 0u32;
        let mut length = std::mem::size_of::<u32>() as u32;
        unsafe {
            WinHttpQueryHeaders(
                handle,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some(&mut status as *mut u32 as *mut c_void),
                &mut length,
                std::ptr::null_mut(),
            )
            .ok()?;
        }
        u16::try_from(status).ok()
    }

    /// Заголовки запроса: Host для подключения по адресу и Accept.
    /// Длина передаётся в символах UTF-16 — именно это ждёт WinHTTP.
    fn request_headers(route: Route, host: &str, port: u16, default_port: u16) -> Vec<u16> {
        let mut headers: Vec<u16> = Vec::new();
        if route == Route::ByAddress {
            if port == default_port {
                headers.extend(format!("Host: {host}\r\n").encode_utf16());
            } else {
                headers.extend(format!("Host: {host}:{port}\r\n").encode_utf16());
            }
        }
        headers.extend(format!("{ACCEPT_HEADER}\r\n").encode_utf16());
        headers
    }

    /// Адрес для WinHttpConnect: IPv6 — в квадратных скобках.
    fn connect_target(ip: std::net::IpAddr) -> String {
        match ip {
            std::net::IpAddr::V4(ip) => ip.to_string(),
            std::net::IpAddr::V6(ip) => format!("[{ip}]"),
        }
    }

    fn fetch_once(url: &Url, max_bytes: usize, deadline: Deadline) -> Option<Response> {
        if !url_shape_allowed(url) {
            return None;
        }
        let secure = url.scheme() == "https";
        // Для IPv6 имя хоста хранится в скобках — они нужны и в Host, и в
        // WinHttpConnect, но не в DNS-запросе.
        let raw_host = url.host_str()?.to_string();
        let host = raw_host.trim_start_matches('[').trim_end_matches(']');
        let port = url.port_or_known_default()?;

        // Адрес проверяем здесь, до запроса: дальше подменять нечего.
        let addresses = resolve_checked(host, port, secure)?;
        let route = if secure {
            // Для https имя нужно для SNI и проверки сертификата. Если адрес
            // подменят на локальный, сертификат не сойдётся и запрос до
            // внутреннего сервиса не дойдёт.
            Route::ByName
        } else {
            // Для http идём прямо на проверенный адрес: имя не разрешается
            // повторно. Работает и через прокси — прокси получает адрес, а
            // имя остаётся в заголовке Host.
            Route::ByAddress
        };
        let default_port = if secure { 443 } else { 80 };

        // По имени адреса перебирает сам WinHTTP, по адресу — мы.
        let targets: Vec<String> = match route {
            Route::ByName => vec![raw_host.clone()],
            Route::ByAddress => addresses
                .iter()
                .map(|address| connect_target(address.ip()))
                .collect(),
        };
        for target in targets {
            if deadline.expired() {
                return None;
            }
            if let Some(response) = fetch_target(
                url,
                &target,
                route,
                &raw_host,
                port,
                default_port,
                max_bytes,
                deadline,
            ) {
                return Some(response);
            }
        }
        None
    }

    #[allow(clippy::too_many_arguments)]
    fn fetch_target(
        url: &Url,
        connect_host: &str,
        route: Route,
        host: &str,
        port: u16,
        default_port: u16,
        max_bytes: usize,
        deadline: Deadline,
    ) -> Option<Response> {
        let secure = url.scheme() == "https";
        let agent = wide("AltroBrowser/0.1 (favicon)");
        let host_wide = wide(connect_host);
        let verb = wide("GET");
        let path = wide(&format!(
            "{}{}",
            url.path(),
            url.query().map_or(String::new(), |q| format!("?{q}"))
        ));
        let headers = request_headers(route, host, port, default_port);

        unsafe {
            let session = WinHttpOpen(
                PCWSTR(agent.as_ptr()),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            );
            if session.is_null() {
                return None;
            }
            let connect = WinHttpConnect(session, PCWSTR(host_wide.as_ptr()), port, 0);
            if connect.is_null() {
                let _ = WinHttpCloseHandle(session);
                return None;
            }
            let flags = if secure {
                WINHTTP_FLAG_SECURE
            } else {
                WINHTTP_OPEN_REQUEST_FLAGS(0)
            };
            let request = WinHttpOpenRequest(
                connect,
                PCWSTR(verb.as_ptr()),
                PCWSTR(path.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                flags,
            );
            if request.is_null() {
                let _ = WinHttpCloseHandle(connect);
                let _ = WinHttpCloseHandle(session);
                return None;
            }
            let handles = Handles {
                session,
                connect,
                request,
            };

            // Таймауты не больше общего остатка бюджета.
            let connect_ms = deadline
                .slice(Duration::from_millis(u64::from(CONNECT_TIMEOUT_MS)))
                .as_millis()
                .min(u128::from(u32::MAX)) as u32;
            let receive_ms = deadline
                .slice(Duration::from_millis(u64::from(RECEIVE_TIMEOUT_MS)))
                .as_millis()
                .min(u128::from(u32::MAX)) as u32;
            if connect_ms == 0 || receive_ms == 0 {
                return None;
            }
            set_u32(
                request as *const c_void,
                WINHTTP_OPTION_CONNECT_TIMEOUT,
                connect_ms,
            );
            set_u32(
                request as *const c_void,
                WINHTTP_OPTION_SEND_TIMEOUT,
                connect_ms,
            );
            set_u32(
                request as *const c_void,
                WINHTTP_OPTION_RECEIVE_TIMEOUT,
                receive_ms,
            );
            let never = WINHTTP_OPTION_REDIRECT_POLICY_NEVER.to_ne_bytes();
            if WinHttpSetOption(
                Some(request as *const c_void),
                WINHTTP_OPTION_REDIRECT_POLICY,
                Some(&never[..]),
            )
            .is_err()
            {
                return None;
            }

            if WinHttpSendRequest(request, Some(headers.as_slice()), None, 0, 0, 0).is_err() {
                return None;
            }
            if WinHttpReceiveResponse(request, std::ptr::null_mut()).is_err() {
                return None;
            }
            let status = query_status(request)?;
            let content_type = query_string(request, WINHTTP_QUERY_CONTENT_TYPE)
                .unwrap_or_default()
                .split(';')
                .next()
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase();
            let location = if (300..400).contains(&status) {
                query_string(request, WINHTTP_QUERY_LOCATION)
            } else {
                None
            };

            let mut body = Vec::new();
            let mut buffer = [0u8; 8192];
            while body.len() <= max_bytes {
                // Общий лимит времени действует и на чтение тела.
                if deadline.expired() {
                    return None;
                }
                let want = buffer.len().min(max_bytes + 1 - body.len());
                let mut read = 0u32;
                if WinHttpReadData(
                    request,
                    buffer.as_mut_ptr() as *mut c_void,
                    want as u32,
                    &mut read,
                )
                .is_err()
                {
                    return None;
                }
                if read == 0 {
                    break;
                }
                body.extend_from_slice(&buffer[..read as usize]);
            }
            drop(handles);
            let truncated = body.len() > max_bytes;
            body.truncate(max_bytes);
            Some(Response {
                status,
                content_type,
                body,
                location,
                truncated,
            })
        }
    }

    pub(crate) fn http_get(
        url: &Url,
        max_bytes: usize,
        deadline: Deadline,
    ) -> Option<HttpResponse> {
        let mut current = url.clone();
        for _ in 0..=MAX_REDIRECTS {
            if deadline.expired() {
                return None;
            }
            let response = fetch_once(&current, max_bytes, deadline)?;
            if (300..400).contains(&response.status) {
                let location = response.location?;
                current = current.join(&location).ok()?;
                // Каждый редирект проверяется заново, как обычный адрес.
                if !url_shape_allowed(&current) {
                    return None;
                }
                continue;
            }
            return Some(HttpResponse {
                status: response.status,
                content_type: response.content_type,
                body: response.body,
                truncated: response.truncated,
            });
        }
        None
    }
}

#[cfg(not(windows))]
mod windows_http {
    use super::*;
    pub(crate) fn http_get(
        _url: &Url,
        _max_bytes: usize,
        _deadline: Deadline,
    ) -> Option<HttpResponse> {
        None
    }
}

pub(crate) struct HttpResponse {
    status: u16,
    content_type: String,
    body: Vec<u8>,
    /// Ответ не поместился в лимит. Для HTML это допустимо.
    truncated: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_candidates_prefers_apple_touch_and_manifest() {
        let page = Url::parse("https://example.com/site/index.html").unwrap();
        let html = r#"
            <link rel="shortcut icon" href="/small.ico" sizes="16x16">
            <link rel="apple-touch-icon" sizes="180x180" href="/apple.png">
            <link rel="icon" type="image/svg+xml" href="/vector.svg">
            <link rel="manifest" href="/site.webmanifest">
        "#;
        let candidates = extract_candidates(html, &page);
        assert_eq!(candidates[0].kind, Kind::Svg);
        assert_eq!(candidates[0].url.as_str(), "https://example.com/vector.svg");
        assert_eq!(candidates[1].kind, Kind::AppleTouch);
        assert_eq!(candidates[1].url.as_str(), "https://example.com/apple.png");
        assert!(candidates.iter().any(|item| item.kind == Kind::Manifest));
        assert!(candidates.iter().any(|item| item.kind == Kind::Fallback));
    }

    #[test]
    fn private_and_non_http_urls_are_rejected() {
        assert!(!url_shape_allowed(
            &Url::parse("file:///C:/temp/icon.png").unwrap()
        ));
        assert!(!url_shape_allowed(
            &Url::parse("http://127.0.0.1/icon.png").unwrap()
        ));
        assert!(!url_shape_allowed(
            &Url::parse("http://192.168.1.1/icon.png").unwrap()
        ));
        assert!(!url_shape_allowed(
            &Url::parse("http://[::1]/icon.png").unwrap()
        ));
        assert!(!url_shape_allowed(
            &Url::parse("http://localhost/icon.png").unwrap()
        ));
        assert!(!url_shape_allowed(
            &Url::parse("http://169.254.169.254/icon.png").unwrap()
        ));
        assert!(!url_shape_allowed(
            &Url::parse("http://user:pass@example.com/i.png").unwrap()
        ));
        // Форма нормального адреса проверяется без обращения к сети.
        assert!(url_shape_allowed(
            &Url::parse("https://example.com/icon.png").unwrap()
        ));
    }

    #[test]
    fn internal_addresses_are_blocked() {
        use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
        let v4 = |a: u8, b: u8, c: u8, d: u8| IpAddr::V4(Ipv4Addr::new(a, b, c, d));
        // Сам компьютер, локальные сети, link-local, CGNAT и служебные.
        assert!(!address_allowed(v4(127, 0, 0, 1)));
        assert!(!address_allowed(v4(10, 1, 2, 3)));
        assert!(!address_allowed(v4(172, 16, 0, 1)));
        assert!(!address_allowed(v4(192, 168, 0, 1)));
        assert!(!address_allowed(v4(169, 254, 169, 254)));
        assert!(!address_allowed(v4(100, 64, 0, 1)));
        assert!(!address_allowed(v4(0, 0, 0, 0)));
        assert!(!address_allowed(v4(224, 0, 0, 1)));
        assert!(!address_allowed(v4(255, 255, 255, 255)));
        assert!(!address_allowed(IpAddr::V6(Ipv6Addr::LOCALHOST)));
        assert!(!address_allowed(IpAddr::V6(Ipv6Addr::new(
            0xfc00, 0, 0, 0, 0, 0, 0, 1
        ))));
        assert!(!address_allowed(IpAddr::V6(Ipv6Addr::new(
            0xfe80, 0, 0, 0, 0, 0, 0, 1
        ))));
        // ::ffff:127.0.0.1 — это тоже локальный адрес.
        assert!(!address_allowed(IpAddr::V6(Ipv6Addr::new(
            0, 0, 0, 0, 0, 0xffff, 0x7f00, 1
        ))));
        // Обычные публичные адреса разрешены.
        assert!(address_allowed(v4(8, 8, 8, 8)));
        assert!(address_allowed(v4(1, 1, 1, 1)));
        let google = Ipv6Addr::new(0x2606, 0x4700, 0, 0, 0, 0, 0, 0x1111);
        assert!(address_allowed(IpAddr::V6(google)));
    }

    #[test]
    fn png_dimensions_are_read_from_ihdr() {
        let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
        bytes.extend_from_slice(&[0, 0, 0, 13]);
        bytes.extend_from_slice(b"IHDR");
        bytes.extend_from_slice(&64u32.to_be_bytes());
        bytes.extend_from_slice(&180u32.to_be_bytes());
        bytes.extend_from_slice(&[8, 6, 0, 0, 0]);
        assert_eq!(png_size(&bytes), Some((64, 180)));
        assert_eq!(sizes_score("16x16 32x32 180x180 any"), 180);
    }

    #[test]
    fn deadline_limits_total_time() {
        let deadline = Deadline::new();
        assert!(!deadline.expired());
        assert!(deadline.slice(Duration::from_secs(30)) <= TOTAL_BUDGET);
        let expired = Deadline {
            end: Instant::now() - Duration::from_secs(1),
        };
        assert!(expired.expired());
        assert_eq!(expired.slice(Duration::from_secs(5)), Duration::ZERO);
    }

    #[test]
    fn names_resolving_to_internal_addresses_are_rejected() {
        // localhost указывает на сам компьютер: такой адрес использовать нельзя.
        assert!(resolve_once("localhost", 80).is_none());
    }

    #[test]
    fn internal_targets_are_never_requested() {
        // Внутренние адреса отбрасываются до любого сетевого запроса.
        assert!(best_icon("http://127.0.0.1/icon.png").is_none());
        assert!(best_icon("http://localhost/icon.png").is_none());
        assert!(best_icon("http://192.168.1.1/icon.png").is_none());
        assert!(best_icon("http://10.0.0.5/icon.png").is_none());
        assert!(best_icon("http://169.254.169.254/latest/meta-data/").is_none());
        assert!(best_icon("http://[::1]/icon.png").is_none());
        assert!(best_icon("file:///C:/Windows/win.ini").is_none());
    }

    #[test]
    fn failed_urls_are_not_retried_immediately() {
        let key = "https://example.invalid/never-works";
        assert!(!failed_recently(key));
        mark_failed(key);
        assert!(failed_recently(key));
        // Другой адрес не блокируется.
        assert!(!failed_recently("https://example.invalid/other"));
    }

    /// Сетевой тест: реальная загрузка иконок. Запускается вручную:
    /// `cargo test -- --ignored --nocapture net_icons`.
    #[test]
    #[ignore = "требует доступ в сеть"]
    fn net_icons_are_fetched_for_real_sites() {
        for target in [
            "https://github.com",
            "https://youtube.com",
            "https://mail.yandex.ru",
        ] {
            let Some(report) = best_icon_report(target) else {
                panic!("иконка для {target} не найдена");
            };
            println!(
                "{target}: страница {} ({} Б), кандидатов {}, иконка {} -> {} {}x{} {} Б ({})",
                report.page_status,
                report.page_bytes,
                report.candidates,
                report.icon_url,
                report.icon_status,
                report.icon.width.unwrap_or(0),
                report.icon.height.unwrap_or(0),
                report.icon_bytes,
                report.format,
            );
        }
    }
}
