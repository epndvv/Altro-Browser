use std::{ffi::OsStr, path::Path};
use tauri::Url;

/// Explorer passes exactly one operand to the registered `--open` verb.
/// Never treat an arbitrary command line or a remote file share as a document.
pub fn target(arg: &OsStr) -> Option<Url> {
    if let Some(url) = arg.to_str().and_then(|s| Url::parse(s).ok()) {
        if matches!(url.scheme(), "http" | "https") && url.has_host() {
            return Some(url);
        }
    }
    let path = Path::new(arg);
    if !path.is_absolute() || !path.extension()?.eq_ignore_ascii_case("html") {
        return None;
    }
    #[cfg(windows)]
    if !matches!(path.components().next(), Some(std::path::Component::Prefix(p)) if matches!(p.kind(), std::path::Prefix::Disk(_))) {
        return None;
    }
    path.is_file().then(|| Url::from_file_path(path).ok()).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_only_accepts_web_or_local_html() {
        assert!(target(OsStr::new("https://example.org/a?q=1")).is_some());
        for value in ["javascript:alert(1)", "altro://settings", "file:///C:/test.html", "relative.html", "--help"] {
            assert!(target(OsStr::new(value)).is_none());
        }
        let path = std::env::temp_dir().join(format!("Altro файл {}.html", std::process::id()));
        std::fs::write(&path, "<title>Altro</title>").unwrap();
        let url = target(path.as_os_str()).unwrap();
        assert_eq!(url.to_file_path().unwrap(), path);
        std::fs::remove_file(path).unwrap();
    }
}
