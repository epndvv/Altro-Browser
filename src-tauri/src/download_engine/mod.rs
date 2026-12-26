//! Многопоточный HTTP(S)-движок загрузок Altro.
//!
//! Идея и структура вдохновлены открытым движком Prism (FortoGraphy/prism-download-manager, MIT):
//! пробный `GET Range: bytes=0-0` проверяет поддержку диапазонов и узнаёт размер, после чего
//! файл режется на куски, а несколько HTTP/1.1-соединений параллельно тянут очередные куски и
//! пишут байты сразу в нужные позиции `.part`-файла. Свободные соединения забирают следующие
//! куски, поэтому один медленный поток не тормозит остальные.
//!
//! Пауза, продолжение, отмена и ошибки сети не зависят от WebView2: уже скачанные куски и
//! таблица прогресса остаются в памяти, поэтому «Продолжить» докачивает только недостающее.
//! WebView2 продолжает исходную загрузку до подтверждения диапазонов и версии файла.
//! Приватные вкладки, POST, одноразовые ссылки и файлы без валидатора остаются в WebView2.

pub(crate) mod browser;
#[cfg(test)]
mod tests;
mod util;
mod worker;

use self::util::{
    check_attachment, classify_reqwest, io_fail, parse_download_url, part_path, publish,
    range_validator, reserve_destination, retry_after, sync_file, Fail,
};
use reqwest::{
    blocking::Client,
    header::{
        HeaderMap, HeaderValue, ACCEPT, ACCEPT_ENCODING, ACCEPT_LANGUAGE, CONTENT_ENCODING,
        IF_RANGE, RANGE, USER_AGENT,
    },
    redirect::Policy,
    Url,
};
use std::{
    collections::HashMap,
    fs::{self, File},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, MutexGuard, OnceLock,
    },
    thread,
    time::{Duration, Instant},
};

/// Столько соединений получает обычная загрузка по умолчанию.
pub const DEFAULT_CONNECTIONS: usize = 8;
pub(crate) const MAX_CONNECTIONS: usize = 16;
/// Минимальный кусок: меньше 256 КиБ дробить невыгодно из-за накладных расходов на запрос.
pub(crate) const MIN_PIECE: u64 = 256 * 1024;
/// Максимальный кусок: ограничивает «хвост» из одного медленного соединения.
pub(crate) const MAX_PIECE: u64 = 4 * 1024 * 1024;
/// Границы кусков выравниваем по 64 КиБ, чтобы не плодить лишние частичные чтения.
pub(crate) const PIECE_ALIGN: u64 = 64 * 1024;
pub(crate) const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Таймаут ожидания заголовков и каждого чтения тела, а не всей загрузки.
pub(crate) const READ_TIMEOUT: Duration = Duration::from_secs(20);
pub(crate) const MAX_ATTEMPTS: u32 = 5;
/// Как часто сообщать о прогрессе в панель загрузок.
pub(crate) const PROGRESS_INTERVAL: Duration = Duration::from_millis(80);

/// Параметры загрузки без cookies, авторизации и адреса страницы-источника.
pub struct Request {
    pub id: String,
    pub url: String,
    /// Куда WebView2 собирался сохранить файл (обычно папка «Загрузки»).
    pub destination: PathBuf,
    pub connections: usize,
}

/// События движка для UI. Вызываются из потоков движка.
pub struct Hooks {
    pub started: Box<dyn Fn(&Path, Option<u64>) + Send + Sync>,
    pub progress: Box<dyn Fn(u64, Option<u64>) + Send + Sync>,
    pub finished: Box<dyn Fn(Finished) + Send + Sync>,
}

