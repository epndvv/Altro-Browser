import { invoke } from "@tauri-apps/api/core";
import { applySnapshot, applyTheme, clearHistory, extensionNames, historyTotal, paletteOpen, searchEngine, theme } from "../../store/app";
import { checkForUpdates, runningVersion, updatePhase, updateStatusText, whatsNewOpen } from "../../updater";
import { Icon } from "../ui/Icon";
import { showImport } from "../Welcome";
import { isDesktop, type BrowserSnapshot } from "../../ipc/bridge";
import { BookmarkImport } from "./BookmarkImport";
import { Passwords } from "./Passwords";
import { ShieldSettings } from "../Shield/Shield";

const hotkeys = [
  ["Ctrl+T", "Новая вкладка"],
  ["Ctrl+Tab / Ctrl+Shift+Tab", "Следующая / предыдущая вкладка"],
  ["Ctrl+1…8 / Ctrl+9", "Вкладка по номеру / последняя"],
  ["Ctrl+колесо / + / − / 0", "Масштаб страницы / сброс"],
  ["Ctrl+W", "Закрыть вкладку"],
  ["Ctrl+L", "Адресная строка"],
  ["Ctrl+K", "Командная палитра"],
  ["Ctrl+D", "Закладка"],
  ["Ctrl+H", "История"],
  ["Ctrl+J", "Загрузки"],
  ["Ctrl+R", "Обновить"],
  ["Esc", "Остановить загрузку страницы"],
  ["Alt+← / →", "Назад / вперёд"],
];

export function SettingsPage() {
  return (
    <main class="internal-page">
      <div class="internal-inner settings">
        <div class="internal-heading">
          <Icon name="command" size={20} />
          <h1>Настройки</h1>
        </div>

        <section class="settings-section">
          <h2>Внешний вид</h2>
          <div class="settings-row">
            <span>
              <strong>Тема</strong>
              <small>Только нейтральные тона</small>
            </span>
            <div class="segmented">
              <button
                type="button"
                class={theme.value === "dark" ? "is-on" : ""}
                onClick={() => applyTheme("dark")}
              >
                <Icon name="moon" size={13} /> Тёмная
              </button>
              <button
                type="button"
                class={theme.value === "light" ? "is-on" : ""}
                onClick={() => applyTheme("light")}
              >
                <Icon name="sun" size={13} /> Светлая
              </button>
            </div>
          </div>
        </section>

        <ShieldSettings />
        {isDesktop && navigator.userAgent.includes("Windows") && <Passwords />}

        <section class="settings-section">
          <h2>Данные</h2>
          {isDesktop && <div class="settings-row">
            <span><strong>Перенос из другого браузера</strong>
              <small>Закладки, вкладки, история, загрузки и настройки</small></span>
            <button type="button" class="secondary-btn" onClick={() => void showImport(false)}>Перенести</button>
          </div>}
          <BookmarkImport />
          <div class="settings-row">
            <span>
              <strong>История посещений</strong>
              <small>Записей на устройстве — {historyTotal.value}</small>
            </span>
            <button class="secondary-btn" type="button" disabled={!historyTotal.value} onClick={clearHistory}>
              Очистить
            </button>
          </div>
          <div class="settings-row">
            <span>
              <strong>Поисковая система</strong>
              <small>Для адресной строки и новой вкладки</small>
            </span>
            {isDesktop ? <select class="engine-select" aria-label="Поисковая система" value={searchEngine.value}
              onChange={event => void invoke<BrowserSnapshot>("set_search_engine", {
                engine: event.currentTarget.value,
              }).then(applySnapshot)}>
              {["Google", "Yandex", "Bing", "DuckDuckGo", "Brave", "Yahoo", "Ecosia"].map(id =>
                <option key={id} value={id}>{id === "Yandex" ? "Яндекс" : id}</option>)}
            </select> : "Google"}
          </div>
          {extensionNames.value.length > 0 && <div class="settings-row">
            <details class="extension-list">
              <summary>Список расширений · {extensionNames.value.length}</summary>
              <p>Сохранены только названия. Расширения не установлены.</p>
              <ul>{extensionNames.value.map(name => <li key={name}>{name}</li>)}</ul>
            </details>
            <button type="button" class="secondary-btn"
              onClick={() => void invoke<BrowserSnapshot>("clear_extension_names").then(applySnapshot)}>
              Убрать список
            </button>
          </div>}
        </section>

        <section class="settings-section">
          <h2>Горячие клавиши</h2>
          <div class="shortcut-list">
            {hotkeys.map(([key, label]) => (
              <div class="settings-row" key={key}>
                <span><strong>{label}</strong></span>
                <kbd>{key}</kbd>
              </div>
            ))}
          </div>
        </section>

        <section class="settings-section">
          <h2>Обновления</h2>
          <div class="settings-row">
            <span>
              <strong>Версия браузера {runningVersion.value}</strong>
              <small>{updateStatusText()}</small>
              {runningVersion.value && (
                <button class="text-btn changes-link" type="button" onClick={() => (whatsNewOpen.value = true)}>
                  Что нового
                </button>
              )}
            </span>
            <button
              class="secondary-btn"
              type="button"
              disabled={
                ["checking", "downloading", "installing"].includes(updatePhase.value)
              }
              onClick={() => void checkForUpdates()}
            >
              {updatePhase.value === "ready" ? "Показать обновление" : "Проверить обновления"}
            </button>
          </div>
        </section>

        <section class="settings-section">
          <h2>О браузере</h2>
          <p class="settings-about">
            Altro Browser — минималистичный браузер на Tauri 2 и Rust. Страницы рисует системный WebView2,
            интерфейс и состояние вкладок написаны на Rust и Preact. Без телеметрии и облачных сервисов.
          </p>
          <button
            class="secondary-btn"
            type="button"
            onClick={() => (paletteOpen.value = true)}
          >
            Открыть команды
          </button>
        </section>
      </div>
    </main>
  );
}
