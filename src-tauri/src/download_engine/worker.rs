//! Воркеры загрузки: забирают куски из таблицы, тянут их по HTTP Range и пишут в `.part`.

use super::util::{classify_reqwest, content_range, io_fail, retry_after};
use super::{
    backoff_delay, emit_progress, lock_state, reduce_limit, sleep_interruptible, Fail, Job, Mode,
    State, MAX_ATTEMPTS, MAX_CONNECTIONS,
};
use reqwest::{
    blocking::Response,
    header::{CONTENT_ENCODING, CONTENT_LENGTH, ETAG, IF_RANGE, LAST_MODIFIED, RANGE},
};
use std::{
    fs::File,
    io::Read,
    sync::{atomic::Ordering, Arc},
    thread,
    time::{Duration, Instant},
};

const READ_CHUNK: usize = 64 * 1024;
/// У диапазонов счётчик неудач обнуляется после мегабайта новых подтверждённых байтов.
const ATTEMPT_RESET_BYTES: u64 = 1024 * 1024;

struct Claim {
    index: usize,
    end: u64,
    rangable: bool,
}

enum WorkerError {
    /// Пауза, отмена или остановка из-за ошибки другого воркера.
    Stopped,
    /// Сервер перестал отдавать диапазоны или файл изменился — нужен перезапуск с нуля.
    Stale,
    /// Кусок уже освобождён: сервер потребовал сократить число запросов.
    YieldedToLimit,
    Fatal(Fail),
}

/// Запускает круг воркеров и ждёт, пока все выйдут.
pub(super) fn run_round(job: &Arc<Job>) {
    let workers = {
        let state = lock_state(job);
        if !state.rangable {
            1
        } else {
            state
                .limit
                .clamp(1, MAX_CONNECTIONS)
                .min(state.pieces.len().max(1))
        }
    };
    let mut handles = Vec::with_capacity(workers);
    for worker in 0..workers {
        let thread_job = job.clone();
        let spawned = thread::Builder::new()
            .name(format!("altro-dl-{}-{worker}", job.id))
            .spawn(move || worker_loop(thread_job, worker));
        match spawned {
            Ok(handle) => handles.push(handle),
            Err(_) => {
                let mut state = lock_state(job);
                if state.error.is_none() {
                    state.error = Some(Fail::new(Some("offline"), true));
                }
                job.abort.store(true, Ordering::SeqCst);
                break;
            }
        }
    }
    for handle in handles {
        let _ = handle.join();
    }
}

fn worker_loop(job: Arc<Job>, worker: usize) {
    loop {
        if job.stopped() {
            return;
        }
        let Some(claim) = claim_piece(&job, worker) else {
            return;
        };
        match download_piece(&job, &claim) {
            Ok(()) => complete_piece(&job, &claim),
            Err(WorkerError::Stopped) => {
                release_piece(&job, &claim);
                return;
            }
            Err(WorkerError::YieldedToLimit) => return,
            Err(WorkerError::Stale) => {
                let mut state = lock_state(&job);
                release_piece_locked(&mut state, &claim);
                if state.mode != Mode::Cancelled {
                    state.error = None;
                    state.restart = true;
                }
                drop(state);
                job.abort.store(true, Ordering::SeqCst);
                return;
            }
            Err(WorkerError::Fatal(fail)) => {
                let mut state = lock_state(&job);
                release_piece_locked(&mut state, &claim);
                if state.error.is_none() && !state.restart {
                    state.error = Some(fail);
                }
                drop(state);
                job.abort.store(true, Ordering::SeqCst);
                return;
            }
        }
    }
}

fn claim_piece(job: &Job, worker: usize) -> Option<Claim> {
    let mut state = lock_state(job);
    if state.mode != Mode::Running || job.stopped() || state.error.is_some() || state.restart {
        return None;
    }
    if !state.rangable {
        if worker != 0 {
            return None;
        }
        let piece = state.pieces.first_mut()?;
        if piece.done >= piece.end || piece.owner.is_some() {
            return None;
        }
        piece.owner = Some(worker);
        let end = piece.end;
        state.active_claims += 1;
        return Some(Claim {
            index: 0,
            end,
            rangable: false,
        });
    }
    if state.active_claims >= state.limit {
        return None;
    }
    // Свободный воркер берёт первый незанятый недокачанный кусок: быстрые соединения
    // уходят вперёд по файлу, а медленные спокойно доезжают свои куски.
    let index = state
        .pieces
        .iter()
        .position(|piece| piece.owner.is_none() && piece.done < piece.end)?;
    state.pieces[index].owner = Some(worker);
    state.active_claims += 1;
    Some(Claim {
        index,
        end: state.pieces[index].end,
        rangable: true,
    })
}

/// Ошибка попытки: решаем, повторять ли с задержкой. `Ok(())` — можно пробовать снова.
fn retry(
    job: &Job,
    attempts: &mut u32,
    fail: Fail,
    after: Option<Duration>,
) -> Result<(), WorkerError> {
    if !fail.resumable {
        return Err(WorkerError::Fatal(fail));
    }
    *attempts += 1;
    if *attempts >= MAX_ATTEMPTS {
        return Err(WorkerError::Fatal(fail));
    }
    if !sleep_interruptible(job, backoff_delay(*attempts, after)) {
        return Err(WorkerError::Stopped);
    }
    Ok(())
}

