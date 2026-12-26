//! Тесты движка на локальном HTTP-сервере: диапазоны, один поток, пауза/продолжение,
//! отмена, 503 с повтором, пустой файл, ошибка 404 и ответ без Content-Length.

mod workers;

use super::util::parse_content_range;
use super::{cancel, is_managed, pause, resume, start, Finished, Hooks, Request};
use std::{
    collections::HashMap,
    fs,
    io::{Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        mpsc::{self, Receiver, Sender},
        Arc, Barrier, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

const ETAG: &str = "\"altro-test-v1\"";

fn pattern(index: usize) -> u8 {
    ((index.wrapping_mul(31).wrapping_add(index >> 8)) ^ (index >> 16)) as u8
}

fn expected_body(size: usize) -> Vec<u8> {
    (0..size).map(pattern).collect()
}

struct ServerControl {
    stop: Arc<AtomicBool>,
    listener: Option<thread::JoinHandle<()>>,
}

impl Drop for ServerControl {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(listener) = self.listener.take() {
            let _ = listener.join();
        }
    }
}

fn spawn_server() -> (String, Arc<ServerControl>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("не удалось открыть тестовый порт");
    listener.set_nonblocking(true).expect("nonblocking");
    let addr: SocketAddr = listener.local_addr().expect("local_addr");
    let stop = Arc::new(AtomicBool::new(false));
    let accept_stop = stop.clone();
    let hits = Arc::new(AtomicUsize::new(0));
    let accept_thread = thread::spawn(move || {
        while !accept_stop.load(Ordering::SeqCst) {
            match listener.accept() {
                Ok((stream, _)) => {
                    // На Windows принятый сокет наследует nonblocking от слушающего.
                    let _ = stream.set_nonblocking(false);
                    let connection_hits = hits.clone();
                    thread::spawn(move || handle_connection(stream, &connection_hits));
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(3));
                }
                Err(_) => break,
            }
        }
    });
    let control = Arc::new(ServerControl {
        stop,
        listener: Some(accept_thread),
    });
    (format!("http://{addr}"), control)
}

fn read_request(stream: &mut TcpStream) -> Option<(String, HashMap<String, String>)> {
    let mut data = Vec::new();
    let mut buffer = [0u8; 1024];
    loop {
        let read = stream.read(&mut buffer).ok()?;
        if read == 0 {
            return None;
        }
        data.extend_from_slice(&buffer[..read]);
        if data.windows(4).any(|window| window == b"\r\n\r\n") {
            break;
        }
        if data.len() > 64 * 1024 {
            return None;
        }
    }
    let text = String::from_utf8_lossy(&data);
    let mut lines = text.split("\r\n");
    let mut parts = lines.next()?.split_whitespace();
    let _method = parts.next()?;
    let path = parts.next()?.to_string();
    let mut headers = HashMap::new();
    for line in lines {
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_string());
        }
    }
    Some((path, headers))
}

fn write_head(stream: &mut TcpStream, status: u16, headers: &[(&str, &str)]) {
    let reason = match status {
        200 => "OK",
        206 => "Partial Content",
        404 => "Not Found",
        416 => "Range Not Satisfiable",
        503 => "Service Unavailable",
        _ => "Status",
    };
    let mut head = format!("HTTP/1.1 {status} {reason}\r\nConnection: close\r\n");
    for (name, value) in headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    let _ = stream.write_all(head.as_bytes());
}

fn write_body(stream: &mut TcpStream, body: &[u8], pause: Option<Duration>) {
    for chunk in body.chunks(16 * 1024) {
        if stream.write_all(chunk).is_err() {
            return;
        }
        if let Some(delay) = pause {
            thread::sleep(delay);
        }
    }
}

enum RangeSpec {
    Partial(usize, usize),
    Unsatisfiable,
}

