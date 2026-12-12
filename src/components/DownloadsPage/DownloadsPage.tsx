import {
  clearDownloads,
  downloads,
  removeDownload,
} from "../../store/app";
import { useMemo, useState } from "preact/hooks";
import { hostOf, statusOf, timeOf } from "../../utils/downloads";
import { useVirtualWindow } from "../../utils/virtualList";
import { DownloadActions } from "../ui/DownloadActions";
import { DownloadProgress } from "../ui/DownloadProgress";
import { Icon, type IconName } from "../ui/Icon";

const DOWNLOAD_DAY_HEIGHT = 32;
const DOWNLOAD_ROW_HEIGHT = 118;
const VIRTUALIZE_AFTER = 240;

type DownloadRow =
  | { type: "day"; key: string; label: string }
  | { type: "entry"; key: string; item: (typeof downloads.value)[number] };

function dayLabel(timestamp: number): string {
  return new Date(timestamp * 1000).toLocaleDateString("ru-RU", {
    day: "numeric",
    month: "long",
    year: "numeric",
  });
}

function stateIcon(state: string): IconName {
  if (state === "completed") return "check";
  if (state === "failed" || state === "cancelled") return "close";
  return "download";
}

export function DownloadsPage() {
  const [query, setQuery] = useState("");
  const needle = query.trim().toLowerCase();

  const items = useMemo(
    () =>
      downloads.value
        .filter(
          (item) =>
            !needle ||
            item.fileName.toLowerCase().includes(needle) ||
            item.url.toLowerCase().includes(needle) ||
            hostOf(item.url).toLowerCase().includes(needle),
        )
        .slice()
        .reverse(),
    [needle, downloads.value],
  );

  const rows = useMemo<DownloadRow[]>(() => {
    const next: DownloadRow[] = [];
    let previousDay = "";

    for (const item of items) {
      const label = dayLabel(item.finishedAt ?? item.startedAt);
      if (label !== previousDay) {
        next.push({ type: "day", key: `day-${label}-${item.startedAt}`, label });
        previousDay = label;
      }
      next.push({ type: "entry", key: item.id, item });
    }

    return next;
  }, [items]);

  const virtual = useVirtualWindow<HTMLElement>({
    count: rows.length,
    rowHeight: (index) => (rows[index]?.type === "day" ? DOWNLOAD_DAY_HEIGHT : DOWNLOAD_ROW_HEIGHT),
    threshold: VIRTUALIZE_AFTER,
  });
  const visibleRows = rows.slice(virtual.start, virtual.end);

  return (
    <main
      class="internal-page chrome-page chrome-downloads-page"
      ref={virtual.containerRef}
      onScroll={virtual.onScroll}
    >
      <section class="chrome-page-content" aria-labelledby="downloads-title">
        <label class="chrome-search-field chrome-page-search">
          <Icon name="search" size={16} />
          <input
            type="text"
            placeholder="Поиск загрузок"
            value={query}
            autocomplete="off"
            spellcheck={false}
            onInput={(event) => setQuery((event.target as HTMLInputElement).value)}
          />
        </label>

        <header class="chrome-page-header">
          <h1 id="downloads-title">Загрузки</h1>
          {downloads.value.length > 0 && (
            <button class="chrome-page-action" type="button" onClick={() => void clearDownloads()}>
              Очистить список
            </button>
          )}
        </header>

        <div class="chrome-list-meta">
          <span>{needle ? `${items.length} из ${downloads.value.length} файлов` : `${downloads.value.length} файлов`}</span>
          {virtual.enabled && <span>Список виртуализирован</span>}
        </div>

        {items.length === 0 ? (
          <div class="chrome-empty-state">
            <Icon name="download" size={32} />
            <strong>{needle ? "Загрузки не найдены" : "Загрузок пока нет"}</strong>
            <span>
              {needle
                ? "Попробуйте поискать по имени файла или сайту."
                : "Скачанные файлы появятся на этой странице."}
            </span>
          </div>
        ) : (
          <div class="chrome-download-list" role="list">
            {virtual.before > 0 && (
              <div class="chrome-virtual-spacer" style={{ height: `${virtual.before}px` }} aria-hidden="true" />
            )}
            {visibleRows.map((row) => {
              if (row.type === "day") {
                return (
                  <div key={row.key} class="chrome-download-day" role="presentation">
                    {row.label}
                  </div>
                );
              }

              const item = row.item;

              return (
                <article key={row.key} class="chrome-download-card" role="listitem">
                  <span class={`chrome-download-icon is-${item.state}`} aria-hidden="true">
                    <Icon name={stateIcon(item.state)} size={16} />
                  </span>

                  <div class="chrome-download-body">
                    <div class="chrome-download-title-row">
                      <strong title={item.fileName}>{item.fileName}</strong>
                      <time>{timeOf(item.finishedAt ?? item.startedAt)}</time>
                    </div>
                    <small class="chrome-download-source">{hostOf(item.url)}</small>
                    {(item.state === "active" || item.state === "paused") && <DownloadProgress item={item} />}
                    <span class={`download-status is-${item.state}`}>{statusOf(item)}</span>
                    <DownloadActions item={item} />
                    {item.path && <span class="download-path" title={item.path}>{item.path}</span>}
                  </div>

                  <button
                    class="download-remove chrome-download-remove"
                    type="button"
                    aria-label="Убрать из списка"
                    onClick={() => void removeDownload(item.id)}
                  >
                    <Icon name="close" size={13} />
                  </button>
                </article>
              );
            })}
            {virtual.after > 0 && (
              <div class="chrome-virtual-spacer" style={{ height: `${virtual.after}px` }} aria-hidden="true" />
            )}
          </div>
        )}
      </section>
    </main>
  );
}
