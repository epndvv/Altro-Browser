import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "preact/hooks";
import { askDownloadLocation, downloadFolder, systemDownloadFolder, applySnapshot, applyTheme, clearHistory, extensionNames, historyTotal, paletteOpen, searchEngine, settingsSection, tabPosition, tabShape, tabLayoutBusy, tabLayoutError, applyTabPosition, applyTabShape, theme, type SettingsSection } from "../../store/app";
import { checkForUpdates, runningVersion, updatePhase, updateStatusText, whatsNewOpen } from "../../updater";
import { Icon, type IconName } from "../ui/Icon";
import { showImport } from "../Welcome";
import { isDesktop, type BrowserSnapshot } from "../../ipc/bridge";
import { BookmarkImport } from "./BookmarkImport";
import { Passwords } from "./Passwords";
import { ShieldSettings } from "../Shield/Shield";

const hotkeys = [
  ["Ctrl+T", "Новая вкладка"],
  ["Ctrl+Shift+N / Ctrl+Shift+P", "Приватная вкладка"],
  ["Ctrl+W / Ctrl+F4", "Закрыть незакреплённую вкладку"],
  ["Ctrl+Shift+T", "Вернуть закрытую вкладку"],
  ["Ctrl+Tab / Ctrl+PgDn", "Следующая вкладка"],
  ["Ctrl+Shift+Tab / Ctrl+PgUp", "Предыдущая вкладка"],
  ["Ctrl+1…8 / Ctrl+9", "Вкладка по номеру / последняя"],
  ["Ctrl+Shift+PgUp / PgDn", "Переместить вкладку влево / вправо"],
  ["Ctrl+Shift+W / Alt+F4", "Закрыть окно"],
  ["Ctrl+L / Alt+D / F6 / Ctrl+E", "Выделить адрес"],
  ["Alt+← / Alt+→", "Назад / вперёд"],
  ["Alt+Home", "Открыть стартовую страницу"],
  ["F5 / Ctrl+R", "Обновить страницу"],
  ["Ctrl+F5 / Ctrl+Shift+R / Shift+F5", "Обновить без кэша"],
  ["Esc", "Остановить загрузку или закрыть панель"],
  ["F11", "Полноэкранный режим"],
  ["Ctrl+колесо / Ctrl++ / Ctrl+−", "Изменить масштаб страницы"],
  ["Ctrl+0", "Сбросить масштаб"],
  ["Ctrl+F", "Найти на странице"],
  ["F3 / Ctrl+G", "Следующее совпадение"],
  ["Shift+F3 / Ctrl+Shift+G", "Предыдущее совпадение"],
  ["Ctrl+D", "Добавить или убрать закладку"],
  ["Ctrl+H / Ctrl+J", "История / загрузки"],
  ["Ctrl+P / Ctrl+S", "Печать / сохранение страницы"],
  ["Ctrl+Shift+Delete", "Открыть настройки очистки данных"],
  ["Alt+F / Alt+E", "Меню браузера"],
  ["Ctrl+K", "Командная палитра"],
  ["F12 / Ctrl+Shift+I, J или C", "Инспектор Altro"],
];

function SiteCache() {
  useEffect(() => { window.dispatchEvent(new Event("altro:settings-ready")); }, []);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState("");
  async function clear() {
    if (busy) return;
    setBusy(true);
    setMessage("");
    try {
      await invoke<void>("clear_site_cache");
      setMessage("Кэш сайтов очищен.");
    } catch (error) {
      const reason = error && typeof error === "object" && "message" in error ? error.message : error;
      setMessage(`Не удалось очистить кэш. ${String(reason)}`);
    } finally {
      setBusy(false);
    }
  }
  return (
    <div class="settings-row">
      <span>
        <strong>Кэш сайтов</strong>
        <small>Копии страниц, стилей, изображений и других файлов. История, пароли и файлы cookie сохранятся.</small>
        <small role="status">{message}</small>
      </span>
      <button id="clear-site-cache" class="secondary-btn" type="button" disabled={busy} onClick={clear}>
        {busy ? "Очистка…" : "Очистить кэш"}
      </button>
    </div>
  );
}