fn parse_range(value: &str, size: usize) -> Option<RangeSpec> {
    let spec = value.trim().strip_prefix("bytes=")?;
    let (start, end) = spec.split_once('-')?;
    let start: usize = start.trim().parse().ok()?;
    if start >= size {
        return Some(RangeSpec::Unsatisfiable);
    }
    let end = if end.trim().is_empty() {
        size - 1
    } else {
        end.trim().parse::<usize>().ok()?.min(size - 1)
    };
    if end < start {
        return Some(RangeSpec::Unsatisfiable);
    }
    Some(RangeSpec::Partial(start, end))
}

fn handle_connection(mut stream: TcpStream, hits: &AtomicUsize) {
    serve(&mut stream, hits);
    // На Windows закрытие сокета с непереданными данными может отправить RST
    // или потерять хвост ответа. Даём ядру отправить остаток, полузакрываем
    // соединение и ждём, пока клиент дочитает ответ до конца.
    thread::sleep(Duration::from_millis(30));
    let _ = stream.shutdown(std::net::Shutdown::Write);
    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
    let mut sink = [0u8; 64];
    while matches!(stream.read(&mut sink), Ok(read) if read > 0) {}
}

fn serve(stream: &mut TcpStream, hits: &AtomicUsize) {
    let Some((path, headers)) = read_request(stream) else {
        return;
    };
    let mut segments = path.trim_start_matches('/').split('/');
    let kind = segments.next().unwrap_or("");
    let size: usize = segments
        .next()
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    match kind {
        "redirect" => write_head(
            stream,
            302,
            &[
                ("Location", &format!("/range/{size}")),
                ("Content-Length", "0"),
            ],
        ),
        "missing" => write_head(stream, 404, &[("Content-Length", "0")]),
        "empty" => {
            if headers.contains_key("range") {
                write_head(
                    stream,
                    416,
                    &[("Content-Range", "bytes */0"), ("Content-Length", "0")],
                );
            } else {
                write_head(stream, 200, &[("Content-Length", "0")]);
            }
        }
        "range" | "slow" | "flaky" => {
            let hit = hits.fetch_add(1, Ordering::SeqCst);
            if kind == "flaky" && hit % 4 == 3 {
                write_head(stream, 503, &[("Content-Length", "0")]);
                return;
            }
            let if_range_ok = headers
                .get("if-range")
                .map_or(true, |value| value.as_str() == ETAG);
            if if_range_ok {
                if let Some(spec) = headers
                    .get("range")
                    .and_then(|value| parse_range(value, size))
                {
                    match spec {
                        RangeSpec::Partial(start, end) => {
                            let body: Vec<_> = (start..=end).map(pattern).collect();
                            let range = format!("bytes {start}-{end}/{size}");
                            let length = body.len().to_string();
                            write_head(
                                stream,
                                206,
                                &[
                                    ("Content-Range", &range),
                                    ("Content-Length", &length),
                                    ("ETag", ETAG),
                                    ("Accept-Ranges", "bytes"),
                                ],
                            );
                            // ~0.8 МБ/с на соединение: пауза и отмена успевают застать середину.
                            let delay = (kind == "slow").then(|| Duration::from_millis(20));
                            write_body(stream, &body, delay);
                            return;
                        }
                        RangeSpec::Unsatisfiable => {
                            let range = format!("bytes */{size}");
                            write_head(
                                stream,
                                416,
                                &[
                                    ("Content-Range", &range),
                                    ("Content-Length", "0"),
                                    ("ETag", ETAG),
                                ],
                            );
                            return;
                        }
                    }
                }
            }
            let length = size.to_string();
            write_head(
                stream,
                200,
                &[
                    ("Content-Length", &length),
                    ("ETag", ETAG),
                    ("Accept-Ranges", "bytes"),
                ],
            );
            write_body(stream, &expected_body(size), None);
        }
        "drop" | "stale" => {
            let hit = hits.fetch_add(1, Ordering::SeqCst);
            let body = expected_body(size);
            let spec = headers
                .get("range")
                .and_then(|value| parse_range(value, size));
            let ignore_range = kind == "stale" && hit == 2;
            if let (Some(RangeSpec::Partial(start, end)), false) = (spec, ignore_range) {
                let slice = &body[start..=end];
                let range = format!("bytes {start}-{end}/{size}");
                let length = slice.len().to_string();
                write_head(
                    stream,
                    206,
                    &[
                        ("Content-Range", &range),
                        ("Content-Length", &length),
                        ("ETag", ETAG),
                        ("Accept-Ranges", "bytes"),
                    ],
                );
                if kind == "drop" && hit == 1 {
                    // Обрыв на середине куска: движок должен запросить остаток с места обрыва.
                    let partial = &slice[..slice.len().min(96 * 1024)];
                    write_body(stream, partial, None);
                } else {
                    write_body(stream, slice, None);
                }
            } else {
                let length = body.len().to_string();
                write_head(
                    stream,
                    200,
                    &[
                        ("Content-Length", &length),
                        ("ETag", ETAG),
                        ("Accept-Ranges", "bytes"),
                    ],
                );
                write_body(stream, &body, None);
            }
        }
        "norange" => {
            let body = expected_body(size);
            let length = body.len().to_string();
            write_head(stream, 200, &[("Content-Length", &length)]);
            write_body(stream, &body, None);
        }
        "chunked" => {
            // Ни Content-Length, ни диапазонов: размер станет известен только по EOF.
            write_head(stream, 200, &[]);
            write_body(stream, &expected_body(size), None);
        }
        _ => write_head(stream, 404, &[("Content-Length", "0")]),
    }
}

