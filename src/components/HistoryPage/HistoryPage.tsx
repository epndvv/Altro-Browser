import { useMemo, useState } from "preact/hooks";
import type { HistoryEntry } from "../../ipc/bridge";
import { clearHistory, favicons, history, navigate } from "../../store/app";
import { faviconKeyOf, hostOf } from "../../utils/downloads";
import { useVirtualWindow } from "../../utils/virtualList";
import { Icon } from "../ui/Icon";

const HISTORY_DAY_HEIGHT = 32;
const HISTORY_ROW_HEIGHT = 60;
const VIRTUALIZE_AFTER = 240;

type HistoryRow =
  | { type: "day"; key: string; label: string }
  | { type: "entry"; key: string; item: HistoryEntry };

function dayLabel(timestamp: number): string {
  return new Date(timestamp * 1000).toLocaleDateString("ru-RU", {
    day: "numeric",
    month: "long",
    year: "numeric",
  });
}

function timeLabel(timestamp: number): string {
  return new Date(timestamp * 1000).toLocaleTimeString("ru-RU", {
    hour: "2-digit",
    minute: "2-digit",
  });
}

function resultLabel(count: number, total: number, filtered: boolean): string {
  if (!filtered) return `${total} записей`;
  return `${count} из ${total} записей`;
}

export function HistoryPage() {
  const [query, setQuery] = useState("");
  const needle = query.trim().toLowerCase();

  const items = useMemo(
    () =>
      history.value
        .filter(
          (item) =>
            !needle ||
            item.title.toLowerCase().includes(needle) ||
            item.url.toLowerCase().includes(needle) ||
            hostOf(item.url).toLowerCase().includes(needle),
        )
        .slice()
        .reverse(),
    [needle, history.value],
  );

  const rows = useMemo<HistoryRow[]>(() => {
    const next: HistoryRow[] = [];
    let previousDay = "";

    for (const item of items) {
      const label = dayLabel(item.visitedAt);
      if (label !== previousDay) {
        next.push({ type: "day", key: `day-${label}-${item.visitedAt}`, label });
        previousDay = label;
      }
      next.push({ type: "entry", key: item.id, item });
    }

    return next;
  }, [items]);

  const virtual = useVirtualWindow<HTMLElement>({
    count: rows.length,
    rowHeight: (index) => (rows[index]?.type === "day" ? HISTORY_DAY_HEIGHT : HISTORY_ROW_HEIGHT),
    threshold: VIRTUALIZE_AFTER,
  });
  const visibleRows = rows.slice(virtual.start, virtual.end);

  return (
    <main
      class="internal-page chrome-page chrome-history-page"
      ref={virtual.containerRef}
      onScroll={virtual.onScroll}
    >
      <section class="chrome-page-content" aria-labelledby="history-title">
        <label class="chrome-search-field chrome-page-search">
          <Icon name="search" size={16} />
          <input
            type="text"
            placeholder="Поиск по истории"
            value={query}
            autocomplete="off"
            spellcheck={false}
            onInput={(event) => setQuery((event.target as HTMLInputElement).value)}
          />
        </label>

        <header class="chrome-page-header">
          <h1 id="history-title">История</h1>
          {history.value.length > 0 && (
            <button class="chrome-page-action" type="button" onClick={() => void clearHistory()}>
              Очистить историю
            </button>
          )}
        </header>

        <div class="chrome-list-meta">
          <span>{resultLabel(items.length, history.value.length, needle.length > 0)}</span>
          {virtual.enabled && <span>Показаны только видимые строки</span>}
        </div>

        {items.length === 0 ? (
          <div class="chrome-empty-state">
            <Icon name="search" size={32} />
            <strong>{needle ? "Ничего не найдено" : "История пока пуста"}</strong>
            <span>
              {needle
                ? "Попробуйте другой запрос или проверьте адрес сайта."
                : "Посещённые страницы появятся здесь."}
            </span>
          </div>
        ) : (
          <div class="chrome-card chrome-list-card" role="list">
            {virtual.before > 0 && (
              <div class="chrome-virtual-spacer" style={{ height: `${virtual.before}px` }} aria-hidden="true" />
            )}
            {visibleRows.map((row) => {
              if (row.type === "day") {
                return (
                  <div key={row.key} class="chrome-history-day" role="presentation">
                    {row.label}
                  </div>
                );
              }

              const item = row.item;
              const favicon = favicons.value[faviconKeyOf(item.url)];

              return (
                <button
                  key={row.key}
                  class="chrome-history-row"
                  type="button"
                  role="listitem"
                  title={item.url}
                  onClick={() => void navigate(item.url)}
                >
                  <span class="chrome-history-favicon" aria-hidden="true">
                    {favicon ? (
                      <img src={favicon} alt="" draggable={false} />
                    ) : (
                      <Icon name="home" size={14} />
                    )}
                  </span>
                  <span class="chrome-history-main">
                    <strong>{item.title || hostOf(item.url)}</strong>
                    <small>{hostOf(item.url)}</small>
                  </span>
                  <time class="chrome-history-time">{timeLabel(item.visitedAt)}</time>
                </button>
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
