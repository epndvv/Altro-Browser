//! Вспомогательные функции движка: разбор заголовков, ошибки, запись по смещению.

use reqwest::{
    header::{HeaderMap, ETAG, LAST_MODIFIED},
    Url,
};
use std::{
    fs::{File, OpenOptions},
    io,
    os::windows::fs::FileExt,
    path::{Path, PathBuf},
    time::Duration,
};

/// Причина ошибки в словаре панели загрузок и можно ли продолжить с места остановки.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Fail {
    pub reason: Option<&'static str>,
    pub resumable: bool,
}

impl Fail {
    pub fn new(reason: Option<&'static str>, resumable: bool) -> Self {
        Self { reason, resumable }
    }
}

/// Разбирает `Content-Range: bytes <first>-<last>/<total|*>`.
/// `total = None` означает `*` (размер неизвестен).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ContentRange {
    pub first: Option<u64>,
    pub last: Option<u64>,
    pub total: Option<u64>,
}

pub(crate) fn parse_content_range(value: &str) -> Option<ContentRange> {
    let trimmed = value.trim();
    // Единица измерения регистронезависима, но по стандарту это `bytes`.
    let unit = trimmed.get(..5)?;
    if !unit.eq_ignore_ascii_case("bytes") {
        return None;
    }
    let rest = trimmed[5..].trim_start();
    let (span, total) = rest.split_once('/')?;
    let total = match total.trim() {
        "*" => None,
        other => Some(other.parse::<u64>().ok()?),
    };
    let span = span.trim();
    if span == "*" {
        return Some(ContentRange {
            first: None,
            last: None,
            total,
        });
    }
    let (first, last) = span.split_once('-')?;
    let first = first.trim().parse::<u64>().ok()?;
    let last = last.trim().parse::<u64>().ok()?;
    if last < first || total.is_some_and(|size| last >= size) {
        return None;
    }
    Some(ContentRange {
        first: Some(first),
        last: Some(last),
        total,
    })
}

pub(crate) fn content_range(headers: &HeaderMap) -> Option<ContentRange> {
    parse_content_range(headers.get("content-range")?.to_str().ok()?)
}

/// `If-Range` принимает только сильный ETag или дату Last-Modified.
pub(crate) fn range_validator(headers: &HeaderMap) -> Option<String> {
    if let Some(etag) = headers.get(ETAG).and_then(|value| value.to_str().ok()) {
        let etag = etag.trim();
        if etag.len() >= 2 && etag.starts_with('"') && etag.ends_with('"') {
            return Some(etag.to_string());
        }
    }
    headers
        .get(LAST_MODIFIED)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

/// `Retry-After` в секундах (HTTP-дату не разбираем: серверы загрузок её почти не шлют).
pub(crate) fn retry_after(headers: &HeaderMap) -> Option<Duration> {
    let value = headers.get("retry-after")?.to_str().ok()?.trim();
    let seconds = value.parse::<u64>().ok()?;
    Some(Duration::from_secs(seconds.clamp(1, 30)))
}

fn has_code(error: &io::Error, codes: &[i32]) -> bool {
    error
        .raw_os_error()
        .is_some_and(|code| codes.contains(&code))
}

/// Ошибка файловой системы в терминах панели загрузок.
/// 112 — ERROR_DISK_FULL, 39 — ERROR_HANDLE_DISK_FULL, 28 — ENOSPC.
pub(crate) fn io_fail(error: &io::Error) -> Fail {
    use io::ErrorKind::*;
    let reason = match error.kind() {
        PermissionDenied => Some("accessDenied"),
        TimedOut => Some("timeout"),
        NotFound => None,
        _ if has_code(error, &[112, 39, 28]) => Some("diskFull"),
        _ => None,
    };
    // После освобождения места или снятия блокировки файла продолжение возможно:
    // уже скачанные куски остаются в `.part`.
    Fail {
        reason,
        resumable: !matches!(error.kind(), NotFound),
    }
}

/// Ошибка сетевого запроса reqwest.
pub(crate) fn classify_reqwest(error: &reqwest::Error) -> Fail {
    if error.is_timeout() {
        Fail::new(Some("timeout"), true)
    } else if error.is_builder() {
        Fail::new(Some("securityCheck"), false)
    } else {
        Fail::new(Some("offline"), true)
    }
}

/// Имя для `.part`-файла: `<итоговый путь>.part`.
pub(crate) fn part_path(final_path: &Path) -> PathBuf {
    let mut name = final_path.as_os_str().to_owned();
    name.push(".part");
    PathBuf::from(name)
}

/// Подбираем имя и атомарно занимаем .part, даже если два задания стартовали вместе.
fn candidates(path: &Path) -> impl Iterator<Item = PathBuf> + '_ {
    let stem = path.file_stem().unwrap_or_default();
    (0..10_000u32).map(move |index| {
        if index == 0 {
            return path.to_owned();
        }
        let mut name = stem.to_os_string();
        name.push(format!(" ({index})"));
        if let Some(ext) = path.extension() {
            name.push(".");
            name.push(ext);
        }
        path.with_file_name(name)
    })
}