fn test_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("altro-dl-test-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("не удалось создать каталог теста");
    dir
}

struct Probe {
    hooks: Option<Hooks>,
    finished: Receiver<Finished>,
    received: Arc<AtomicU64>,
    _sender: Arc<Mutex<Sender<Finished>>>,
}

fn hooks() -> Probe {
    let (sender, finished) = mpsc::channel();
    let sender = Arc::new(Mutex::new(sender));
    let sender_for_hook = sender.clone();
    let received = Arc::new(AtomicU64::new(0));
    let received_for_hook = received.clone();
    let hooks = Hooks {
        started: Box::new(|_, _| {}),
        progress: Box::new(move |bytes, _total| {
            received_for_hook.store(bytes, Ordering::SeqCst);
        }),
        finished: Box::new(move |result| {
            if let Ok(sender) = sender_for_hook.lock() {
                let _ = sender.send(result);
            }
        }),
    };
    Probe {
        hooks: Some(hooks),
        finished,
        received,
        _sender: sender,
    }
}

fn request(id: &str, url: String, destination: &Path, connections: usize) -> Request {
    Request {
        id: id.to_string(),
        url,
        destination: destination.to_path_buf(),
        connections,
    }
}

fn recv(probe: &Probe, timeout: Duration) -> Finished {
    probe
        .finished
        .recv_timeout(timeout)
        .expect("движок не прислал итог вовремя")
}

fn completed_path(probe: &Probe, size: usize) -> PathBuf {
    match recv(probe, Duration::from_secs(20)) {
        Finished::Completed { path, size: done } => {
            assert_eq!(done, size as u64);
            path
        }
        other => panic!("ожидалось Completed, пришло {other:?}"),
    }
}

fn wait_until(timeout: Duration, condition: impl Fn() -> bool) -> bool {
    let started = Instant::now();
    while started.elapsed() < timeout {
        if condition() {
            return true;
        }
        thread::sleep(Duration::from_millis(5));
    }
    condition()
}

#[test]
fn content_range_parser_reads_all_forms() {
    let range = parse_content_range("bytes 0-0/12345").expect("range");
    assert_eq!(
        (range.first, range.last, range.total),
        (Some(0), Some(0), Some(12345))
    );
    let unknown = parse_content_range("bytes 10-19/*").expect("range");
    assert_eq!(
        (unknown.first, unknown.last, unknown.total),
        (Some(10), Some(19), None)
    );
    let empty = parse_content_range("bytes */0").expect("range");
    assert_eq!(
        (empty.first, empty.last, empty.total),
        (None, None, Some(0))
    );
    assert!(parse_content_range("items 0-1/2").is_none());
    assert!(parse_content_range("bytes 5-1/9").is_none());
}

