import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export interface TabMeta {
  loadError?: string | null;
  id: string;
  title: string;
  url: string;
  loading: boolean;
  progress: number;
  /** PNG иконка сайта в виде data: URL, если WebView2 её прислал. */
  favicon: string | null;
  canBack: boolean;
  canForward: boolean;
  pinned: boolean;
  /** Приватные вкладки не попадают в сохранённую сессию. */
  private?: boolean;
}

export interface HistoryEntry {
  id: string;
  title: string;
  url: string;
  visitedAt: number;
  /** Сколько раз открывали страницу. В старых данных отсутствует. */
  visitCount?: number;
}

/** Подсказка адресной строки, уже отсортированная в Rust. */
export interface Suggestion {
  url: string;
  title: string;
  host: string;
  visitCount: number;
  lastVisit: number;
  bookmark: boolean;
}

export interface Bookmark {
  id: string;
  title: string;
  url: string;
  /** Локальный data: URL из WebView2. Для старых закладок может отсутствовать. */
  favicon?: string | null;
  /** Размеры исходной иконки из WebView2 (могут отсутствовать у старых закладок). */
  faviconWidth?: number | null;
  faviconHeight?: number | null;
}

/** Данные формы закладки: id === null означает создание новой. */
export interface BookmarkInput {
  id: string | null;
  title: string;
  url: string;
}

export interface DownloadEntry {
  id: string;
  /** Вкладка-источник; в старых записях может отсутствовать. */
  tabId?: string | null;
  fileName: string;
  url: string;
  path: string | null;
  state: "active" | "paused" | "completed" | "failed" | "cancelled";
  receivedBytes: number;
  /** null — WebView2 не сообщил размер (нет Content-Length). */
  totalBytes: number | null;
  /** 0..100, если известен totalBytes. */
  progress: number | null;
  /** Текущая скорость в байтах в секунду; null — загрузка стоит. */
  speed: number | null;
  /** WebView2 разрешает продолжить прерванную загрузку. */
  canResume: boolean;
  /** Файл уже удалён с устройства после завершения. */
  deleted: boolean;
  startedAt: number;
  finishedAt: number | null;
}

export interface BrowserSnapshot {
  sequence?: number;
  tabs: TabMeta[];
  activeTabId: string | null;
  history: HistoryEntry[];
  bookmarks: Bookmark[];
  downloads: DownloadEntry[];
  /** Общий кэш иконок по домену (без `www.`). */
  favicons: Record<string, string>;
}

/** Имя события, которым контентные WebView просят хром выполнить горячую клавишу. */
export const HOTKEY_EVENT = "altro://hotkey";

/** В браузере (npm run dev без Tauri) включается демо-режим. */
export const isDesktop =
  typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

const demo: TabMeta[] = [];
const demoHistory: HistoryEntry[] = [];
const demoBookmarks: Bookmark[] = [];
const demoDownloads: DownloadEntry[] = [];
const demoFavicons: Record<string, string> = {};
let demoActiveId: string | null = null;
let demoNextId = 0;