function DownloadSettings() {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const label = "Спрашивать, куда сохранять каждый файл";
  async function toggle() {
    if (busy) return;
    setBusy(true);
    setError("");
    try {
      applySnapshot(await invoke<BrowserSnapshot>("set_ask_download_location", { enabled: !askDownloadLocation.value }));
    } catch {
      setError("Не удалось сохранить настройку. Попробуйте ещё раз.");
    } finally { setBusy(false); }
  }
  async function chooseFolder(reset = false) {
    if (busy) return;
    setBusy(true);
    setError("");
    try {
      applySnapshot(await invoke<BrowserSnapshot>(reset ? "reset_download_folder" : "choose_download_folder"));
    } catch {
      setError("Не удалось изменить папку загрузок. Попробуйте ещё раз.");
    } finally { setBusy(false); }
  }
  const location = downloadFolder.value ?? systemDownloadFolder.value;
  return <section class="settings-section">
    <h3 class="settings-card-heading">Сохранение файлов</h3>
    <div class="settings-row">
      <span style={{minWidth: 0}}><strong>Папка загрузок</strong>
        <small title={location} style={{overflowWrap: "anywhere"}}>{location}</small>
        {downloadFolder.value && <button type="button" class="text-btn" disabled={busy} onClick={() => void chooseFolder(true)}>Восстановить по умолчанию</button>}
      </span>
      <button type="button" class="secondary-btn" disabled={busy} onClick={() => void chooseFolder()}>Изменить</button>
    </div>
    <div class="settings-row">
      <span><strong>{label}</strong><small>Показывать окно выбора папки и имени файла перед загрузкой.</small></span>
      <button type="button" class="shield-switch" role="switch" aria-label={label}
        aria-checked={askDownloadLocation.value} disabled={busy} onClick={() => void toggle()} />
    </div>
    {error && <p class="settings-about" role="alert">{error}</p>}
  </section>;
}

const categories: { id: SettingsSection; title: string; icon: IconName; nativeOnly?: boolean }[] = [
  { id: "appearance", title: "Внешний вид", icon: "sun" },
  { id: "shield", title: "Защита и приватность", icon: "shield", nativeOnly: true },
  { id: "passwords", title: "Пароли", icon: "key", nativeOnly: true },
  { id: "downloads", title: "Загрузки", icon: "download", nativeOnly: true },
  { id: "data", title: "Данные браузера", icon: "folder" },
  { id: "search", title: "Поисковая система", icon: "search" },
  { id: "shortcuts", title: "Горячие клавиши", icon: "command" },
  { id: "updates", title: "Обновления", icon: "reload" },
  { id: "about", title: "О браузере", icon: "info" },
];

