use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use tauri::{Manager, Webview};
use windows::{
    core::PCWSTR,
    Win32::{
        Foundation::{LocalFree, HLOCAL},
        Security::Cryptography::{
            CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
        },
    },
};

type Result<T> = std::result::Result<T, &'static str>;
const STORAGE: &str = "Не удалось открыть или изменить хранилище паролей.";
const CRYPTO: &str = "Windows не удалось обработать запись хранилища.";
const MISSING: &str = "Запись больше не существует.";

#[derive(Serialize, Deserialize)]
struct Entry {
    site: String,
    login: String,
    password: String,
}

#[derive(Serialize)]
pub(crate) struct Account {
    id: i64,
    site: String,
    login: String,
}

// DPAPI uses the current Windows user. Never fall back to plaintext.
fn transform(bytes: &[u8], protect: bool) -> Result<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: bytes.len().try_into().map_err(|_| CRYPTO)?,
        pbData: bytes.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    // Both calls borrow the input and allocate the result with LocalAlloc.
    unsafe {
        if protect {
            CryptProtectData(
                &input,
                PCWSTR::null(),
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input,
                None,
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        }
        .map_err(|_| CRYPTO)?;
        if output.pbData.is_null() {
            return Err(CRYPTO);
        }
        let data = std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize);
        let result = data.to_vec();
        data.fill(0);
        let _ = LocalFree(Some(HLOCAL(output.pbData.cast())));
        Ok(result)
    }
}

fn open(caller: &Webview) -> Result<Connection> {
    if caller.label() != "chrome" {
        return Err("Нет доступа");
    }
    let dir = caller
        .app_handle()
        .path()
        .app_local_data_dir()
        .map_err(|_| STORAGE)?;
    std::fs::create_dir_all(&dir).map_err(|_| STORAGE)?;
    let db = Connection::open(dir.join("passwords.sqlite")).map_err(|_| STORAGE)?;
    init(&db)?;
    Ok(db)
}

fn init(db: &Connection) -> Result<()> {
    db.execute_batch("PRAGMA secure_delete=ON;
        CREATE TABLE IF NOT EXISTS password_exceptions(data BLOB NOT NULL);
        CREATE TABLE IF NOT EXISTS passwords(id INTEGER PRIMARY KEY AUTOINCREMENT, data BLOB NOT NULL);").map_err(|_| STORAGE)
}

fn decode(data: &[u8]) -> Result<Entry> {
    let mut plain = transform(data, false)?;
    let entry = serde_json::from_slice(&plain).map_err(|_| CRYPTO);
    plain.fill(0);
    entry
}

fn accounts(db: &Connection) -> Result<Vec<Account>> {
    let mut stmt = db
        .prepare("SELECT id,data FROM passwords ORDER BY id DESC")
        .map_err(|_| STORAGE)?;
    let mut rows = stmt.query([]).map_err(|_| STORAGE)?;
    let mut result = Vec::new();
    while let Some(row) = rows.next().map_err(|_| STORAGE)? {
        let id = row.get(0).map_err(|_| STORAGE)?;
        let data: Vec<u8> = row.get(1).map_err(|_| STORAGE)?;
        let Entry { site, login, .. } = decode(&data)?;
        result.push(Account { id, site, login });
    }
    Ok(result)
}

fn read(db: &Connection, id: i64) -> Result<String> {
    let data: Vec<u8> = db
        .query_row("SELECT data FROM passwords WHERE id=?", [id], |row| {
            row.get(0)
        })
        .map_err(|_| MISSING)?;
    Ok(decode(&data)?.password)
}

fn save(
    db: &mut Connection,
    id: Option<i64>,
    site: String,
    login: String,
    password: Option<String>,
) -> Result<()> {
    let invalid = "Укажите адрес сайта, например example.com.";
    let site = site.trim();
    if site.is_empty() || site.len() > 2048 || site.starts_with('/') {
        return Err(invalid);
    }
    let url = if site.contains("://") {
        site.to_owned()
    } else {
        format!("https://{site}")
    };
    let url = tauri::Url::parse(&url).map_err(|_| invalid)?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.has_host()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(invalid);
    }
    let site = url.origin().ascii_serialization();
    let login = login.trim().to_owned();
    if login.is_empty() || login.len() > 1024 {
        return Err("Укажите логин.");
    }
    let tx = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|_| STORAGE)?;
    let password = match (id, password) {
        (_, Some(value)) if !value.is_empty() && value.len() <= 16384 => value,
        (Some(key), None) => read(&tx, key)?,
        _ => return Err("Укажите пароль длиной до 16 КБ."),
    };
    if accounts(&tx)?
        .iter()
        .any(|a| Some(a.id) != id && a.site == site && a.login == login)
    {
        return Err("Для этого сайта и логина уже есть пароль.");
    }
    let mut plain = serde_json::to_vec(&Entry {
        site,
        login,
        password,
    })
    .map_err(|_| CRYPTO)?;
    let data = transform(&plain, true);
    plain.fill(0);
    let data = data?;
    if let Some(key) = id {
        if tx
            .execute("UPDATE passwords SET data=? WHERE id=?", params![data, key])
            .map_err(|_| STORAGE)?
            == 0
        {
            return Err(MISSING);
        }
    } else {
        tx.execute("INSERT INTO passwords(data) VALUES (?)", [data])
            .map_err(|_| STORAGE)?;
    }
    tx.commit().map_err(|_| STORAGE)
}

