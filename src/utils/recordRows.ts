import { dayLabel } from "./dates";
import { hostOf } from "./downloads";
import type { DownloadEntry, HistoryEntry } from "../ipc/bridge";

type Entry = HistoryEntry | DownloadEntry;
type Row<T> =
  | { type: "day"; key: string; label: string }
  | { type: "entry"; key: string; item: T };

// Unchanged entries keep their identity across snapshots. Removed entries
// must not be retained by the search index.
const searchText = new WeakMap<Entry, { name: string; url: string; host?: string }>();

function matches(item: Entry, needle: string) {
  let text = searchText.get(item);
  if (!text) {
    text = {
      name: ("title" in item ? item.title : item.fileName).toLowerCase(),
      url: item.url.toLowerCase(),
    };
    searchText.set(item, text);
  }
  return text.name.includes(needle) || text.url.includes(needle)
    || (text.host ??= hostOf(item.url).toLowerCase()).includes(needle);
}

export function buildRows<T extends Entry>(entries: T[], needle: string, relativeDays = false) {
  const rows: Row<T>[] = [];
  let count = 0;
  let start = 0, end = 0;
  const now = new Date();
  const today = relativeDays ? dayLabel(now.getTime() / 1000) : "";
  now.setDate(now.getDate() - 1);
  const yesterday = relativeDays ? dayLabel(now.getTime() / 1000) : "";

  for (let i = entries.length - 1; i >= 0; i--) {
    const item = entries[i];
    if (needle && !matches(item, needle)) continue;
    const time = "visitedAt" in item ? item.visitedAt : item.finishedAt ?? item.startedAt;
    if (time < start || time >= end) {
      // Local midnight, including days shorter or longer than 24 hours.
      const date = new Date(time * 1000);
      start = date.setHours(0, 0, 0, 0) / 1000;
      end = date.setHours(24, 0, 0, 0) / 1000;
      const label = dayLabel(time);
      const prefix = label === today ? "Сегодня · " : label === yesterday ? "Вчера · " : "";
      rows.push({ type: "day", key: "day-" + item.id, label: prefix + label });
    }
    rows.push({ type: "entry", key: item.id, item });
    count++;
  }
  return { rows, count };
}