#[test]
fn ranged_download_runs_in_parallel_and_matches() {
    let (base, _server) = spawn_server();
    let dir = test_dir("ranged");
    let destination = dir.join("archive.bin");
    let size = 3_000_000usize;
    let mut probe = hooks();
    assert!(start(
        request("dl-ranged", format!("{base}/range/{size}"), &destination, 4),
        probe.hooks.take().expect("hooks")
    ));
    match recv(&probe, Duration::from_secs(20)) {
        Finished::Completed { path, size: done } => {
            assert_eq!(done, size as u64);
            assert_eq!(path, destination);
        }
        other => panic!("ожидалось Completed, пришло {other:?}"),
    }
    assert_eq!(fs::read(&destination).expect("файл"), expected_body(size));
    assert!(!dir.join("archive.bin.part").exists());
    assert_eq!(probe.received.load(Ordering::SeqCst), size as u64);
    assert!(wait_until(Duration::from_secs(2), || !is_managed(
        "dl-ranged"
    )));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn server_without_ranges_is_downloaded_as_single_stream() {
    let (base, _server) = spawn_server();
    let dir = test_dir("norange");
    let destination = dir.join("plain.dat");
    let size = 700_000usize;
    let mut probe = hooks();
    assert!(start(
        request(
            "dl-norange",
            format!("{base}/norange/{size}"),
            &destination,
            8
        ),
        probe.hooks.take().expect("hooks")
    ));
    match recv(&probe, Duration::from_secs(20)) {
        Finished::Completed { size: done, .. } => assert_eq!(done, size as u64),
        other => panic!("ожидалось Completed, пришло {other:?}"),
    }
    assert_eq!(fs::read(&destination).expect("файл"), expected_body(size));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn unknown_length_stream_finishes_at_eof() {
    let (base, _server) = spawn_server();
    let dir = test_dir("chunked");
    let destination = dir.join("stream.dat");
    let size = 300_000usize;
    let mut probe = hooks();
    assert!(start(
        request(
            "dl-chunked",
            format!("{base}/chunked/{size}"),
            &destination,
            8
        ),
        probe.hooks.take().expect("hooks")
    ));
    match recv(&probe, Duration::from_secs(20)) {
        Finished::Completed { size: done, .. } => assert_eq!(done, size as u64),
        other => panic!("ожидалось Completed, пришло {other:?}"),
    }
    assert_eq!(fs::read(&destination).expect("файл"), expected_body(size));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn empty_file_completes() {
    let (base, _server) = spawn_server();
    let dir = test_dir("empty");
    let destination = dir.join("zero.bin");
    let mut probe = hooks();
    assert!(start(
        request("dl-empty", format!("{base}/empty"), &destination, 8),
        probe.hooks.take().expect("hooks")
    ));
    match recv(&probe, Duration::from_secs(10)) {
        Finished::Completed { size, .. } => assert_eq!(size, 0),
        other => panic!("ожидалось Completed, пришло {other:?}"),
    }
    assert_eq!(fs::metadata(&destination).expect("файл").len(), 0);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn http_error_fails_without_resume() {
    let (base, _server) = spawn_server();
    let dir = test_dir("missing");
    let destination = dir.join("nope.bin");
    let mut probe = hooks();
    assert!(start(
        request("dl-missing", format!("{base}/missing"), &destination, 8),
        probe.hooks.take().expect("hooks")
    ));
    match recv(&probe, Duration::from_secs(10)) {
        Finished::Failed { can_resume, .. } => assert!(!can_resume),
        other => panic!("ожидалось Failed, пришло {other:?}"),
    }
    assert!(!destination.exists());
    assert!(!dir.join("nope.bin.part").exists());
    assert!(wait_until(Duration::from_secs(2), || !is_managed(
        "dl-missing"
    )));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn server_throttling_503_is_retried() {
    let (base, _server) = spawn_server();
    let dir = test_dir("flaky");
    let destination = dir.join("flaky.bin");
    let size = 1_000_000usize;
    let mut probe = hooks();
    assert!(start(
        request("dl-flaky", format!("{base}/flaky/{size}"), &destination, 8),
        probe.hooks.take().expect("hooks")
    ));
    match recv(&probe, Duration::from_secs(25)) {
        Finished::Completed { size: done, .. } => assert_eq!(done, size as u64),
        other => panic!("ожидалось Completed, пришло {other:?}"),
    }
    assert_eq!(fs::read(&destination).expect("файл"), expected_body(size));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn pause_keeps_partial_data_and_resume_finishes() {
    let (base, _server) = spawn_server();
    let dir = test_dir("pause");
    let destination = dir.join("slow.bin");
    let size = 4_000_000usize;
    let mut probe = hooks();
    assert!(start(
        request("dl-pause", format!("{base}/slow/{size}"), &destination, 8),
        probe.hooks.take().expect("hooks")
    ));
    assert!(wait_until(Duration::from_secs(10), || probe
        .received
        .load(Ordering::SeqCst)
        >= 150_000));
    assert!(pause("dl-pause"));
    let paused_at = match recv(&probe, Duration::from_secs(10)) {
        Finished::Paused { received } => received,
        other => panic!("ожидалось Paused, пришло {other:?}"),
    };
    assert!(paused_at >= 150_000);
    assert!(
        paused_at < size as u64,
        "пауза должна застать загрузку незавершённой"
    );
    assert!(is_managed("dl-pause"));
    assert!(!destination.exists());

    assert!(resume("dl-pause"));
    match recv(&probe, Duration::from_secs(20)) {
        Finished::Completed { size: done, .. } => assert_eq!(done, size as u64),
        other => panic!("ожидалось Completed после продолжения, пришло {other:?}"),
    }
    assert_eq!(fs::read(&destination).expect("файл"), expected_body(size));
    assert!(!dir.join("slow.bin.part").exists());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cancel_stops_workers_and_removes_part_file() {
    let (base, _server) = spawn_server();
    let dir = test_dir("cancel");
    let destination = dir.join("cancelled.bin");
    let size = 4_000_000usize;
    let mut probe = hooks();
    assert!(start(
        request("dl-cancel", format!("{base}/slow/{size}"), &destination, 8),
        probe.hooks.take().expect("hooks")
    ));
    assert!(wait_until(Duration::from_secs(10), || probe
        .received
        .load(Ordering::SeqCst)
        > 50_000));
    assert!(cancel("dl-cancel"));
    let outcome = recv(&probe, Duration::from_secs(10));
    assert!(
        matches!(outcome, Finished::Cancelled),
        "ожидалась отмена, пришло {outcome:?}"
    );
    assert!(wait_until(Duration::from_secs(5), || !is_managed(
        "dl-cancel"
    )));
    assert!(!dir.join("cancelled.bin.part").exists());
    assert!(!destination.exists());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn dropped_piece_connection_is_resumed_from_offset() {
    let (base, _server) = spawn_server();
    let dir = test_dir("drop");
    let destination = dir.join("resumed.bin");
    let size = 600_000usize;
    let mut probe = hooks();
    assert!(start(
        request("dl-drop", format!("{base}/drop/{size}"), &destination, 2),
        probe.hooks.take().expect("hooks")
    ));
    match recv(&probe, Duration::from_secs(20)) {
        Finished::Completed { size: done, .. } => assert_eq!(done, size as u64),
        other => panic!("ожидалось Completed, пришло {other:?}"),
    }
    assert_eq!(fs::read(&destination).expect("файл"), expected_body(size));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn stale_range_reply_restarts_download_from_zero() {
    let (base, _server) = spawn_server();
    let dir = test_dir("stale");
    let destination = dir.join("restarted.bin");
    let size = 700_000usize;
    let mut probe = hooks();
    // Одно соединение делает порядок запросов предсказуемым: проба, первый кусок,
    // затем «изменившийся» ответ 200 на Range — движок обязан начать заново.
    assert!(start(
        request("dl-stale", format!("{base}/stale/{size}"), &destination, 1),
        probe.hooks.take().expect("hooks")
    ));
    match recv(&probe, Duration::from_secs(20)) {
        Finished::Completed { size: done, .. } => assert_eq!(done, size as u64),
        other => panic!("ожидалось Completed, пришло {other:?}"),
    }
    assert_eq!(fs::read(&destination).expect("файл"), expected_body(size));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn existing_destination_gets_a_free_name() {
    let (base, _server) = spawn_server();
    let dir = test_dir("collision");
    let destination = dir.join("report.pdf");
    fs::write(&destination, b"old file").expect("старый файл");
    let size = 400_000usize;
    let mut probe = hooks();
    assert!(start(
        request(
            "dl-collision",
            format!("{base}/range/{size}"),
            &destination,
            4
        ),
        probe.hooks.take().expect("hooks")
    ));
    match recv(&probe, Duration::from_secs(20)) {
        Finished::Completed { path, size: done } => {
            assert_eq!(done, size as u64);
            assert_eq!(path, dir.join("report (1).pdf"));
        }
        other => panic!("ожидалось Completed, пришло {other:?}"),
    }
    assert_eq!(fs::read(&destination).expect("старый файл"), b"old file");
    assert_eq!(
        fs::read(dir.join("report (1).pdf")).expect("новый файл"),
        expected_body(size)
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn concurrent_downloads_to_the_same_destination_preserve_both_files() {
    let (base, _server) = spawn_server();
    let dir = test_dir("concurrent-destination");
    let destination = dir.join("archive.bin");
    let ready = Barrier::new(2);
    let first_size = 640 * 1024;
    let second_size = 960 * 1024;
    let download = |id, size| {
        let mut probe = hooks();
        let request = request(id, format!("{base}/slow/{size}"), &destination, 1);
        ready.wait();
        assert!(start(request, probe.hooks.take().expect("hooks")));
        completed_path(&probe, size)
    };

    let (first, second) = thread::scope(|scope| {
        let first = scope.spawn(|| download("dl-concurrent-first", first_size));
        let second = scope.spawn(|| download("dl-concurrent-second", second_size));
        (first.join().unwrap(), second.join().unwrap())
    });
    assert_ne!(first, second);
    assert_eq!(
        fs::read(first).expect("первый файл"),
        expected_body(first_size)
    );
    assert_eq!(
        fs::read(second).expect("второй файл"),
        expected_body(second_size)
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn http_error_preserves_an_existing_part_file() {
    let (base, _server) = spawn_server();
    let dir = test_dir("foreign-part");
    let destination = dir.join("missing.bin");
    let part = dir.join("missing.bin.part");
    let original = b"part of another download";
    fs::write(&part, original).expect("чужой временный файл");
    let mut probe = hooks();
    let id = "dl-foreign-part";

    assert!(start(
        request(id, format!("{base}/missing"), &destination, 1),
        probe.hooks.take().expect("hooks"),
    ));
    let outcome = recv(&probe, Duration::from_secs(10));
    assert!(matches!(
        outcome,
        Finished::Failed {
            can_resume: false,
            ..
        }
    ));
    assert!(wait_until(Duration::from_secs(2), || !is_managed(id)));
    assert!(!destination.exists());
    assert_eq!(fs::read(part).expect("чужой временный файл"), original);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn destination_created_during_download_is_preserved() {
    let (base, _server) = spawn_server();
    let dir = test_dir("late-destination");
    let destination = dir.join("archive.bin");
    let original = b"file created by another program";
    let size = 1024 * 1024;
    let id = "dl-late-destination";
    let mut probe = hooks();

    assert!(start(
        request(id, format!("{base}/slow/{size}"), &destination, 1),
        probe.hooks.take().expect("hooks"),
    ));
    assert!(wait_until(Duration::from_secs(10), || probe
        .received
        .load(Ordering::SeqCst)
        > 50_000));
    assert!(pause(id));
    match recv(&probe, Duration::from_secs(10)) {
        Finished::Paused { received } => assert!((1..size as u64).contains(&received)),
        other => panic!("ожидалось Paused, пришло {other:?}"),
    }

    assert!(!destination.exists());
    fs::write(&destination, original).expect("файл от другой программы");
    assert!(resume(id));
    let completed = completed_path(&probe, size);
    assert_ne!(completed, destination);
    assert_eq!(fs::read(destination).expect("чужой файл"), original);
    assert_eq!(
        fs::read(completed).expect("скачанный файл"),
        expected_body(size)
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
#[ignore = "локальный замер скорости при ограничении на соединение"]
fn benchmark_slow_one_vs_eight_connections() {
    let (base, _server) = spawn_server();
    let dir = test_dir("benchmark-slow");
    let size = 3 * 1024 * 1024;
    let expected = expected_body(size);
    let mut runs = [(1, Vec::new()), (8, Vec::new())];

    for round in 1..=3 {
        for (connections, samples) in &mut runs {
            let id = format!("dl-benchmark-{connections}-{round}");
            let destination = dir.join(format!("{id}.bin"));
            let request = request(
                &id,
                format!("{base}/slow/{size}"),
                &destination,
                *connections,
            );
            let mut probe = hooks();
            let started = Instant::now();
            assert!(start(request, probe.hooks.take().expect("hooks")));
            let path = completed_path(&probe, size);
            samples.push(started.elapsed());
            assert_eq!(fs::read(path).expect("скачанный файл"), expected);
        }
    }

    for (connections, mut samples) in runs {
        samples.sort_unstable();
        let median = samples[1].as_secs_f64();
        let speed = (size as f64 / (1024.0 * 1024.0)) / median;
        println!("Соединений: {connections}; медиана: {median:.3} с, {speed:.2} МиБ/с");
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn takeover_requires_same_version_and_a_valid_range() {
    let (base, _server) = spawn_server();
    let dir = test_dir("takeover");
    let path = dir.join("native.bin");
    let id = "dl-takeover";
    let size = 800_000;
    let check = |route: &str, total: u64, validator: &str| {
        super::prepare(
            request(id, format!("{base}/{route}/{size}"), &path, 8),
            total,
            validator,
        )
    };
    for route in ["redirect", "missing", "norange", "empty"] {
        assert!(check(route, size, ETAG).is_none(), "{route}");
    }
    assert!(check("range", size, "\"different\"").is_none());
    assert!(check("range", size + 1, ETAG).is_none());
    let prepared = check("range", size, ETAG).expect("preflight");
    let mut probe = hooks();
    // В момент передачи нативная загрузка успела завершиться.
    assert!(!super::start_prepared(
        prepared,
        probe.hooks.take().unwrap(),
        || false
    ));
    assert!(!is_managed(id));
    assert!(!path.exists() && !super::part_path(&path).exists());
    let prepared = check("range", size, ETAG).expect("preflight");
    let mut probe = hooks();
    assert!(super::start_prepared(
        prepared,
        probe.hooks.take().unwrap(),
        || true
    ));
    let completed = completed_path(&probe, size as usize);
    assert_eq!(fs::read(completed).unwrap(), expected_body(size as usize));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn download_url_rejects_embedded_credentials() {
    for invalid in [
        "file:///tmp/file",
        "https://name@site.test/file",
        "https://name:pass@site.test/file",
    ] {
        assert!(super::parse_download_url(invalid).is_none());
    }
    assert!(super::parse_download_url("https://site.test/file").is_some());
}