/// Итог сеанса движка.
#[derive(Debug, Clone)]
pub enum Finished {
    Completed {
        path: PathBuf,
        size: u64,
    },
    Failed {
        reason: Option<&'static str>,
        can_resume: bool,
    },
    Paused {
        received: u64,
    },
    Cancelled,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Mode {
    Running,
    Paused,
    /// Сеанс завершился ошибкой, но загрузка осталась в реестре и ждёт «Продолжить».
    Idle,
    Completed,
    Cancelled,
}

/// Кусок файла. Пока воркер им владеет, только он двигает `done` (позицию следующего
/// байта к скачиванию); остальные видят кусок занятым через `owner`.
#[derive(Clone, Debug)]
pub(crate) struct Piece {
    pub end: u64,
    pub done: u64,
    pub owner: Option<usize>,
}

pub(crate) struct State {
    pub mode: Mode,
    /// Поток сеанса ещё работает (или вот-вот завершится и сам подхватит продолжение).
    pub session_active: bool,
    pub probed: bool,
    pub rangable: bool,
    /// Итоговый размер (None — сервер не сообщил Content-Length).
    pub total: Option<u64>,
    /// Значение для `If-Range`: сильный ETag или Last-Modified.
    pub validator: Option<String>,
    /// Адрес подтверждённого ответа — по нему идут все запросы кусков.
    pub fetch_url: Url,
    pub pieces: Vec<Piece>,
    pub received: u64,
    /// Сколько соединений разрешено сейчас (уменьшается при 429/503).
    pub limit: usize,
    pub last_reduce: Option<Instant>,
    pub active_claims: usize,
    pub throttled_until: Option<Instant>,
    pub last_progress: Option<Instant>,
    pub error: Option<Fail>,
    /// Сервер неожиданно ответил 200 на Range-запрос — нужен перезапуск с нуля.
    pub restart: bool,
    pub restarts: u32,
    pub file: Option<Arc<File>>,
}

pub(crate) struct Job {
    pub id: String,
    pub url: Url,
    pub final_path: PathBuf,
    pub part_path: PathBuf,
    pub client: Client,
    expected: Option<(u64, String)>,
    pub hooks: Hooks,
    /// Дешёвые флаги для проверки между чтениями без взятия мьютекса.
    pub pause: AtomicBool,
    pub cancel: AtomicBool,
    pub abort: AtomicBool,
    pub state: Mutex<State>,
}

impl Job {
    /// Воркер должен свернуть работу: пауза, отмена или ошибка другого потока.
    pub(crate) fn stopped(&self) -> bool {
        self.pause.load(Ordering::SeqCst)
            || self.cancel.load(Ordering::SeqCst)
            || self.abort.load(Ordering::SeqCst)
    }
}

fn registry() -> &'static Mutex<HashMap<String, Arc<Job>>> {
    static JOBS: OnceLock<Mutex<HashMap<String, Arc<Job>>>> = OnceLock::new();
    JOBS.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(crate) fn lock_jobs() -> MutexGuard<'static, HashMap<String, Arc<Job>>> {
    registry()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub(crate) fn lock_state(job: &Job) -> MutexGuard<'_, State> {
    job.state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn remove_job(id: &str) {
    lock_jobs().remove(id);
}

/// Результат проверки оригинального ответа WebView2. Его клиент и соединение
/// переиспользуются, повторный запрос bytes=0-0 перед стартом не нужен.
pub struct Prepared {
    request: Request,
    client: Client,
    meta: Option<ProbeMeta>,
}

pub fn prepare(request: Request, total: u64, validator: &str) -> Option<Prepared> {
    let url = parse_download_url(&request.url)?;
    if !(MIN_PIECE * 2..=MAX_TOTAL).contains(&total) {
        return None;
    }
    let client = build_client()?;
    // Во время пробы WebView2 продолжает загрузку. Отказ, одноразовая ссылка,
    // редирект или другой ответ оставляют исходный запрос нетронутым.
    let mut response = client
        .get(url)
        .header(RANGE, "bytes=0-0")
        .header(IF_RANGE, validator)
        .timeout(Duration::from_secs(3))
        .send()
        .ok()?;
    let meta = ranged_meta(&response)?;
    if meta.total != Some(total) || meta.validator.as_deref() != Some(validator) {
        return None;
    }
    let mut byte = [0u8; 1];
    std::io::Read::read_exact(&mut response, &mut byte).ok()?;
    if std::io::Read::read(&mut response, &mut byte).ok()? != 0 {
        return None;
    }
    Some(Prepared {
        request,
        client,
        meta: Some(meta),
    })
}

#[cfg(test)]
fn start(request: Request, hooks: Hooks) -> bool {
    let Some(client) = build_client() else {
        return false;
    };
    start_prepared(
        Prepared {
            request,
            client,
            meta: None,
        },
        hooks,
        || true,
    )
}

/// Вызываем take_over только после успешного резервирования файла и запуска потока.
/// До этого момента WebView2 может без потери данных завершить исходный запрос.
pub fn start_prepared(prepared: Prepared, hooks: Hooks, take_over: impl FnOnce() -> bool) -> bool {
    let Prepared {
        request,
        client,
        meta,
    } = prepared;
    let Some(url) = parse_download_url(&request.url) else {
        return false;
    };
    if request.destination.as_os_str().is_empty() || lock_jobs().contains_key(&request.id) {
        return false;
    }
    let Ok((destination, file)) = reserve_destination(&request.destination) else {
        return false;
    };
    let expected = meta
        .as_ref()
        .and_then(|m| Some((m.total?, m.validator.clone()?)));
    let connections = if request.connections == 0 {
        DEFAULT_CONNECTIONS
    } else {
        request.connections.clamp(1, MAX_CONNECTIONS)
    };
    let part_path = part_path(&destination);
    let job = Arc::new(Job {
        id: request.id.clone(),
        url: url.clone(),
        final_path: destination,
        part_path,
        client,
        expected,
        hooks,
        pause: AtomicBool::new(false),
        cancel: AtomicBool::new(false),
        abort: AtomicBool::new(false),
        state: Mutex::new(State {
            mode: Mode::Running,
            session_active: true,
            probed: false,
            rangable: false,
            total: None,
            validator: None,
            fetch_url: url,
            pieces: Vec::new(),
            received: 0,
            limit: connections,
            last_reduce: None,
            active_claims: 0,
            throttled_until: None,
            last_progress: None,
            error: None,
            restart: false,
            restarts: 0,
            file: Some(Arc::new(file)),
        }),
    });
    let (release, ready) = std::sync::mpsc::channel();
    let session_job = job.clone();
    let spawned = thread::Builder::new()
        .name(format!("altro-dl-{}", job.id))
        .spawn(move || {
            if ready.recv().is_ok() {
                run_session(session_job, meta);
            }
        });
    if spawned.is_err() {
        cleanup_part(&job);
        return false;
    }
    {
        let mut jobs = lock_jobs();
        if jobs.contains_key(&request.id) {
            drop(jobs);
            cleanup_part(&job);
            return false;
        }
        jobs.insert(request.id.clone(), job.clone());
    }
    if !take_over() {
        remove_job(&job.id);
        cleanup_part(&job);
        return false;
    }
    (job.hooks.started)(
        &job.final_path,
        job.expected.as_ref().map(|(size, _)| *size),
    );
    let _ = release.send(());
    true
}

fn build_client() -> Option<Client> {
    // reqwest собран с `rustls-no-provider`: провайдер обычно ставит `shield/rules.rs`,
    // но движок не должен зависеть от порядка инициализации (и от тестов).
    static PROVIDER: OnceLock<()> = OnceLock::new();
    PROVIDER.get_or_init(|| {
        #[allow(deprecated)] // rustls 0.23 marks ring as lacking post-quantum support.
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
    let mut headers = HeaderMap::new();
    headers.insert(ACCEPT, HeaderValue::from_static("*/*"));
    headers.insert(
        ACCEPT_LANGUAGE,
        HeaderValue::from_static("ru-RU,ru;q=0.9,en-US;q=0.8,en;q=0.7"),
    );
    // Без сжатия: Content-Length и диапазоны должны считаться в байтах файла.
    headers.insert(ACCEPT_ENCODING, HeaderValue::from_static("identity"));
    headers.insert(USER_AGENT, HeaderValue::from_static("Altro Browser"));
    Client::builder()
        .default_headers(headers)
        // WebView2 уже разрешил редиректы. Не повторяем запрос к другому адресу.
        .redirect(Policy::none())
        .referer(false)
        .connect_timeout(CONNECT_TIMEOUT)
        // Для блокирующего клиента это таймаут заголовков и каждого чтения, не всего файла.
        .timeout(READ_TIMEOUT)
        .http1_only()
        .tcp_nodelay(true)
        .pool_max_idle_per_host(MAX_CONNECTIONS)
        .build()
        .ok()
}

/// Пауза. `true` — загрузка известна движку (пауза будет применена или уже применена).
pub fn pause(id: &str) -> bool {
    let Some(job) = lock_jobs().get(id).cloned() else {
        return false;
    };
    let mut state = lock_state(&job);
    match state.mode {
        Mode::Cancelled | Mode::Completed | Mode::Idle => false,
        Mode::Paused => true,
        Mode::Running => {
            state.mode = Mode::Paused;
            job.pause.store(true, Ordering::SeqCst);
            true
        }
    }
}

/// Продолжение после паузы или сетевой ошибки. Если поток сеанса ещё сворачивается,
/// он сам увидит `Running` и запустит новый круг воркеров; иначе поднимаем новый поток.
pub fn resume(id: &str) -> bool {
    let Some(job) = lock_jobs().get(id).cloned() else {
        return false;
    };
    let spawn = {
        let mut state = lock_state(&job);
        if !matches!(state.mode, Mode::Paused | Mode::Idle) {
            return state.mode == Mode::Running;
        }
        state.mode = Mode::Running;
        state.error = None;
        job.pause.store(false, Ordering::SeqCst);
        job.abort.store(false, Ordering::SeqCst);
        if state.session_active {
            false
        } else {
            state.session_active = true;
            true
        }
    };
    if !spawn {
        return true;
    }
    let session_job = job.clone();
    let spawned = thread::Builder::new()
        .name(format!("altro-dl-{}-resume", job.id))
        .spawn(move || run_session(session_job, None));
    if spawned.is_err() {
        let mut state = lock_state(&job);
        state.session_active = false;
        state.mode = Mode::Idle;
        return false;
    }
    true
}

/// Отмена: воркеры останавливаются, `.part` удаляется, загрузка исчезает из реестра.
/// Если поток сеанса уже завершился (пауза или ошибка), уборку делаем прямо здесь.
pub fn cancel(id: &str) -> bool {
    let Some(job) = lock_jobs().get(id).cloned() else {
        return false;
    };
    let immediate = {
        let mut state = lock_state(&job);
        if state.mode == Mode::Completed {
            return false;
        }
        if state.mode == Mode::Cancelled {
            return true;
        }
        state.mode = Mode::Cancelled;
        state.abort_round();
        job.cancel.store(true, Ordering::SeqCst);
        !state.session_active
    };
    if immediate {
        cleanup_part(&job);
        (job.hooks.finished)(Finished::Cancelled);
        remove_job(id);
    }
    true
}

/// Отменяет все загрузки движка (кнопка «Очистить список»).
pub fn cancel_all() {
    let jobs: Vec<Arc<Job>> = lock_jobs().values().cloned().collect();
    for job in jobs {
        cancel(&job.id);
    }
}

/// Управляет ли движок загрузкой с этим id.
#[cfg(test)]
pub fn is_managed(id: &str) -> bool {
    lock_jobs().contains_key(id)
}

impl State {
    fn abort_round(&mut self) {
        self.error = None;
        self.restart = false;
    }
}

fn cleanup_part(job: &Job) {
    let file = { lock_state(job).file.take() };
    drop(file);
    let _ = fs::remove_file(&job.part_path);
}

fn build_pieces(total: u64, connections: usize) -> Vec<Piece> {
    if total == 0 {
        return Vec::new();
    }
    let divisor = (connections.max(1) as u64) * 6;
    let grant = (total / divisor).clamp(MIN_PIECE, MAX_PIECE);
    let grant = (grant / PIECE_ALIGN).max(1) * PIECE_ALIGN;
    let mut pieces = Vec::with_capacity((total / grant + 1) as usize);
    let mut at = 0u64;
    while at < total {
        let end = at.saturating_add(grant).min(total);
        pieces.push(Piece {
            end,
            done: at,
            owner: None,
        });
        at = end;
    }
    pieces
}

/// Снижает число соединений после 429/503, но не чаще раза в 5 секунд:
/// иначе одновременные ответы всех воркеров мгновенно сожмут пул до одного.
pub(crate) fn reduce_limit(job: &Job) {
    let mut state = lock_state(job);
    let due = state
        .last_reduce
        .map_or(true, |at| at.elapsed() >= Duration::from_secs(5));
    if due {
        state.limit = (state.limit / 2).max(1);
        state.last_reduce = Some(Instant::now());
    }
}

/// Пауза/остановка во время ожидания между попытками. `false` — пора выходить.
pub(crate) fn sleep_interruptible(job: &Job, delay: Duration) -> bool {
    let until = Instant::now() + delay;
    loop {
        if job.stopped() {
            return false;
        }
        let now = Instant::now();
        if now >= until {
            return true;
        }
        thread::sleep((until - now).min(Duration::from_millis(100)));
    }
}

/// Задержка перед повтором: `Retry-After` сервера или экспонента 0.4, 0.8, 1.6, 3.2 с.
pub(crate) fn backoff_delay(attempt: u32, after: Option<Duration>) -> Duration {
    let shift = attempt.saturating_sub(1).min(4);
    let exponential = Duration::from_millis(400).saturating_mul(1u32 << shift);
    after.unwrap_or(exponential).min(Duration::from_secs(30))
}

/// Сообщает панели текущие байты (вызывать под замком состояния, чтобы события шли по порядку).
pub(crate) fn emit_progress(state: &mut State, job: &Job) {
    // Один таймер на весь файл, чтобы восемь соединений не дублировали события UI.
    if state.received != 0
        && state.total != Some(state.received)
        && state
            .last_progress
            .is_some_and(|at| at.elapsed() < PROGRESS_INTERVAL)
    {
        return;
    }
    state.last_progress = (state.received != 0).then(Instant::now);
    (job.hooks.progress)(state.received, state.total);
}

// Ограничение относится только к параллельной таблице кусков. Файлы больше
// этого размера остаются WebView2, даже если сервер прислал невозможный размер.
const MAX_TOTAL: u64 = MAX_PIECE * 1_048_576;

fn ranged_meta(response: &reqwest::blocking::Response) -> Option<ProbeMeta> {
    let headers = response.headers();
    let range = util::content_range(headers)?;
    let total = range.total?;
    if response.status().as_u16() != 206
        || range.first != Some(0)
        || range.last != Some(0)
        || !(1..=MAX_TOTAL).contains(&total)
        || response.content_length().is_some_and(|n| n != 1)
        || headers
            .get(CONTENT_ENCODING)
            .is_some_and(|v| !v.as_bytes().eq_ignore_ascii_case(b"identity"))
    {
        return None;
    }
    Some(ProbeMeta {
        rangable: true,
        total: Some(total),
        validator: Some(range_validator(headers)?),
        fetch_url: response.url().clone(),
        empty: false,
    })
}

pub(crate) struct ProbeMeta {
    pub rangable: bool,
    pub total: Option<u64>,
    pub validator: Option<String>,
    pub fetch_url: Url,
    pub empty: bool,
}

enum ProbeError {
    /// Пауза или отмена во время пробы/ожидания.
    Interrupted,
    Fail(Fail),
}

fn retry_probe(
    job: &Job,
    attempts: &mut u32,
    fail: Fail,
    after: Option<Duration>,
) -> Result<(), ProbeError> {
    *attempts += 1;
    if *attempts >= MAX_ATTEMPTS {
        return Err(ProbeError::Fail(fail));
    }
    if !sleep_interruptible(job, backoff_delay(*attempts, after)) {
        return Err(ProbeError::Interrupted);
    }
    Ok(())
}

/// Пробный запрос одного байта: одновременно проверяет диапазоны, узнаёт полный размер
/// и валидатор для `If-Range`. Тело не читаем — ответ сразу закрывается.
fn probe(job: &Job) -> Result<ProbeMeta, ProbeError> {
    let mut attempts = 0u32;
    loop {
        if job.stopped() {
            return Err(ProbeError::Interrupted);
        }
        let mut request = job.client.get(job.url.clone()).header(RANGE, "bytes=0-0");
        if let Some((_, validator)) = &job.expected {
            request = request.header(IF_RANGE, validator);
        }
        let response = match request.send() {
            Ok(response) => response,
            Err(error) => {
                if job.stopped() {
                    return Err(ProbeError::Interrupted);
                }
                retry_probe(job, &mut attempts, classify_reqwest(&error), None)?;
                continue;
            }
        };
        if let Some(meta) = ranged_meta(&response) {
            if job.expected.as_ref().map_or(true, |(size, validator)| {
                meta.total == Some(*size) && meta.validator.as_ref() == Some(validator)
            }) {
                return Ok(meta);
            }
            return Err(ProbeError::Fail(Fail::new(None, false)));
        }
        let headers = response.headers();
        match response.status().as_u16() {
            200 | 206 | 416 if job.expected.is_none() => {
                let total = match response.status().as_u16() {
                    200 => response.content_length(),
                    416 if util::content_range(headers)
                        .is_some_and(|r| r.first.is_none() && r.total == Some(0)) =>
                    {
                        Some(0)
                    }
                    _ => None,
                };
                return Ok(ProbeMeta {
                    rangable: false,
                    total,
                    validator: None,
                    fetch_url: response.url().clone(),
                    empty: total == Some(0),
                });
            }
            429 | 503 => {
                let after = retry_after(headers);
                drop(response);
                reduce_limit(job);
                retry_probe(job, &mut attempts, Fail::new(Some("offline"), true), after)?;
            }
            401 | 403 => {
                drop(response);
                return Err(ProbeError::Fail(Fail::new(Some("accessDenied"), false)));
            }
            408 | 425 | 500..=599 => {
                drop(response);
                retry_probe(job, &mut attempts, Fail::new(Some("offline"), true), None)?;
            }
            _ => {
                drop(response);
                return Err(ProbeError::Fail(Fail::new(None, false)));
            }
        }
    }
}

fn apply_probe(job: &Job, meta: ProbeMeta) {
    let mut state = lock_state(job);
    if state.probed {
        return;
    }
    // Файл уже принадлежит этому заданию. Ошибка set_len оставляет probed=false,
    // иначе пустой список кусков после «Продолжить» выглядит готовым файлом.
    let Some(file) = &state.file else {
        state.error = Some(Fail::new(None, false));
        return;
    };
    let length = if meta.rangable {
        meta.total.unwrap_or(0)
    } else {
        0
    };
    if let Err(error) = file.set_len(length) {
        state.error = Some(io_fail(&error));
        return;
    }
    state.probed = true;
    state.fetch_url = meta.fetch_url;
    state.rangable = meta.rangable;
    state.total = meta.total;
    state.validator = meta.validator;
    state.received = 0;
    state.pieces.clear();
    if !meta.empty {
        if meta.rangable {
            state.pieces = build_pieces(meta.total.unwrap_or(0), state.limit);
        } else {
            state.pieces.push(Piece {
                end: u64::MAX,
                done: 0,
                owner: None,
            });
        }
    }
    emit_progress(&mut state, job);
}

fn reset_for_restart(state: &mut State, job: &Job) {
    state.restarts += 1;
    state.restart = false;
    state.error = None;
    state.probed = false;
    state.rangable = false;
    state.total = None;
    state.validator = None;
    state.fetch_url = job.url.clone();
    state.pieces.clear();
    state.received = 0;
    state.active_claims = 0;
    job.abort.store(false, Ordering::SeqCst);
}

fn run_session(job: Arc<Job>, mut initial: Option<ProbeMeta>) {
    loop {
        {
            let mut state = lock_state(&job);
            state.error = None;
            state.restart = false;
            job.abort.store(false, Ordering::SeqCst);
        }
        let should_probe = {
            let state = lock_state(&job);
            state.mode == Mode::Running && !state.probed
        };
        if should_probe {
            match initial.take().map_or_else(|| probe(&job), Ok) {
                Ok(meta) => apply_probe(&job, meta),
                Err(ProbeError::Interrupted) => {}
                Err(ProbeError::Fail(fail)) => {
                    let mut state = lock_state(&job);
                    if state.mode == Mode::Running && state.error.is_none() {
                        state.error = Some(fail);
                    }
                    job.abort.store(true, Ordering::SeqCst);
                }
            }
        }
        let run_workers = {
            let mut state = lock_state(&job);
            let runnable = state.mode == Mode::Running && state.probed && state.error.is_none();
            if !runnable {
                false
            } else {
                // Завершённые куски больше не нужны; владельцы прошлого круга уже вышли.
                state.active_claims = 0;
                state.pieces.retain(|piece| piece.done < piece.end);
                for piece in state.pieces.iter_mut() {
                    piece.owner = None;
                }
                if !state.rangable {
                    // Без диапазонов продолжить с середины нельзя: начинаем файл заново.
                    let restart_from_zero =
                        state.pieces.first().is_some_and(|piece| piece.done > 0);
                    if restart_from_zero {
                        if let Some(file) = &state.file {
                            if let Err(error) = file.set_len(0) {
                                state.error = Some(io_fail(&error));
                            }
                        }
                        state.received = 0;
                        if let Some(piece) = state.pieces.first_mut() {
                            piece.done = 0;
                            piece.end = u64::MAX;
                        }
                    }
                }
                state.error.is_none() && !state.pieces.is_empty()
            }
        };
        if run_workers {
            worker::run_round(&job);
        }
        if let Flow::Exit = finish_round(&job) {
            return;
        }
    }
}

enum Flow {
    Continue,
    Exit,
}

fn finish_round(job: &Arc<Job>) -> Flow {
    let mut state = lock_state(job);
    if state.restart {
        reset_for_restart(&mut state, job);
        if state.restarts > 2 {
            state.error = Some(Fail::new(Some("offline"), true));
        }
    }
    if state.mode == Mode::Running
        && state.probed
        && state.error.is_none()
        && state.pieces.iter().all(|piece| piece.done == piece.end)
    {
        drop(state);
        match finalize(job) {
            Ok(Some((path, size))) => {
                (job.hooks.finished)(Finished::Completed { path, size });
                remove_job(&job.id);
                return Flow::Exit;
            }
            Ok(None) => state = lock_state(job),
            Err(fail) => {
                state = lock_state(job);
                state.error = Some(fail);
            }
        }
    }
    match state.mode {
        Mode::Cancelled => {
            state.session_active = false;
            drop(state);
            cleanup_part(job);
            (job.hooks.finished)(Finished::Cancelled);
            remove_job(&job.id);
            Flow::Exit
        }
        Mode::Paused => {
            state.session_active = false;
            let received = state.received;
            drop(state);
            (job.hooks.finished)(Finished::Paused { received });
            Flow::Exit
        }
        Mode::Running if state.error.is_some() => {
            state.mode = Mode::Idle;
            drop(state);
            fail_round(job)
        }
        Mode::Running => Flow::Continue,
        Mode::Idle | Mode::Completed => Flow::Exit,
    }
}

fn fail_round(job: &Arc<Job>) -> Flow {
    let fail = lock_state(job)
        .error
        .clone()
        .unwrap_or(Fail::new(Some("offline"), true));
    if !fail.resumable {
        // После уведомления об окончательной ошибке пользователь уже может
        // повторить загрузку с тем же именем. Освобождаем имя до события.
        cleanup_part(job);
        remove_job(&job.id);
        (job.hooks.finished)(Finished::Failed {
            reason: fail.reason,
            can_resume: false,
        });
        return Flow::Exit;
    }
    // Пока идёт уведомление, «Продолжить» может вернуть сеанс в Running.
    (job.hooks.finished)(Finished::Failed {
        reason: fail.reason,
        can_resume: true,
    });
    let outcome = {
        let mut state = lock_state(job);
        if state.mode == Mode::Cancelled || job.cancel.load(Ordering::SeqCst) {
            state.mode = Mode::Cancelled;
            state.session_active = false;
            Outcome::Cancelled
        } else if state.mode == Mode::Running {
            state.error = None;
            Outcome::Resumed
        } else {
            state.mode = Mode::Idle;
            state.session_active = false;
            Outcome::Stopped
        }
    };
    match outcome {
        Outcome::Resumed => Flow::Continue,
        Outcome::Cancelled => {
            // Пользователь отменил загрузку, пока мы сообщали об ошибке.
            cleanup_part(job);
            (job.hooks.finished)(Finished::Cancelled);
            remove_job(&job.id);
            Flow::Exit
        }
        Outcome::Stopped => Flow::Exit,
    }
}

enum Outcome {
    Resumed,
    Cancelled,
    Stopped,
}

/// Синхронизация и проверка могут занять время. Право на публикацию проверяем
/// ещё раз под тем же замком, что и отмену, непосредственно перед MoveFileW.
fn finalize(job: &Job) -> Result<Option<(PathBuf, u64)>, Fail> {
    let (file, size) = {
        let state = lock_state(job);
        if state.total != Some(state.received) {
            return Err(Fail::new(None, false));
        }
        (state.file.clone(), state.received)
    };
    if let Some(file) = file {
        sync_file(&file).map_err(|error| io_fail(&error))?;
        drop(file);
        lock_state(job).file.take();
    }
    check_attachment(&job.part_path, &job.final_path, &job.url)?;
    if fs::metadata(&job.part_path)
        .map_err(|error| io_fail(&error))?
        .len()
        != size
    {
        return Err(Fail::new(None, false));
    }
    let mut state = lock_state(job);
    if state.mode != Mode::Running {
        return Ok(None);
    }
    let path = publish(&job.part_path, &job.final_path).map_err(|error| io_fail(&error))?;
    state.mode = Mode::Completed;
    state.session_active = false;
    Ok(Some((path, size)))
}