function demoSnapshot(): BrowserSnapshot {
  return {
    tabs: [...demo],
    activeTabId: demoActiveId,
    history: [...demoHistory],
    bookmarks: [...demoBookmarks],
    downloads: [...demoDownloads],
    favicons: { ...demoFavicons },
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
  if (demoHistory.length > 500) demoHistory.shift();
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

  interface DemoCandidate {
    url: string;
    title: string;
    host: string;
    visitCount: number;
    lastVisit: number;
    bookmark: boolean;
  }
  const merged = new Map<string, DemoCandidate>();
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
    .map(({ item }) => ({ ...item }));
}

function demoTab(privateTab = false): TabMeta {
  const id = `demo-${Date.now().toString(36)}`;
  const tab: TabMeta = {
    id,
    title: privateTab ? "Приватная вкладка" : "Новая вкладка",
    url: "altro://newtab",
    loading: false,
    progress: 0,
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

function demoCloseMany(ids: string[]): BrowserSnapshot {
  for (const id of ids) demoClose(id);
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
    tab.progress = 0;
    tab.canBack = tab.url.startsWith("http");
    tab.canForward = false;
    demoVisit(tab.url, tab.title);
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

/** Демо-копия управления загрузками: меняем состояние записи. */
function demoDownloadUpdate(id: string, update: (item: DownloadEntry) => void): BrowserSnapshot {
  const item = demoDownloads.find((entry) => entry.id === id);
  if (item) update(item);
  return demoSnapshot();
}

export const ipc = {
  async pageZoom(id: string, direction: number): Promise<void> {
    if (isDesktop) await invoke("page_zoom", { id, direction });
  },
  async snapshot(): Promise<BrowserSnapshot> {
    if (!isDesktop) return demoSnapshot();
    return invoke<BrowserSnapshot>("snapshot");
  },

  async tabNew(privateTab = false): Promise<BrowserSnapshot> {
    if (!isDesktop) {
      demoTab(privateTab);
      return demoSnapshot();
    }
    return invoke<BrowserSnapshot>("tab_new", { private: privateTab });
  },

  /** До шести подсказок: история и закладки, отранжированные в Rust. */
  async suggest(query: string): Promise<Suggestion[]> {
    if (!isDesktop) return demoSuggest(query);
    return invoke<Suggestion[]>("suggest", { query });
  },

  async tabClose(id: string): Promise<BrowserSnapshot> {
    if (!isDesktop) return demoClose(id);
    return invoke<BrowserSnapshot>("tab_close", { id });
  },

  async tabCloseForced(id: string): Promise<BrowserSnapshot> {
    if (!isDesktop) return demoClose(id, true);
    return invoke<BrowserSnapshot>("tab_close_force", { id });
  },

  async tabPin(id: string, pinned: boolean): Promise<BrowserSnapshot> {
    if (!isDesktop) return demoPin(id, pinned);
    return invoke<BrowserSnapshot>("tab_pin", { id, pinned });
  },

  async tabCloseOthers(id: string): Promise<BrowserSnapshot> {
    if (!isDesktop) {
      demoCloseMany(demo.filter((tab) => tab.id !== id && !tab.pinned).map((tab) => tab.id));
      demoActiveId = id;
      return demoSnapshot();
    }
    return invoke<BrowserSnapshot>("tab_close_others", { id });
  },

  async tabCloseRight(id: string): Promise<BrowserSnapshot> {
    if (!isDesktop) {
      const index = demo.findIndex((tab) => tab.id === id);
      const ids = index < 0 ? [] : demo.slice(index + 1).filter((tab) => !tab.pinned).map((tab) => tab.id);
      demoCloseMany(ids);
      demoActiveId = id;
      return demoSnapshot();
    }
    return invoke<BrowserSnapshot>("tab_close_right", { id });
  },

  async tabSelect(id: string): Promise<BrowserSnapshot> {
    if (!isDesktop) {
      if (demoFind(id)) demoActiveId = id;
      return demoSnapshot();
    }
    return invoke<BrowserSnapshot>("tab_select", { id });
  },

  async tabMove(id: string, toIndex: number): Promise<BrowserSnapshot> {
    if (!isDesktop) {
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
    }
    return invoke<BrowserSnapshot>("tab_move", { id, toIndex });
  },

  async navTo(id: string, input: string): Promise<BrowserSnapshot> {
    if (!isDesktop) return demoNavigate(id, input);
    return invoke<BrowserSnapshot>("nav_to", { id, input });
  },

  async navBack(id: string): Promise<BrowserSnapshot> {
    if (!isDesktop) return demoSnapshot();
    return invoke<BrowserSnapshot>("nav_back", { id });
  },

  async navForward(id: string): Promise<BrowserSnapshot> {
    if (!isDesktop) return demoSnapshot();
    return invoke<BrowserSnapshot>("nav_forward", { id });
  },

  async navReload(id: string): Promise<BrowserSnapshot> {
    if (!isDesktop) return demoSnapshot();
    return invoke<BrowserSnapshot>("nav_reload", { id });
  },

  async uiOverlay(active: boolean): Promise<BrowserSnapshot> {
    if (!isDesktop) return demoSnapshot();
    return invoke<BrowserSnapshot>("ui_overlay", { active });
  },

  /** Возвращает нативный фокус активной вкладке после закрытия палитры. */
  async uiFocusTab(): Promise<void> {
    if (!isDesktop) return;
    await invoke("ui_focus_tab");
  },

  async historyClear(): Promise<BrowserSnapshot> {
    if (!isDesktop) {
      demoHistory.length = 0;
      return demoSnapshot();
    }
    return invoke<BrowserSnapshot>("history_clear");
  },

  async bookmarkToggle(id: string): Promise<BrowserSnapshot> {
    if (!isDesktop) {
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
    }
    return invoke<BrowserSnapshot>("bookmark_toggle", { id });
  },

  async bookmarkSave(input: BookmarkInput): Promise<BrowserSnapshot> {
    if (!isDesktop) {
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
    }
    return invoke<BrowserSnapshot>("bookmark_save", {
      id: input.id,
      title: input.title,
      url: input.url,
    });
  },

  async bookmarkRemove(id: string): Promise<BrowserSnapshot> {
    if (!isDesktop) {
      const index = demoBookmarks.findIndex((item) => item.id === id);
      if (index >= 0) demoBookmarks.splice(index, 1);
      return demoSnapshot();
    }
    return invoke<BrowserSnapshot>("bookmark_remove", { id });
  },

  async downloadsClear(): Promise<BrowserSnapshot> {
    if (!isDesktop) {
      demoDownloads.length = 0;
      return demoSnapshot();
    }
    return invoke<BrowserSnapshot>("downloads_clear");
  },

  async downloadsRemove(id: string): Promise<BrowserSnapshot> {
    if (!isDesktop) {
      const index = demoDownloads.findIndex((item) => item.id === id);
      if (index >= 0) demoDownloads.splice(index, 1);
      return demoSnapshot();
    }
    return invoke<BrowserSnapshot>("downloads_remove", { id });
  },

  async downloadPause(id: string): Promise<BrowserSnapshot> {
    if (!isDesktop) {
      return demoDownloadUpdate(id, (item) => {
        if (item.state !== "active") return;
        item.state = "paused";
        item.canResume = true;
        item.speed = null;
      });
    }
    return invoke<BrowserSnapshot>("download_pause", { id });
  },

  async downloadResume(id: string): Promise<BrowserSnapshot> {
    if (!isDesktop) {
      return demoDownloadUpdate(id, (item) => {
        if (item.state !== "paused" && !(item.state === "failed" && item.canResume)) return;
        item.state = "active";
        item.canResume = false;
        item.finishedAt = null;
      });
    }
    return invoke<BrowserSnapshot>("download_resume", { id });
  },

  async downloadCancel(id: string): Promise<BrowserSnapshot> {
    if (!isDesktop) {
      return demoDownloadUpdate(id, (item) => {
        if (item.state === "completed" || item.state === "cancelled") return;
        item.state = "cancelled";
        item.canResume = false;
        item.speed = null;
        item.finishedAt = Math.floor(Date.now() / 1000);
      });
    }
    return invoke<BrowserSnapshot>("download_cancel", { id });
  },

  /** Удаляет файл завершённой загрузки в корзину; путь на фронт не передаётся. */
  async downloadDelete(id: string): Promise<BrowserSnapshot> {
    if (!isDesktop) {
      return demoDownloadUpdate(id, (item) => {
        if (item.state !== "completed") return;
        item.deleted = true;
        item.path = null;
      });
    }
    return invoke<BrowserSnapshot>("download_delete", { id });
  },

  /** Открывает завершённый файл системной программой по умолчанию. */
  async downloadOpen(id: string): Promise<void> {
    if (!isDesktop) return;
    await invoke("download_open", { id });
  },

  /** Показывает завершённый файл в папке загрузок. */
  async downloadShow(id: string): Promise<void> {
    if (!isDesktop) return;
    await invoke("download_show", { id });
  },
};

/** Rust эмитит снимок состояния после изменений, у которых может не быть ответа IPC. */
export function onSnapshot(handler: (snapshot: BrowserSnapshot) => void) {
  if (!isDesktop) return Promise.resolve(() => {});
  return listen<BrowserSnapshot>("tab://updated", (event) =>
    handler(event.payload),
    { target: "chrome" },
  );
}
