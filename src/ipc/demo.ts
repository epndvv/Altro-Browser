import type { Bookmark, BookmarkInput, BrowserIpc, BrowserSnapshot, HistoryEntry, Suggestion, TabMeta } from "./bridge";

const demo: TabMeta[] = [];
const demoHistory: HistoryEntry[] = [];
const demoBookmarks: Bookmark[] = [];
let demoActiveId: string | null = null;
let demoNextId = 0;

function demoSnapshot(): BrowserSnapshot {
  return {
    tabs: demo.map((tab) => ({ ...tab })),
    activeTabId: demoActiveId,
    history: demoHistory.map((item) => ({ ...item })),
    bookmarks: [...demoBookmarks],
    downloads: [],
    favicons: {},
  };
}

function titleFromInput(input: string): string {
  const value = input.trim();
  if (!value || value === "altro://newtab") return "Новая вкладка";
  return value.length > 34 ? `${value.slice(0, 34)}…` : value;
}

function demoUrl(input: string): string {
  // Предыдущая внутренняя схема работает как алиас на новую.
  const value = input.trim().replace(/^lumen:\/\//i, "altro://");
  if (!value || value === "altro://newtab") return "altro://newtab";
  if (value.startsWith("altro://")) return value;
  if (/^https?:\/\//i.test(value)) return value;
  if (value.includes(".") && !/\s/.test(value)) return `https://${value}/`;
  return `https://www.google.com/search?q=${encodeURIComponent(value)}`;
}

function demoVisit(url: string, title: string): void {
  if (!url.startsWith("http")) return;
  const now = Math.floor(Date.now() / 1000);
  const last = demoHistory.at(-1);
  if (last?.url === url) {
    last.visitedAt = now;
    last.visitCount = (last.visitCount ?? 1) + 1;
    if (title.trim()) last.title = title;
    return;
  }
  demoNextId += 1;
  demoHistory.push({
    id: `h-${demoNextId}`,
    title,
    url,
    visitedAt: now,
    visitCount: 1,
  });
}

function demoSuggestionHost(url: string): string {
  try {
    return new URL(url).hostname.replace(/^www\./, "").toLowerCase();
  } catch {
    return url.toLowerCase();
  }
}

/** Демо-копия серверной сортировки: начало домена, частота, свежесть. */
function demoSuggest(query: string): Suggestion[] {
  const needle = query.trim().toLowerCase();
  if (!needle) return [];

  const merged = new Map<string, Suggestion>();
  const keyOf = (url: string) =>
    url.trim().replace(/\/+$/, "").replace("://www.", "://").toLowerCase();

  for (const entry of demoHistory) {
    if (!entry.url.startsWith("http")) continue;
    const key = keyOf(entry.url);
    const item = merged.get(key) ?? {
      url: entry.url,
      title: entry.title,
      host: demoSuggestionHost(entry.url),
      visitCount: 0,
      lastVisit: 0,
      bookmark: false,
    };
    item.visitCount += Math.max(entry.visitCount ?? 1, 1);
    if (entry.visitedAt >= item.lastVisit) {
      item.lastVisit = entry.visitedAt;
      item.url = entry.url;
      if (entry.title.trim()) item.title = entry.title;
    }
    merged.set(key, item);
  }

  for (const bookmark of demoBookmarks) {
    if (!bookmark.url.startsWith("http")) continue;
    const key = keyOf(bookmark.url);
    const item = merged.get(key) ?? {
      url: bookmark.url,
      title: bookmark.title,
      host: demoSuggestionHost(bookmark.url),
      visitCount: 0,
      lastVisit: 0,
      bookmark: false,
    };
    item.bookmark = true;
    item.visitCount = Math.max(item.visitCount, 1);
    if (!item.title.trim() && bookmark.title.trim()) item.title = bookmark.title;
    merged.set(key, item);
  }

  return [...merged.values()]
    .filter(
      (item) =>
        item.host.includes(needle) ||
        item.url.toLowerCase().includes(needle) ||
        item.title.toLowerCase().includes(needle),
    )
    .map((item) => ({
      item,
      domainStart:
        item.host.startsWith(needle) || `www.${item.host}`.startsWith(needle),
    }))
    .sort(
      (a, b) =>
        Number(b.domainStart) - Number(a.domainStart) ||
        b.item.visitCount - a.item.visitCount ||
        b.item.lastVisit - a.item.lastVisit ||
        a.item.title.localeCompare(b.item.title) ||
        a.item.url.localeCompare(b.item.url),
    )
    .slice(0, 6)
    .map(({ item }) => item);
}

function demoTab(privateTab = false): TabMeta {
  const id = `demo-${++demoNextId}`;
  const tab: TabMeta = {
    id,
    title: privateTab ? "Приватная вкладка" : "Новая вкладка",
    url: "altro://newtab",
    loading: false,
    favicon: null,
    canBack: false,
    canForward: false,
    pinned: false,
    private: privateTab,
  };
  demo.push(tab);
  demoActiveId = id;
  return tab;
}

function demoFind(id: string): TabMeta | undefined {
  return demo.find((tab) => tab.id === id);
}

function demoClose(id: string, force = false): BrowserSnapshot {
  const index = demo.findIndex((tab) => tab.id === id);
  if (index < 0 || (demo[index].pinned && !force)) return demoSnapshot();
  demo.splice(index, 1);
  if (demoActiveId === id) demoActiveId = demo.at(-1)?.id ?? null;
  return demoSnapshot();
}

function demoPin(id: string, pinned: boolean): BrowserSnapshot {
  const index = demo.findIndex((tab) => tab.id === id);
  if (index < 0 || demo[index].pinned === pinned) return demoSnapshot();
  const [tab] = demo.splice(index, 1);
  tab.pinned = pinned;
  const insertAt = pinned
    ? demo.reduce((last, item, i) => (item.pinned ? i : last), -1) + 1
    : demo.findIndex((item) => !item.pinned);
  demo.splice(insertAt < 0 ? demo.length : insertAt, 0, tab);
  return demoSnapshot();
}

function demoCloseMany(id: string, onlyRight: boolean): BrowserSnapshot {
  const index = demo.findIndex((tab) => tab.id === id);
  if (index >= 0) {
    const kept = demo.filter((tab, i) => tab.pinned || i === index || (onlyRight && i < index));
    demo.splice(0, demo.length, ...kept);
    demoActiveId = id;
  }
  return demoSnapshot();
}

function demoNavigate(id: string, input: string): BrowserSnapshot {
  const tab = demoFind(id);
  if (tab) {
    tab.url = demoUrl(input);
    tab.title =
      tab.url === "altro://history"
        ? "История"
        : tab.url === "altro://downloads"
          ? "Загрузки"
          : tab.url === "altro://settings"
            ? "Настройки"
            : titleFromInput(input);
    tab.loading = false;
    tab.canBack = tab.url.startsWith("http");
    tab.canForward = false;
    if (!tab.private) demoVisit(tab.url, tab.title);
  }
  return demoSnapshot();
}

/** Демо-режим повторяет проверки Rust: схема http/https, заголовок из hostname. */
function demoBookmarkFields(input: BookmarkInput): { title: string; url: string } {
  const raw = input.url.trim();
  if (!raw) throw new Error("Введите адрес");
  const hasScheme = /^[a-z][a-z0-9+.-]*:\/\//i.test(raw);
  const url = hasScheme ? raw : `https://${raw}`;
  let hostname: string;
  try {
    hostname = new URL(url).hostname;
  } catch {
    throw new Error("Некорректный адрес");
  }
  if (!/^https?:\/\//i.test(url)) {
    throw new Error("Поддерживаются только адреса http и https");
  }
  return { title: input.title.trim() || hostname, url };
}

// В обычном браузере нет нативных операций с файлами и навигацией WebView.
const snapshot = async () => demoSnapshot();

export const demoIpc: BrowserIpc = {
  async pageZoom() {},
  snapshot,
  async tabNew(privateTab = false, _known, target) {
    const tab = demoTab(privateTab);
    if (target) demoNavigate(tab.id, target.input);
    if (target?.pinned) return demoPin(tab.id, true);
    return demoSnapshot();
  },
  async suggest(query) {
    return demoSuggest(query);
  },
  async tabClose(id) {
    return demoClose(id);
  },
  async tabCloseForced(id) {
    return demoClose(id, true);
  },
  async tabPin(id, pinned) {
    return demoPin(id, pinned);
  },
  async tabCloseOthers(id) { return demoCloseMany(id, false); },
  async tabCloseRight(id) { return demoCloseMany(id, true); },
  async tabSelect(id) {
    if (demoFind(id)) demoActiveId = id;
    return demoSnapshot();
  },
  async tabMove(id, toIndex) {
    const from = demo.findIndex((tab) => tab.id === id);
    if (from < 0) return demoSnapshot();
    const pinnedCount = demo.findIndex((tab) => !tab.pinned);
    const lastPinned = pinnedCount < 0 ? demo.length - 1 : pinnedCount - 1;
    const [min, max] = demo[from].pinned
      ? [0, lastPinned]
      : [pinnedCount < 0 ? 0 : pinnedCount, demo.length - 1];
    const target = Math.min(Math.max(toIndex, min), max);
    if (target === from) return demoSnapshot();
    const [tab] = demo.splice(from, 1);
    demo.splice(target, 0, tab);
    return demoSnapshot();
  },
  async navTo(id, input) {
    return demoNavigate(id, input);
  },
  navBack: snapshot,
  navForward: snapshot,
  navReload: snapshot,
  async navStop(id) {
    const tab = demoFind(id);
    if (tab) tab.loading = false;
    return demoSnapshot();
  },
  async uiOverlay() {},
  async uiFocusTab() {},
  async historyClear() {
    demoHistory.length = 0;
    return demoSnapshot();
  },
  async historyRemove(id) {
    const index = demoHistory.findIndex((entry) => entry.id === id);
    if (index >= 0) demoHistory.splice(index, 1);
    return demoSnapshot();
  },
  async bookmarkToggle(id) {
    const tab = demoFind(id);
    if (!tab || tab.url === "altro://newtab") return demoSnapshot();
    const index = demoBookmarks.findIndex((item) => item.url === tab.url);
    if (index >= 0) {
      demoBookmarks.splice(index, 1);
    } else {
      demoNextId += 1;
      demoBookmarks.push({
        id: `b-${demoNextId}`,
        title: tab.title,
        url: tab.url,
        favicon: tab.favicon ?? null,
      });
    }
    return demoSnapshot();
  },
  async bookmarksImport(entries, asTabs) {
    if (asTabs) {
      const before = demo.length;
      const seen = new Set(demo.map(t => t.url));
      for (const [title, url] of entries) {
        if (seen.has(url)) continue;
        seen.add(url);
        demo.push({ id: `tab-${++demoNextId}`, title, url, pinned: false, favicon: null,
          loading: false, canBack: false, canForward: false });
      }
      return [demoSnapshot(), demo.length - before];
    }
    const seen = new Set(demoBookmarks.map(item => JSON.stringify([item.url, item.folder ?? []])));
    const before = demoBookmarks.length;
    for (const [title, url, folder] of entries) {
      const key = JSON.stringify([url, folder]);
      if (seen.has(key)) continue;
      seen.add(key);
      demoBookmarks.push({ id: `b-${++demoNextId}`, title, url, folder, favicon: null });
    }
    return [demoSnapshot(), demoBookmarks.length - before];
  },
  async bookmarkSave(input) {
    const { title, url } = demoBookmarkFields(input);
    if (demoBookmarks.some((item) => item.url === url && item.id !== input.id)) {
      throw new Error("Такая закладка уже есть");
    }
    if (input.id !== null) {
      const index = demoBookmarks.findIndex((item) => item.id === input.id);
      if (index >= 0) {
        demoBookmarks[index] = { ...demoBookmarks[index], title, url };
      }
    } else {
      demoNextId += 1;
      demoBookmarks.push({ id: `b-${demoNextId}`, title, url, favicon: null });
    }
    return demoSnapshot();
  },
  async bookmarkRemove(id) {
    const index = demoBookmarks.findIndex((item) => item.id === id);
    if (index >= 0) demoBookmarks.splice(index, 1);
    return demoSnapshot();
  },
  downloadsClear: snapshot,
  downloadsRemove: snapshot,
  downloadPause: snapshot,
  downloadResume: snapshot,
  downloadCancel: snapshot,
  downloadDelete: snapshot,
  async downloadOpen() {},
  async downloadShow() {},
  async openProtectionHistory() { throw new Error("Требуется Windows"); },
};
