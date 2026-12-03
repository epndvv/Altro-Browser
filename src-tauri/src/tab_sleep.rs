//! Решение о том, можно ли усыпить фоновую вкладку.
//!
//! Здесь нет ни WebView2, ни потоков: только чистые правила, которые можно
//! проверить unit-тестами. Всю работу с COM и состоянием браузера делает
//! `state::AppState` и `webview_tweaks`.

use std::time::Duration;

/// Сколько вкладка должна пробыть в фоне, прежде чем её можно усыпить.
pub const SLEEP_AFTER: Duration = Duration::from_secs(5 * 60);
/// Как часто фоновый поток проверяет вкладки.
pub const TICK: Duration = Duration::from_secs(20);
/// Не чаще одного JS-опроса формы на вкладку: скрипт не должен крутиться зря.
pub const PROBE_INTERVAL: Duration = Duration::from_secs(60);

/// Слышно ли, что страница играет звук.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioState {
    Silent,
    Playing,
    /// Старый WebView2 или ошибка COM: на всякий случай не усыпляем.
    Unknown,
}

/// Есть ли на странице несохранённые изменения формы.
///
/// Это только эвристика: WebView2 не предоставляет надёжного API для форм.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormState {
    Clean,
    Dirty,
    /// Проверить не удалось (скрипт не ответил, cross-origin iframe и т. п.).
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SleepAction {
    Suspend,
    Resume,
    None,
}

/// Всё, что нужно знать, чтобы принять решение.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SleepFacts {
    pub has_webview: bool,
    pub active: bool,
    pub hidden_for: Option<Duration>,
    pub suspended: bool,
    /// Поддерживает ли установленный WebView2 `ICoreWebView2_3`.
    pub supports_suspend: bool,
    pub audio: AudioState,
    pub form: FormState,
    pub downloading: bool,
    pub loading: bool,
}

/// Единственное место, где решается судьба вкладки.
///
/// Любое неизвестное состояние трактуется консервативно: вкладка остаётся
/// бодрствовать. Так ошибка проверки не может выключить музыку или потерять
/// введённый текст.
pub fn decide(facts: SleepFacts) -> SleepAction {
    if !facts.has_webview {
        return SleepAction::None;
    }
    if facts.active {
        return if facts.suspended {
            SleepAction::Resume
        } else {
            SleepAction::None
        };
    }
    // Уже спит — пусть спит дальше, пока пользователь не вернётся.
    if facts.suspended {
        return SleepAction::None;
    }
    if !facts.supports_suspend {
        return SleepAction::None;
    }
    if facts.downloading {
        return SleepAction::None;
    }
    if facts.loading {
        return SleepAction::None;
    }
    if facts.audio != AudioState::Silent {
        return SleepAction::None;
    }
    if facts.form != FormState::Clean {
        return SleepAction::None;
    }
    match facts.hidden_for {
        Some(hidden) if hidden >= SLEEP_AFTER => SleepAction::Suspend,
        _ => SleepAction::None,
    }
}

/// Разбирает ответ `ExecuteScript`: WebView2 присылает JSON-строку,
/// например `"clean"` вместе с кавычками.
pub fn parse_form_state(raw: &str) -> FormState {
    match raw.trim().trim_matches('"') {
        "clean" => FormState::Clean,
        "dirty" => FormState::Dirty,
        _ => FormState::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        decide, parse_form_state, AudioState, FormState, SleepAction, SleepFacts, SLEEP_AFTER,
    };
    use std::time::Duration;

    fn facts(hidden: Option<Duration>) -> SleepFacts {
        SleepFacts {
            has_webview: true,
            active: false,
            hidden_for: hidden,
            suspended: false,
            supports_suspend: true,
            audio: AudioState::Silent,
            form: FormState::Clean,
            downloading: false,
            loading: false,
        }
    }

    #[test]
    fn suspends_only_after_five_minutes_hidden() {
        assert_eq!(
            decide(facts(Some(SLEEP_AFTER - Duration::from_secs(1)))),
            SleepAction::None
        );
        assert_eq!(decide(facts(Some(SLEEP_AFTER))), SleepAction::Suspend);
        assert_eq!(decide(facts(None)), SleepAction::None);
    }

    #[test]
    fn never_suspends_active_or_newly_hidden_tab() {
        let mut active = facts(Some(SLEEP_AFTER * 2));
        active.active = true;
        assert_eq!(decide(active), SleepAction::None);

        let mut just_hidden = facts(Some(Duration::from_secs(1)));
        just_hidden.active = false;
        assert_eq!(decide(just_hidden), SleepAction::None);
    }

    #[test]
    fn wakes_suspended_tab_when_it_becomes_active() {
        let mut active = facts(None);
        active.active = true;
        active.suspended = true;
        assert_eq!(decide(active), SleepAction::Resume);

        let mut hidden = facts(Some(SLEEP_AFTER * 3));
        hidden.suspended = true;
        assert_eq!(decide(hidden), SleepAction::None);
    }

    #[test]
    fn skips_audio_downloads_forms_and_loading() {
        for mutate in [
            |value: &mut SleepFacts| value.audio = AudioState::Playing,
            |value: &mut SleepFacts| value.audio = AudioState::Unknown,
            |value: &mut SleepFacts| value.form = FormState::Dirty,
            |value: &mut SleepFacts| value.form = FormState::Unknown,
            |value: &mut SleepFacts| value.downloading = true,
            |value: &mut SleepFacts| value.loading = true,
        ] {
            let mut value = facts(Some(SLEEP_AFTER * 2));
            mutate(&mut value);
            assert_eq!(decide(value), SleepAction::None);
        }
    }

    #[test]
    fn old_runtime_and_missing_webview_do_nothing() {
        let mut old = facts(Some(SLEEP_AFTER * 2));
        old.supports_suspend = false;
        assert_eq!(decide(old), SleepAction::None);

        let mut pending = facts(Some(SLEEP_AFTER * 2));
        pending.has_webview = false;
        assert_eq!(decide(pending), SleepAction::None);
    }

    #[test]
    fn form_probe_result_is_parsed_conservatively() {
        assert_eq!(parse_form_state("\"clean\""), FormState::Clean);
        assert_eq!(parse_form_state(" dirty "), FormState::Dirty);
        assert_eq!(parse_form_state("\"unknown\""), FormState::Unknown);
        assert_eq!(parse_form_state(""), FormState::Unknown);
        assert_eq!(parse_form_state("null"), FormState::Unknown);
    }
}
