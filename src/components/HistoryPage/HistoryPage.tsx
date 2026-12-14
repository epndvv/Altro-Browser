import { useCallback, useMemo, useRef, useState } from "preact/hooks";
import type { HistoryEntry } from "../../ipc/bridge";
import { clearHistory, favicons, history, navigate, openInNewTab, removeHistoryEntry } from "../../store/app";
import { faviconKeyOf, hostOf } from "../../utils/downloads";
import { dayLabel } from "../../utils/dates";
import { useVirtualWindow } from "../../utils/virtualList";
import { Icon } from "../ui/Icon";
import { Favicon } from "../ui/Favicon";

const HISTORY_DAY_HEIGHT = 44;
const HISTORY_ROW_HEIGHT = 56;
const VIRTUALIZE_AFTER = 240;

type HistoryRow =
  | { type: "day"; key: string; label: string }
  | { type: "entry"; key: string; item: HistoryEntry };

const historyTime = new Intl.DateTimeFormat("ru-RU", { hour: "2-digit", minute: "2-digit" });

export function HistoryPage() {
  const [query, setQuery] = useState("");
  const search = useRef<HTMLInputElement>(null);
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
        .reverse(),
    [needle, history.value],
  );

  const rows = useMemo<HistoryRow[]>(() => {
    const next: HistoryRow[] = [];
    let previousDay = "";
    const now = new Date();
    const today = dayLabel(now.getTime() / 1000);
    now.setDate(now.getDate() - 1);
    const yesterday = dayLabel(now.getTime() / 1000);

    for (const item of items) {
      const label = dayLabel(item.visitedAt);
      if (label !== previousDay) {
        const prefix = label === today ? "Сегодня · " : label === yesterday ? "Вчера · " : "";
        next.push({ type: "day", key: `day-${label}`, label: prefix + label });
        previousDay = label;
      }
      next.push({ type: "entry", key: item.id, item });
    }

    return next;
  }, [items]);

  const virtual = useVirtualWindow<HTMLElement>({
    count: rows.length,
    rowHeight: useCallback((index: number) => rows[index]?.type === "day" ? HISTORY_DAY_HEIGHT : HISTORY_ROW_HEIGHT, [rows]),
    threshold: VIRTUALIZE_AFTER,
  });
  const visibleRows = rows.slice(virtual.start, virtual.end);
  const changeQuery = (value: string) => {
    virtual.containerRef.current?.scrollTo(0, 0);
    setQuery(value);
  };
  const resetSearch = () => {
    changeQuery("");
    search.current?.focus();
  };

  return (
    <main
      class="internal-page chrome-page chrome-history-page"
      ref={virtual.containerRef}
      onScroll={virtual.onScroll}
    >
      <section class="chrome-page-content" aria-labelledby="history-title">
        <header class="history-header">
          <h1 id="history-title">История</h1>
          <span class="history-total" aria-live="polite">
            {needle ? `${items.length} из ${history.value.length}` : history.value.length}
          </span>
          {history.value.length > 0 && (
            <button class="history-clear" type="button" onClick={clearHistory}>
              <Icon name="trash" size={15} /> Очистить историю
            </button>
          )}
        </header>
        <div class="chrome-search-field history-search">
          <Icon name="search" size={16} />
          <input
            ref={search}
            type="text" aria-label="Поиск по истории"
            placeholder="Поиск по истории"
            value={query}
            autocomplete="off"
            spellcheck={false}
            onInput={(event) => changeQuery(event.currentTarget.value)}
            onKeyDown={(event) => {
              if (event.key === "Escape" && query) {
                event.preventDefault();
                resetSearch();
              }
            }}
          />
          {query && (
            <button class="icon-btn" type="button" aria-label="Сбросить поиск" onClick={resetSearch}>
              <Icon name="close" />
            </button>
          )}
        </div>

        {items.length === 0 ? (
          <div class="chrome-empty-state">
            <Icon name={needle ? "search" : "history"} size={32} />
            <strong>{needle ? "Ничего не найдено" : "История пока пуста"}</strong>
            <span>
              {needle
                ? "Попробуйте другой запрос или проверьте адрес сайта."
                : "Посещённые страницы появятся здесь."}
            </span>
          </div>
        ) : (
          <div class="chrome-list-card" role="list">
            {virtual.before > 0 && (
              <div class="chrome-virtual-spacer" style={{ height: `${virtual.before}px` }} aria-hidden="true" />
            )}
            {visibleRows.map((row) => {
              if (row.type === "day") {
                return (
                  <div key={row.key} class="chrome-history-day" role="heading" aria-level={2}>
                    {row.label}
                  </div>
                );
              }

              const item = row.item;
              const favicon = favicons.value[faviconKeyOf(item.url)];
              const host = hostOf(item.url);
              const title = item.title || host;

              return (
                <div key={row.key} class="chrome-history-row" role="listitem">
                  <button
                    class="history-open"
                    type="button"
                    title={item.url}
                    onClick={(event) => event.ctrlKey || event.metaKey ? void openInNewTab(item.url) : void navigate(item.url)}
                    onAuxClick={(event) => { if (event.button === 1) void openInNewTab(item.url); }}
                  >
                    <span class="chrome-history-favicon" aria-hidden="true">
                      <Favicon src={favicon} fallback={host.charAt(0).toUpperCase()} />
                    </span>
                    <span class="chrome-history-main">
                      <strong dir="auto">{title}</strong>
                      <small>{host}</small>
                    </span>
                    <time class="chrome-history-time">{historyTime.format(item.visitedAt * 1000)}</time>
                  </button>
                  <button class="icon-btn history-remove" type="button" title="Удалить из истории"
                    aria-label={`Удалить из истории «${title}»`} onClick={() => void removeHistoryEntry(item.id)}>
                    <Icon name="close" />
                  </button>
                </div>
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