fn throttle(job: &Job, claim: &Claim, delay: Duration, repeated: bool) -> bool {
    reduce_limit(job);
    let mut state = lock_state(job);
    let until = Instant::now() + delay;
    state.throttled_until = Some(
        state
            .throttled_until
            .map_or(until, |current| current.max(until)),
    );
    // Повторный отказ при уже уменьшенном пуле: сервер может принимать только один запрос.
    if repeated {
        state.limit = 1;
    }
    yield_to_limit(&mut state, claim)
}

fn yield_to_limit(state: &mut State, claim: &Claim) -> bool {
    if state.active_claims <= state.limit {
        return false;
    }
    release_piece_locked(state, claim);
    true
}

fn identity_encoded(response: &Response) -> bool {
    response
        .headers()
        .get_all(CONTENT_ENCODING)
        .iter()
        .all(|value| {
            value.to_str().is_ok_and(|value| {
                value
                    .split(',')
                    .all(|coding| coding.trim().eq_ignore_ascii_case("identity"))
            })
        })
}

fn valid_range_response(
    response: &Response,
    from: u64,
    end: u64,
    total: Option<u64>,
    validator: Option<&str>,
) -> bool {
    let headers = response.headers();
    let Some(range) = content_range(headers) else {
        return false;
    };
    if total.is_none()
        || range.first != Some(from)
        || range.last != Some(end - 1)
        || range.total != total
    {
        return false;
    }
    if let Some(validator) = validator {
        let header = if validator.starts_with('"') {
            ETAG
        } else {
            LAST_MODIFIED
        };
        // Ответ на If-Range может не повторять валидатор. Если вернул его, он должен совпасть.
        if !headers
            .get_all(header)
            .iter()
            .all(|value| value.to_str().is_ok_and(|value| value.trim() == validator))
        {
            return false;
        }
    }
    let expected_length = end - from;
    headers.get_all(CONTENT_LENGTH).iter().all(|value| {
        value
            .to_str()
            .ok()
            .and_then(|value| value.trim().parse::<u64>().ok())
            == Some(expected_length)
    }) && identity_encoded(response)
}

