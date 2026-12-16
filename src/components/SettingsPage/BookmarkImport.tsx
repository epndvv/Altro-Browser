import { useRef, useState } from "preact/hooks";
import { ipc } from "../../ipc/bridge";
import { applySnapshot } from "../../store/app";

type Entry = [string, string, string[]];

function folderOf(link: Element) {
  const path: string[] = [];
  for (let list = link.closest("dl"); list; list = list.parentElement?.closest("dl") ?? null) {
    // Netscape exports use <DT><H3>…</H3><DL> for each subfolder.
    const heading = list.previousElementSibling;
    const title = heading?.tagName === "H3" ? heading.textContent?.trim() : "";
    if (title) path.unshift(title);
  }
  return path;
}

function readLinks(html: string) {
  // Содержимое template не исполняет скрипты и не загружает ресурсы.
  const template = document.createElement("template");
  template.innerHTML = html;
  const links = template.content.querySelectorAll("a[href]");
  const seen = new Set<string>();
  const entries: Entry[] = [];
  links.forEach(link => {
    const raw = link.getAttribute("href")!.trim();
    if (!/^https?:\/\//i.test(raw)) return;
    try {
      const url = new URL(raw);
      const folder = folderOf(link);
      const key = JSON.stringify([url.href, folder]);
      if (url.username || url.password || seen.has(key)) return;
      seen.add(key);
      entries.push([link.textContent?.trim() || url.hostname, url.href, folder]);
    } catch {
      // Пропускаем повреждённый адрес.
    }
  });
  return { entries, total: links.length };
}

export function BookmarkImport({ onBusy }: { onBusy?: (busy: boolean) => void }) {
  const picker = useRef<HTMLInputElement>(null);
  const [pending, setPending] = useState<ReturnType<typeof readLinks> | null>(null);
  const [busy, changeBusy] = useState(false);
  const [asTabs, setAsTabs] = useState(false);
  function setBusy(value: boolean) {
    changeBusy(value);
    onBusy?.(value);
  }
  const [message, setMessage] = useState("");

  async function preview(file: File) {
    if (file.size > 32 * 1024 * 1024) {
      setMessage("Выберите HTML-файл размером до 32 МБ.");
      return;
    }
    setBusy(true);
    setMessage("Читаем файл…");
    try {
      const result = readLinks(await file.text());
      if (result.entries.length) {
        setPending(result);
        setAsTabs(false);
        setMessage(`Найдено ссылок — ${result.entries.length}. Совпадения пропустим.`);
      } else {
        setMessage(result.total ? "Новых подходящих HTTP(S)-ссылок нет." : "В файле нет ссылок. Выберите HTML с закладками.");
      }
    } catch {
      setMessage("Не удалось прочитать файл.");
    } finally {
      setBusy(false);
    }
  }

  async function save() {
    if (!pending || busy) return;
    setBusy(true);
    try {
      const [snapshot, added] = await ipc.bookmarksImport(pending.entries, asTabs);
      applySnapshot(snapshot);
      setMessage(`Добавлено — ${added}. Пропущено — ${pending.total - added}.`);
      setPending(null);
    } catch {
      setMessage("Не удалось сохранить закладки. Попробуйте ещё раз.");
    } finally {
      setBusy(false);
    }
  }

  return (
    <div class="settings-row file-import">
      <span>
        <strong>Закладки или вкладки из HTML</strong>
        <small aria-live="polite">{message || "Экспортируйте закладки из Chrome, Edge или Firefox в HTML и выберите файл."}</small>
        {pending && <label><input type="checkbox" checked={asTabs} disabled={busy}
          onChange={() => setAsTabs(!asTabs)} /> Открыть как фоновые вкладки</label>}
      </span>
      <input hidden ref={picker} type="file" accept=".html,.htm" onChange={event => {
        const file = event.currentTarget.files?.[0];
        event.currentTarget.value = "";
        if (file) void preview(file);
      }} />
      {pending ? (
        <div style={{ display: "flex", gap: 8 }}>
          <button type="button" class="secondary-btn" disabled={busy} onClick={() => {
            setPending(null);
            setMessage("");
          }}>Отмена</button>
          <button type="button" class="secondary-btn" disabled={busy} onClick={save}>Импортировать</button>
        </div>
      ) : (
        <button type="button" class="secondary-btn" disabled={busy} onClick={() => picker.current?.click()}>Выбрать файл</button>
      )}
    </div>
  );
}