pub(super) fn reserve_destination(path: &Path) -> io::Result<(PathBuf, File)> {
    for target in candidates(path) {
        if target.try_exists()? {
            continue;
        }
        match OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(part_path(&target))
        {
            Ok(file) => return Ok((target, file)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

/// MoveFileW, в отличие от std::fs::rename, никогда не заменяет чужой файл.
pub(super) fn publish(part: &Path, path: &Path) -> io::Result<PathBuf> {
    use windows::{core::HSTRING, Win32::Storage::FileSystem::MoveFileW};
    let from = HSTRING::from(part);
    for target in candidates(path) {
        match unsafe { MoveFileW(&from, &HSTRING::from(target.as_path())) } {
            Ok(()) => return Ok(target),
            Err(error) => {
                let error = io::Error::from_raw_os_error(error.code().0 & 0xffff);
                if error.kind() != io::ErrorKind::AlreadyExists {
                    return Err(error);
                }
            }
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

/// Перед публикацией отдаём файл системным службам проверки вложений Windows.
pub(super) fn check_attachment(part: &Path, target: &Path, url: &Url) -> Result<(), Fail> {
    use windows::{
        core::HSTRING,
        Win32::{
            System::Com::{
                CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
                COINIT_APARTMENTTHREADED,
            },
            UI::Shell::{AttachmentServices, IAttachmentExecute},
        },
    };
    unsafe {
        // Поток сеанса создан движком и не используется UI WebView2.
        CoInitializeEx(None, COINIT_APARTMENTTHREADED)
            .ok()
            .map_err(|_| Fail::new(Some("securityCheck"), false))?;
        let checked = (|| -> windows::core::Result<()> {
            let service: IAttachmentExecute =
                CoCreateInstance(&AttachmentServices, None, CLSCTX_INPROC_SERVER)?;
            service.SetLocalPath(&HSTRING::from(part))?;
            service.SetFileName(&HSTRING::from(target.file_name().unwrap_or_default()))?;
            service.SetSource(&HSTRING::from(url.as_str()))?;
            service.Save()
        })();
        CoUninitialize();
        checked.map_err(|error| {
            let reason = match error.code().0 as u32 {
                0x800700e1 | 0x800700e2 => "antivirus",
                _ => "securityCheck",
            };
            Fail::new(Some(reason), false)
        })
    }
}

/// Полная запись буфера по смещению: несколько потоков пишут в один файл,
/// не сдвигая общий указатель.
pub(crate) fn write_all_at(file: &File, mut buf: &[u8], mut offset: u64) -> io::Result<()> {
    while !buf.is_empty() {
        match file.seek_write(buf, offset) {
            Ok(0) => {
                return Err(io::Error::new(
                    io::ErrorKind::WriteZero,
                    "не удалось записать данные загрузки",
                ))
            }
            Ok(written) => {
                offset += written as u64;
                buf = &buf[written..];
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

/// Безопасно ли переходить по адресу загрузки: только http/https и без встроенных
/// логина/пароля (движок не должен слать Basic-учётку из URL в лог или Referer).
pub(crate) fn parse_download_url(raw: &str) -> Option<Url> {
    let url = Url::parse(raw).ok()?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    Some(url)
}

/// Принудительно сбрасывает файл на диск перед переименованием.
pub(crate) fn sync_file(file: &File) -> io::Result<()> {
    file.sync_all()
}