fn download_piece(job: &Job, claim: &Claim) -> Result<(), WorkerError> {
    let file = {
        let state = lock_state(job);
        state.file.clone()
    };
    let Some(file) = file else {
        return Err(WorkerError::Fatal(Fail::new(None, false)));
    };
    let mut attempts = 0u32;
    let mut new_bytes = 0u64;
    let mut throttled = false;
    let mut buffer = vec![0u8; READ_CHUNK];

    'attempt: loop {
        if job.stopped() {
            return Err(WorkerError::Stopped);
        }
        let (from, fetch_url, validator, total, throttled_until) = {
            let mut state = lock_state(job);
            if yield_to_limit(&mut state, claim) {
                return Err(WorkerError::YieldedToLimit);
            }
            let Some(piece) = state.pieces.get(claim.index) else {
                return Err(WorkerError::Stopped);
            };
            if piece.done >= piece.end {
                return Ok(());
            }
            (
                piece.done,
                state.fetch_url.clone(),
                state.validator.clone(),
                state.total,
                state.throttled_until,
            )
        };
        if let Some(wait) =
            throttled_until.and_then(|until| until.checked_duration_since(Instant::now()))
        {
            if !sleep_interruptible(job, wait) {
                return Err(WorkerError::Stopped);
            }
            continue 'attempt;
        }

        let mut request = job.client.get(fetch_url);
        if claim.rangable {
            request = request.header(RANGE, format!("bytes={from}-{}", claim.end - 1));
            if let Some(value) = validator.as_deref() {
                request = request.header(IF_RANGE, value);
            }
        }
        let mut response = match request.send() {
            Ok(response) => response,
            Err(error) => {
                if job.stopped() {
                    return Err(WorkerError::Stopped);
                }
                retry(job, &mut attempts, classify_reqwest(&error), None)?;
                continue 'attempt;
            }
        };

        match response.status().as_u16() {
            206 if claim.rangable => {
                if !valid_range_response(&response, from, claim.end, total, validator.as_deref()) {
                    return Err(WorkerError::Stale);
                }
            }
            206 => return Err(WorkerError::Stale),
            200 => {
                if claim.rangable {
                    // Сервер проигнорировал Range (или не совпал If-Range).
                    return Err(WorkerError::Stale);
                }
                if !identity_encoded(&response) {
                    return Err(WorkerError::Fatal(Fail::new(None, false)));
                }
                let mut state = lock_state(job);
                let length = response.content_length();
                if state.total != length {
                    state.total = length;
                    emit_progress(&mut state, job);
                }
            }
            416 if claim.rangable => return Err(WorkerError::Stale),
            401 | 403 => return Err(WorkerError::Fatal(Fail::new(Some("accessDenied"), false))),
            429 | 503 => {
                let after = retry_after(response.headers());
                drop(response);
                if throttle(job, claim, backoff_delay(attempts + 1, after), throttled) {
                    return Err(WorkerError::YieldedToLimit);
                }
                throttled = true;
                retry(job, &mut attempts, Fail::new(Some("offline"), true), after)?;
                continue 'attempt;
            }
            408 | 425 | 500..=599 => {
                drop(response);
                retry(job, &mut attempts, Fail::new(Some("offline"), true), None)?;
                continue 'attempt;
            }
            _ => return Err(WorkerError::Fatal(Fail::new(None, false))),
        }

        // Читаем тело и пишем каждый блок в нужную позицию `.part`-файла.
        let mut position = from;
        loop {
            if job.stopped() {
                return Err(WorkerError::Stopped);
            }
            match response.read(&mut buffer) {
                Ok(0) => {
                    if !claim.rangable {
                        // Соединение закрылось раньше Content-Length — начинаем
                        // единственный поток заново, а не считаем файл целым.
                        let expected = lock_state(job).total;
                        if expected.is_some_and(|total| position < total) {
                            retry(job, &mut attempts, Fail::new(Some("offline"), true), None)?;
                            restart_single_stream(job, &file, claim)?;
                            continue 'attempt;
                        }
                        return Ok(());
                    }
                    if position == claim.end {
                        advance(job, claim, position);
                        return Ok(());
                    }
                    // Соединение закрылось раньше обещанного диапазона — дотягиваем остаток.
                    retry(job, &mut attempts, Fail::new(Some("offline"), true), None)?;
                    continue 'attempt;
                }
                Ok(read) => {
                    if claim.rangable && read as u64 > claim.end - position {
                        return Err(WorkerError::Stale);
                    }
                    if let Err(error) = super::util::write_all_at(&file, &buffer[..read], position)
                    {
                        return Err(WorkerError::Fatal(io_fail(&error)));
                    }
                    position += read as u64;
                    // Последний байт учитываем после конца HTTP-тела: до этого нельзя исключить
                    // лишние байты или ошибку завершения ответа без Content-Length.
                    let confirmed = if claim.rangable && position == claim.end {
                        position - 1
                    } else {
                        position
                    };
                    let newly_received = advance(job, claim, confirmed);
                    if claim.rangable {
                        new_bytes += newly_received;
                        if new_bytes >= ATTEMPT_RESET_BYTES {
                            attempts = 0;
                            new_bytes = 0;
                        }
                    }
                }
                Err(error) => {
                    if job.stopped() {
                        return Err(WorkerError::Stopped);
                    }
                    let timed_out = matches!(
                        error.kind(),
                        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                    );
                    let fail = if timed_out {
                        Fail::new(Some("timeout"), true)
                    } else {
                        Fail::new(Some("offline"), true)
                    };
                    drop(response);
                    retry(job, &mut attempts, fail, None)?;
                    if !claim.rangable {
                        // Без Range повтор возможен только с начала файла.
                        restart_single_stream(job, &file, claim)?;
                    }
                    continue 'attempt;
                }
            }
        }
    }
}

/// Сбрасывает единственный поток в начало: `.part` усекается, прогресс обнуляется.
fn restart_single_stream(job: &Job, file: &File, claim: &Claim) -> Result<(), WorkerError> {
    let mut state = lock_state(job);
    file.set_len(0)
        .map_err(|error| WorkerError::Fatal(io_fail(&error)))?;
    if let Some(piece) = state.pieces.get_mut(claim.index) {
        piece.done = 0;
        piece.end = u64::MAX;
    }
    state.received = 0;
    emit_progress(&mut state, job);
    Ok(())
}

/// Фиксирует новые записанные байты куска. Вызывается под замком состояния,
/// чтобы события прогресса не обгоняли друг друга.
fn advance(job: &Job, claim: &Claim, new_done: u64) -> u64 {
    let mut state = lock_state(job);
    let Some(piece) = state.pieces.get_mut(claim.index) else {
        return 0;
    };
    let done = new_done.min(piece.end);
    let delta = done.saturating_sub(piece.done);
    piece.done = done;
    state.received += delta;
    emit_progress(&mut state, job);
    delta
}

fn complete_piece(job: &Job, claim: &Claim) {
    let mut state = lock_state(job);
    if !claim.rangable {
        if let Some(piece) = state.pieces.get_mut(claim.index) {
            // Конец потока без Content-Length: фактический размер становится итоговым.
            piece.end = piece.done;
            state.total = Some(piece.done);
        }
    }
    release_piece_locked(&mut state, claim);
    emit_progress(&mut state, job);
}

fn release_piece_locked(state: &mut State, claim: &Claim) {
    if let Some(piece) = state.pieces.get_mut(claim.index) {
        if piece.owner.take().is_some() {
            state.active_claims -= 1;
        }
    }
}

fn release_piece(job: &Job, claim: &Claim) {
    let mut state = lock_state(job);
    release_piece_locked(&mut state, claim);
    emit_progress(&mut state, job);
}
