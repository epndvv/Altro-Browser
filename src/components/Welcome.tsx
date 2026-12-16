import { signal } from "@preact/signals";
import { useEffect, useRef, useState } from "preact/hooks";
import { invoke } from "@tauri-apps/api/core";
import type { BrowserSnapshot } from "../ipc/bridge";
import { applySnapshot, applyTheme } from "../store/app";
import { BookmarkImport } from "./SettingsPage/BookmarkImport";
import { Icon } from "./ui/Icon";

export const sources = signal<string[] | null>(null);

export async function showImport(first: boolean) {
  try {
    sources.value = await invoke<string[] | null>("import_sources", { first });
  } catch {
    if (!first) sources.value = [];
  }
}

const options = [
  ["links", "star", "Закладки", "С папками и вложенными ссылками"],
  ["visits", "history", "История", "С датами повторных посещений"],
  ["tabs", "restore", "Вкладки", "Включая закреплённые, без загрузки страниц"],
  ["downloads", "download", "Журнал загрузок", "Без копирования файлов"],
  ["preferences", "sun", "Настройки", "Тема, поисковик и масштаб сайтов, если доступны"],
  ["extensions", "command", "Список расширений", "Только названия, без установки"],
] as const;

type Key = typeof options[number][0];
type Selection = Record<Key, boolean>;
interface Report {
  links: number;
  visits: number;
  downloads: number;
  tabs: number;
  extensions: number;
  theme: "dark" | "light" | null;
  zoom: number;
  engine: string | null;
  warnings: string[];
}

function description(key: Key, result: Report) {
  if (key !== "preferences") return `Добавлено — ${result[key].toLocaleString("ru-RU")}`;
  return [
    result.engine === "Yandex" ? "Яндекс" : result.engine,
    result.theme && (result.theme === "light" ? "Светлая тема" : "Тёмная тема"),
    result.zoom ? `Масштаб для адресов — ${result.zoom}` : "",
  ].filter(Boolean).join(" · ") || "Подходящих настроек нет";
}

export function Welcome({ profiles }: { profiles: string[] }) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [name, select] = useState(profiles[0]);
  const [selection, setSelection] = useState<Selection>({
    links: true, visits: true, tabs: true, downloads: true, preferences: true, extensions: true,
  });
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [report, setReport] = useState<Report | null>(null);
  const [fileMode, setFileMode] = useState(!profiles.length);
  const all = options.every(([key]) => selection[key]);
  const any = options.some(([key]) => selection[key]);

  useEffect(() => { dialog.current?.showModal(); }, []);
  useEffect(() => { dialog.current?.scrollTo(0, 0); }, [report, fileMode]);

  async function close() {
    if (busy) return;
    try {
      await invoke("finish_welcome");
    } catch {
      console.warn("Не удалось сохранить выбор при первом запуске");
    }
    sources.value = null;
  }

  async function transfer() {
    if (!name || busy || !any) return;
    setBusy(true);
    setError("");
    try {
      const [snapshot, result] = await invoke<[BrowserSnapshot, Report]>(
        "import_profile", { name, selection },
      );
      applySnapshot(snapshot);
      if (result.theme) applyTheme(result.theme);
      setReport(result);
    } catch {
      setError("Не удалось завершить перенос. Проверьте доступность профиля и свободное место на диске.");
    } finally {
      setBusy(false);
    }
  }

  return (
    <dialog ref={dialog} class="confirm-dialog welcome" aria-labelledby="welcome-title"
      onCancel={event => { event.preventDefault(); void close(); }}>
      <strong id="welcome-title" class="confirm-title">
        {report ? (report.warnings.length ? "Перенос выполнен частично" : "Перенос завершён")
          : fileMode ? "Импорт из файла" : "Перенести данные в Altro?"}
      </strong>
      {fileMode ? <>
        {!profiles.length && <p class="confirm-message">Профили браузеров на компьютере не найдены.</p>}
        <BookmarkImport onBusy={setBusy} />
      </> : <>
        {report ? <p class="confirm-message">{name} · Совпадающие записи пропущены</p> : <>
          <p class="confirm-message">Выберите профиль на этом компьютере. Исходные данные останутся в браузере.</p>
          <select aria-label="Профиль браузера" disabled={busy} value={name}
            onChange={event => { select(event.currentTarget.value); setError(""); }}>
            {profiles.map(profile => <option key={profile}>{profile}</option>)}
          </select>
          <div class="import-head">
            <strong>Что перенести</strong>
            <button type="button" disabled={busy} onClick={() =>
              setSelection(Object.fromEntries(options.map(([key]) => [key, !all])) as Selection)}>
              {all ? "Снять выделение" : "Выбрать всё"}
            </button>
          </div>
        </>}
        <div class="import-options">
          {options.map(([key, icon, title, hint]) => (!report || selection[key]) && (
            <label key={key} class="import-option">
              <Icon name={icon} size={17} />
              <span><strong>{title}</strong><small>{report ? description(key, report) : hint}</small></span>
              {!report && <input type="checkbox" checked={selection[key]} disabled={busy}
                onChange={() => setSelection({ ...selection, [key]: !selection[key] })} />}
            </label>
          ))}
        </div>
        {!report && <p class="confirm-message">Пароли, cookies, входы на сайты, данные автозаполнения и карты не переносятся.</p>}
        <div role="status" class="confirm-message">
          {busy ? "Переносим данные…" : error}
          {report?.warnings.map(message => <div key={message}>{message}</div>)}
          {!!report?.warnings.length && <div>Закройте исходный браузер и повторите попытку.</div>}
        </div>
      </>}
      <div class="confirm-actions">
        {profiles.length > 0 && <button class="import-file" type="button" disabled={busy}
          onClick={() => { setFileMode(!fileMode); setError(""); setReport(null); }}>
          {fileMode ? "Из браузера" : "Из HTML"}
        </button>}
        {report && report.warnings.length > 0 && <button type="button" class="confirm-btn"
          onClick={() => setReport(null)}>Повторить</button>}
        <button type="button" class={report || fileMode ? "confirm-btn transfer" : "confirm-btn"}
          disabled={busy} onClick={close}>{report || fileMode ? "Готово" : "Пропустить"}</button>
        {!fileMode && !report && <button type="button" class="confirm-btn transfer" disabled={busy || !any}
          onClick={transfer}>{all ? "Перенести всё" : "Перенести"}</button>}
      </div>
    </dialog>
  );
}
