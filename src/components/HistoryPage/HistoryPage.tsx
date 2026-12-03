import { useState } from "preact/hooks";
import { clearHistory, history, navigate } from "../../store/app";
import { hostOf } from "../../utils/downloads";
import { Icon } from "../ui/Icon";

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

export function HistoryPage() {
  const [query, setQuery] = useState("");
  const needle = query.trim().toLowerCase();

  const items = history.value
    .filter(
      (item) =>
        !needle ||
        item.title.toLowerCase().includes(needle) ||
        item.url.toLowerCase().includes(needle),
    )
    .slice()
    .reverse();

  return (
    <main class="internal-page">
      <div class="internal-inner">
        <div class="internal-heading">
          <Icon name="search" size={20} />
          <h1>История</h1>
          {history.value.length > 0 && (
            <button class="text-btn" type="button" onClick={() => void clearHistory()}>
              Очистить всю историю
            </button>
          )}
        </div>

        <label class="internal-search">
          <Icon name="search" size={15} />
          <input
            type="text"
            placeholder="Поиск по истории"
            value={query}
            autocomplete="off"
            spellcheck={false}
            onInput={(event) => setQuery((event.target as HTMLInputElement).value)}
          />
        </label>

        {items.length === 0 ? (
          <div class="empty-state">
            <Icon name="search" size={28} />
            <p>{needle ? "Ничего не найдено" : "История пока пуста"}</p>
          </div>
        ) : (
          <div class="history-list">
            {items.map((item, index) => {
              const previous = items[index - 1];
              const showDay = !previous || dayLabel(previous.visitedAt) !== dayLabel(item.visitedAt);
              return (
                <div key={item.id}>
                  {showDay && <h2 class="history-day">{dayLabel(item.visitedAt)}</h2>}
                  <button
                    class="history-item"
                    type="button"
                    title={item.url}
                    onClick={() => void navigate(item.url)}
                  >
                    <span class="entry-mark"><Icon name="home" size={13} /></span>
                    <span class="entry-text">
                      <strong>{item.title || hostOf(item.url)}</strong>
                      <small>{hostOf(item.url)}</small>
                    </span>
                    <time>{timeLabel(item.visitedAt)}</time>
                  </button>
                </div>
              );
            })}
          </div>
        )}
      </div>
    </main>
  );
}