export function SettingsPage() {
  const nativeWindows = isDesktop && navigator.userAgent.includes("Windows");
  const visible = categories.filter(item => !item.nativeOnly || nativeWindows);
  const current = visible.find(item => item.id === settingsSection.value) ?? visible[0];
  const choose = (id: SettingsSection) => {
    settingsSection.value = id;
    document.querySelector(".settings-content")?.scrollTo({ top: 0 });
  };
  return (
    <main class="internal-page settings-page">
      <div class="settings-layout">
        <aside class="settings-sidebar">
          <div class="settings-sidebar-title"><Icon name="settings" size={22} /> <h1>Настройки</h1></div>
          <nav aria-label="Разделы настроек">
            {visible.map(item => (
              <button type="button" key={item.id} class="settings-nav-item" aria-current={current.id === item.id ? "page" : undefined}
                onClick={() => choose(item.id)}>
                <Icon name={item.icon} size={19} />
                <span>{item.title}</span>
              </button>
            ))}
          </nav>
          <div class="settings-sidebar-footer">ALTRO <span>Layer</span></div>
        </aside>
        <div class="settings-content" aria-label={current.title}>
          <div class="settings-breadcrumb">Настройки <span>›</span> {current.title}</div>
          <h2 class="settings-page-title">{current.title}</h2>
          {current.id === "appearance" && <section class="settings-section">
          <h3 class="settings-card-heading">Оформление браузера</h3>
          <div class="settings-row">
            <span>
              <strong>Тема</strong>
              <small>Altro Layer · дневная или ночная палитра</small>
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
          <div class="settings-row">
            <span><strong>Расположение вкладок</strong><small>Панель сверху или слева от страницы.</small></span>
            <div class="segmented" role="group" aria-label="Расположение вкладок">
              <button type="button" class={tabPosition.value === "top" ? "is-on" : ""} aria-pressed={tabPosition.value === "top"} disabled={tabLayoutBusy.value} onClick={() => void applyTabPosition("top")}>Сверху</button>
              <button type="button" class={tabPosition.value === "left" ? "is-on" : ""} aria-pressed={tabPosition.value === "left"} disabled={tabLayoutBusy.value} onClick={() => void applyTabPosition("left")}>Слева</button>
            </div>
          </div>
          <div class="settings-row">
            <span><strong>Форма вкладок</strong><small>Слитые с панелью или отдельные округлые вкладки.</small></span>
            <div class="segmented" role="group" aria-label="Форма вкладок">
              <button type="button" class={tabShape.value === "attached" ? "is-on" : ""} aria-pressed={tabShape.value === "attached"} onClick={() => applyTabShape("attached")}>Слитные</button>
              <button type="button" class={tabShape.value === "floating" ? "is-on" : ""} aria-pressed={tabShape.value === "floating"} onClick={() => applyTabShape("floating")}>Облачные</button>
            </div>
          </div>
          {tabLayoutError.value && <p class="settings-about" role="alert">{tabLayoutError.value}</p>}
        </section>}
          {current.id === "shield" && <ShieldSettings />}
          {current.id === "passwords" && nativeWindows && <Passwords />}
          {current.id === "downloads" && nativeWindows && <DownloadSettings />}
          {current.id === "data" && <section class="settings-section">
          <h3 class="settings-card-heading">Импорт и хранение данных</h3>
          {isDesktop && <div class="settings-row">
            <span><strong>Перенос из другого браузера</strong>
              <small>Закладки, вкладки, история, загрузки и настройки</small></span>
            <button type="button" class="secondary-btn" onClick={() => void showImport(false)}>Перенести</button>
          </div>}
          <BookmarkImport />
          {isDesktop && navigator.userAgent.includes("Windows") && <SiteCache />}
          <div class="settings-row">
            <span>
              <strong>История посещений</strong>
              <small>Записей на устройстве — {historyTotal.value}</small>
            </span>
            <button class="secondary-btn" type="button" disabled={!historyTotal.value} onClick={clearHistory}>
              Очистить
            </button>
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
        </section>}
          {current.id === "search" && <section class="settings-section">
          <h3 class="settings-card-heading">Поисковик по умолчанию</h3>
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
        </section>}
          {current.id === "shortcuts" && <section class="settings-section">
          <h3 class="settings-card-heading">Сочетания для быстрой работы</h3>
          <div class="shortcut-list">
            {hotkeys.map(([key, label]) => (
              <div class="settings-row" key={key}>
                <span><strong>{label}</strong></span>
                <kbd>{key}</kbd>
              </div>
            ))}
          </div>
        </section>}
          {current.id === "updates" && <section class="settings-section">
          <h3 class="settings-card-heading">Текущая версия</h3>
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
        </section>}
          {current.id === "about" && <section class="settings-section">
          <h3 class="settings-card-heading">Altro Browser</h3>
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
        </section>}
        </div>
      </div>
    </main>
  );
}