fn delete(db: &Connection, id: i64) -> Result<()> {
    if db
        .execute("DELETE FROM passwords WHERE id=?", [id])
        .map_err(|_| STORAGE)?
        == 0
    {
        return Err(MISSING);
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn password_list(caller: Webview) -> Result<Vec<Account>> {
    accounts(&open(&caller)?)
}
#[tauri::command]
pub(crate) async fn password_read(caller: Webview, id: i64) -> Result<String> {
    read(&open(&caller)?, id)
}
#[tauri::command]
pub(crate) async fn password_save(
    caller: Webview,
    id: Option<i64>,
    site: String,
    login: String,
    password: Option<String>,
) -> Result<()> {
    save(&mut open(&caller)?, id, site, login, password)
}
#[tauri::command]
pub(crate) async fn password_delete(caller: Webview, id: i64) -> Result<()> {
    delete(&open(&caller)?, id)
}

use crate::state::AppState;
use std::sync::{
    atomic::{AtomicU32, Ordering},
    Mutex,
};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum Request {
    Focus { nonce: String },
    New { nonce: String },
    Submit { login: String, password: String },
}
struct Pending {
    token: u32,
    tab: String,
    site: String,
    created: Instant,
    request: Request,
}
static PENDING: Mutex<Option<Pending>> = Mutex::new(None);
static NEXT: AtomicU32 = AtomicU32::new(1);

fn origin(source: &str) -> Option<String> {
    let url = tauri::Url::parse(source).ok()?;
    (url.scheme() == "https" && url.has_host()).then(|| url.origin().ascii_serialization())
}

pub(crate) fn receive(app: &AppHandle, tab: &str, source: &str, payload: &str) {
    if payload.len() > 32768 {
        return;
    }
    let Some(site) = origin(source) else { return };
    let Ok(request) = serde_json::from_str::<Request>(payload) else {
        return;
    };
    let Ok(Some(active)) = app.state::<AppState>().active_webview() else {
        return;
    };
    if active.label() != tab {
        return;
    }
    let Ok(mut slot) = PENDING.lock() else { return };
    if let Some(old) = slot.as_ref() {
        if old.tab == tab
            && old.created.elapsed() < Duration::from_secs(30)
            && matches!(old.request, Request::Submit { .. })
            && !matches!(request, Request::Submit { .. })
        {
            return;
        }
    }
    let token = NEXT.fetch_add(1, Ordering::Relaxed);
    *slot = Some(Pending {
        token,
        tab: tab.into(),
        site,
        created: Instant::now(),
        request,
    });
    drop(slot);
    let _ = app.emit_to("chrome", "altro://password-offer", (token, tab));
}

fn active(caller: &Webview, p: &Pending) -> Result<Webview> {
    caller
        .state::<AppState>()
        .active_webview()
        .ok()
        .flatten()
        .filter(|v| v.label() == p.tab && p.created.elapsed() < Duration::from_secs(60))
        .ok_or("Предложение устарело.")
}

fn excluded(db: &Connection, site: &str) -> Result<bool> {
    let mut stmt = db
        .prepare("SELECT data FROM password_exceptions")
        .map_err(|_| STORAGE)?;
    let mut rows = stmt.query([]).map_err(|_| STORAGE)?;
    while let Some(row) = rows.next().map_err(|_| STORAGE)? {
        let data: Vec<u8> = row.get(0).map_err(|_| STORAGE)?;
        if transform(&data, false)? == site.as_bytes() {
            return Ok(true);
        }
    }
    Ok(false)
}

#[derive(Serialize)]
pub(crate) struct Offer {
    site: String,
    kind: &'static str,
    login: String,
    accounts: Vec<Account>,
}

fn describe(db: &Connection, p: &Pending) -> Result<Option<Offer>> {
    if excluded(db, &p.site)? {
        return Ok(None);
    }
    let mut offer = Offer {
        site: p.site.clone(),
        kind: "focus",
        login: String::new(),
        accounts: vec![],
    };
    match &p.request {
        Request::Submit { login, password } => {
            let login = login.trim();
            if login.is_empty()
                || password.is_empty()
                || login.len() > 1024
                || password.len() > 16384
            {
                return Ok(None);
            }
            offer.login = login.into();
            offer.kind = "save";
            if let Some(a) = accounts(db)?
                .into_iter()
                .find(|a| a.site == p.site && a.login == login)
            {
                if read(db, a.id)? == *password {
                    return Ok(None);
                }
                offer.kind = "update";
                offer.accounts.push(a);
            }
        }
        Request::Focus { .. } => {
            offer.accounts = accounts(db)?
                .into_iter()
                .filter(|a| a.site == p.site)
                .collect()
        }
        Request::New { .. } => offer.kind = "new",
    }
    Ok(Some(offer))
}

#[tauri::command]
pub(crate) async fn password_offer(caller: Webview, token: u32) -> Result<Option<Offer>> {
    let db = open(&caller)?;
    let mut slot = PENDING.lock().map_err(|_| STORAGE)?;
    let Some(p) = slot.as_ref().filter(|p| p.token == token) else {
        return Ok(None);
    };
    active(&caller, p)?;
    let result = describe(&db, p)?;
    if result.is_none() {
        *slot = None;
    }
    Ok(result)
}

#[tauri::command]
pub(crate) async fn password_reset_exceptions(caller: Webview) -> Result<()> {
    open(&caller)?
        .execute("DELETE FROM password_exceptions", [])
        .map_err(|_| STORAGE)?;
    Ok(())
}

#[tauri::command]
pub(crate) async fn password_action(
    caller: Webview,
    token: u32,
    action: String,
    id: Option<i64>,
    generated: Option<String>,
) -> Result<()> {
    let mut db = open(&caller)?;
    let p = {
        let mut slot = PENDING.lock().map_err(|_| STORAGE)?;
        if slot.as_ref().map(|p| p.token) != Some(token) {
            return Err(MISSING);
        }
        slot.take().ok_or(MISSING)?
    };
    if action == "dismiss" {
        return Ok(());
    }
    let view = active(&caller, &p)?;
    match p.request {
        Request::Submit { login, password } => {
            if action == "never" {
                db.execute(
                    "INSERT INTO password_exceptions(data) VALUES (?)",
                    [transform(p.site.as_bytes(), true)?],
                )
                .map_err(|_| STORAGE)?;
                return Ok(());
            }
            if action != "save" {
                return Err(MISSING);
            }
            if let Some(key) = id {
                if !accounts(&db)?
                    .iter()
                    .any(|a| a.id == key && a.site == p.site && a.login == login.trim())
                {
                    return Err(MISSING);
                }
            }
            save(&mut db, id, p.site, login, Some(password))
        }
        Request::Focus { nonce } | Request::New { nonce } => {
            let (login, password) = match action.as_str() {
                "fill" => {
                    let a = accounts(&db)?
                        .into_iter()
                        .find(|a| Some(a.id) == id && a.site == p.site)
                        .ok_or(MISSING)?;
                    (a.login, read(&db, a.id)?)
                }
                "generate" => (String::new(), generated.ok_or(MISSING)?),
                _ => return Err(MISSING),
            };
            // Check the live document at execution time too, including redirects.
            if view.url().ok().and_then(|u| origin(u.as_str())).as_ref() != Some(&p.site) {
                return Err(MISSING);
            }
            let site = serde_json::json!(p.site);
            let detail = serde_json::json!({"nonce":nonce,"login":login,"password":password});
            view.eval(format!("if(location.origin === {site}) window.dispatchEvent(new CustomEvent('altro-password-choice', {{detail:{detail}}}))")).map_err(|_|STORAGE)?;
            let _ = view.set_focus();
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn offers_are_origin_scoped_and_respect_exceptions() {
        assert!(origin("http://example.org").is_none());
        let mut db = Connection::open_in_memory().unwrap();
        init(&db).unwrap();
        let site = origin("https://example.org/login").unwrap();
        let mut p = Pending {
            site: site.clone(),
            tab: "tab-1".into(),
            token: 1,
            created: Instant::now(),
            request: Request::Submit {
                login: "sample".into(),
                password: "first".into(),
            },
        };
        assert_eq!(describe(&db, &p).unwrap().unwrap().kind, "save");
        save(
            &mut db,
            None,
            site.clone(),
            "sample".into(),
            Some("first".into()),
        )
        .unwrap();
        assert!(describe(&db, &p).unwrap().is_none());
        p.request = Request::Submit {
            login: "sample".into(),
            password: "second".into(),
        };
        assert_eq!(describe(&db, &p).unwrap().unwrap().kind, "update");
        p.request = Request::Focus {
            nonce: "test".into(),
        };
        assert_eq!(describe(&db, &p).unwrap().unwrap().accounts.len(), 1);
        p.site = "https://sub.example.org".into();
        assert!(describe(&db, &p).unwrap().unwrap().accounts.is_empty());
        db.execute(
            "INSERT INTO password_exceptions VALUES (?)",
            [transform(p.site.as_bytes(), true).unwrap()],
        )
        .unwrap();
        assert!(describe(&db, &p).unwrap().is_none());
    }
    #[test]
    fn encrypted_lifecycle() {
        let mut db = Connection::open_in_memory().unwrap();
        init(&db).unwrap();
        let secret = " тест-Password-123 ";
        save(
            &mut db,
            None,
            "Example.org/path?q=1".into(),
            "user@example.org".into(),
            Some(secret.into()),
        )
        .unwrap();
        let data: Vec<u8> = db
            .query_row("SELECT data FROM passwords", [], |row| row.get(0))
            .unwrap();
        for value in [secret, "example.org", "user@example.org"] {
            assert!(!data.windows(value.len()).any(|x| x == value.as_bytes()));
        }
        let list = accounts(&db).unwrap();
        assert_eq!(list[0].site, "https://example.org");
        assert!(!serde_json::to_string(&list).unwrap().contains(secret));
        let id = list[0].id;
        assert!(save(
            &mut db,
            None,
            "example.org".into(),
            list[0].login.clone(),
            Some("dup".into())
        )
        .is_err());
        save(
            &mut db,
            Some(id),
            "example.org".into(),
            "other".into(),
            None,
        )
        .unwrap();
        assert_eq!(read(&db, id).unwrap(), secret);
        save(
            &mut db,
            Some(id),
            "example.org".into(),
            "other".into(),
            Some("changed".into()),
        )
        .unwrap();
        assert_eq!(read(&db, id).unwrap(), "changed");
        delete(&db, id).unwrap();
        assert!(read(&db, id).is_err());
        assert!(accounts(&db).unwrap().is_empty());
    }
    #[test]
    fn rejects_invalid_entries() {
        let mut db = Connection::open_in_memory().unwrap();
        init(&db).unwrap();
        for site in [
            "",
            "file:///tmp",
            "https://user:pass@example.org",
            "bad host",
        ] {
            assert!(save(
                &mut db,
                None,
                site.into(),
                "user".into(),
                Some("test".into())
            )
            .is_err());
        }
        assert!(save(&mut db, None, "example.org".into(), "user".into(), None).is_err());
        assert!(decode(b"corrupt").is_err());
    }
}
