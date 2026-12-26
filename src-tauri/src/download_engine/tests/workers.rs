use super::*;

fn spawn_worker_server(
    serve: impl Fn(&mut TcpStream, &HashMap<String, String>) + Send + Sync + 'static,
) -> (String, ServerControl) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("тестовый порт");
    listener.set_nonblocking(true).expect("nonblocking");
    let address = listener.local_addr().expect("local_addr");
    let stop = Arc::new(AtomicBool::new(false));
    let listener_stop = stop.clone();
    let serve = Arc::new(serve);
    let accept = thread::spawn(move || {
        while !listener_stop.load(Ordering::SeqCst) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    stream.set_nonblocking(false).expect("blocking");
                    let serve = serve.clone();
                    thread::spawn(move || {
                        if let Some((_, headers)) = read_request(&mut stream) {
                            serve(&mut stream, &headers);
                        }
                        thread::sleep(Duration::from_millis(30));
                        let _ = stream.shutdown(std::net::Shutdown::Write);
                        let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
                        let mut sink = [0u8; 64];
                        while matches!(stream.read(&mut sink), Ok(read) if read > 0) {}
                    });
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(3));
                }
                Err(error) => panic!("ошибка тестового сервера: {error}"),
            }
        }
    });
    (
        format!("http://{address}"),
        ServerControl {
            stop,
            listener: Some(accept),
        },
    )
}

fn write_range(stream: &mut TcpStream, body: &[u8], start: usize, end: usize) {
    let length = (end - start + 1).to_string();
    let range = format!("bytes {start}-{end}/{}", body.len());
    write_head(
        stream,
        206,
        &[
            ("Content-Range", &range),
            ("Content-Length", &length),
            ("ETag", ETAG),
        ],
    );
    write_body(stream, &body[start..=end], None);
}

#[test]
fn malformed_range_cannot_complete_with_unverified_bytes() {
    for fault in [
        "first",
        "last",
        "total",
        "length",
        "validator",
        "encoding",
        "extra-body",
    ] {
        let body = expected_body(32 * 1024);
        let size = body.len();
        let sent_fault = Arc::new(AtomicBool::new(false));
        let guarded_from_zero = Arc::new(AtomicBool::new(false));
        let sent = sent_fault.clone();
        let guarded = guarded_from_zero.clone();
        let (url, _server) = spawn_worker_server(move |stream, headers| {
            let range = headers
                .get("range")
                .and_then(|value| parse_range(value, size));
            match range {
                Some(RangeSpec::Partial(0, 0)) => write_range(stream, &body, 0, 0),
                Some(RangeSpec::Partial(start, end)) if !sent.swap(true, Ordering::SeqCst) => {
                    guarded.store(
                        start == 0 && headers.get("if-range").is_some_and(|value| value == ETAG),
                        Ordering::SeqCst,
                    );
                    let first = if fault == "first" { start + 1 } else { start };
                    let last = if fault == "last" { end - 1 } else { end };
                    let total = if fault == "total" { size + 1 } else { size };
                    let range = format!("bytes {first}-{last}/{total}");
                    let etag = if fault == "validator" {
                        "\"changed\""
                    } else {
                        ETAG
                    };
                    let length = if matches!(fault, "extra-body" | "length") {
                        size + 1
                    } else {
                        size
                    };
                    let content_length = length.to_string();
                    let mut headers = vec![("Content-Range", range.as_str()), ("ETag", etag)];
                    if fault != "extra-body" {
                        headers.push(("Content-Length", &content_length));
                    }
                    if fault == "encoding" {
                        headers.push(("Content-Encoding", "gzip"));
                    }
                    write_head(stream, 206, &headers);
                    write_body(stream, &vec![0xff; length], None);
                }
                Some(RangeSpec::Partial(start, end)) => write_range(stream, &body, start, end),
                _ => {
                    write_head(stream, 200, &[("Content-Length", &size.to_string())]);
                    write_body(stream, &body, None);
                }
            }
        });
        let id = format!("dl-worker-malformed-{fault}");
        let dir = test_dir(&id);
        let mut probe = hooks();
        assert!(start(
            request(&id, url, &dir.join("file.bin"), 2),
            probe.hooks.take().unwrap()
        ));
        let path = completed_path(&probe, size);
        assert!(
            sent_fault.load(Ordering::SeqCst),
            "случай {fault} не достиг воркера"
        );
        assert!(
            guarded_from_zero.load(Ordering::SeqCst),
            "нет If-Range с нуля для {fault}"
        );
        assert_eq!(
            fs::read(path).unwrap(),
            expected_body(size),
            "случай {fault}"
        );
        let _ = fs::remove_dir_all(dir);
    }
}

#[test]
fn repeated_single_stream_prefix_does_not_reset_retry_budget() {
    const SIZE: usize = 2 * 1024 * 1024;
    let attempts = Arc::new(AtomicUsize::new(0));
    let hits = attempts.clone();
    let prefix = vec![0x42; 1536 * 1024];
    let (url, _server) = spawn_worker_server(move |stream, headers| {
        write_head(stream, 200, &[("Content-Length", &SIZE.to_string())]);
        if !headers.contains_key("range") {
            hits.fetch_add(1, Ordering::SeqCst);
            write_body(stream, &prefix, None);
        }
    });
    let id = "dl-worker-full-prefix";
    let dir = test_dir(id);
    let path = dir.join("file.bin");
    let mut probe = hooks();
    assert!(start(
        request(id, url, &path, 8),
        probe.hooks.take().unwrap()
    ));
    let result = probe.finished.recv_timeout(Duration::from_secs(15));
    let _ = cancel(id);
    assert!(
        matches!(
            result,
            Ok(Finished::Failed {
                can_resume: true,
                ..
            })
        ),
        "{result:?}"
    );
    assert_eq!(
        attempts.load(Ordering::SeqCst),
        super::super::MAX_ATTEMPTS as usize
    );
    assert!(!path.exists());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn throttling_releases_claims_while_the_allowed_connection_finishes() {
    let body = expected_body(1024 * 1024);
    let size = body.len();
    let active = AtomicBool::new(false);
    let first = AtomicBool::new(true);
    let rejected = Arc::new(AtomicUsize::new(0));
    let refusals = rejected.clone();
    let (url, _server) = spawn_worker_server(move |stream, headers| {
        let range = headers
            .get("range")
            .and_then(|value| parse_range(value, size));
        let Some(RangeSpec::Partial(start, end)) = range else {
            write_head(stream, 404, &[("Content-Length", "0")]);
            return;
        };
        if start == 0 && end == 0 {
            write_range(stream, &body, start, end);
        } else if active.swap(true, Ordering::SeqCst) {
            refusals.fetch_add(1, Ordering::SeqCst);
            write_head(stream, 503, &[("Content-Length", "0")]);
        } else {
            if first.swap(false, Ordering::SeqCst) {
                thread::sleep(Duration::from_secs(7));
            }
            write_range(stream, &body, start, end);
            active.store(false, Ordering::SeqCst);
        }
    });
    let id = "dl-worker-throttled";
    let dir = test_dir(id);
    let mut probe = hooks();
    assert!(start(
        request(id, url, &dir.join("file.bin"), 8),
        probe.hooks.take().unwrap()
    ));
    let path = completed_path(&probe, size);
    assert!(rejected.load(Ordering::SeqCst) > 0);
    assert_eq!(fs::read(path).unwrap(), expected_body(size));
    let _ = fs::remove_dir_all(dir);
}
