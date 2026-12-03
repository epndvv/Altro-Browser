import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export interface TabMeta {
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
}

export interface HistoryEntry {
  id: string;
  title: string;
  url: string;
  visitedAt: number;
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
  state: "active" | "completed" | "failed";
  receivedBytes: number;
  /** null — WebView2 не сообщил размер (нет Content-Length). */
  totalBytes: number | null;
  /** 0..100, если известен totalBytes. */
  progress: number | null;
  startedAt: number;
  finishedAt: number | null;
}

export interface BrowserSnapshot {
  tabs: TabMeta[];
  activeTabId: string | null;
  history: HistoryEntry[];
  bookmarks: Bookmark[];
  downloads: DownloadEntry[];
}

/** Имя события, которым контентные WebView просят хром выполнить горячую клавишу. */
export const HOTKEY_EVENT = "lumen://hotkey";

/** В браузере (npm run dev без Tauri) включается демо-режим. */
export const isDesktop =
  typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

const demo: TabMeta[] = [];
const demoHistory: HistoryEntry[] = [];
const demoBookmarks: Bookmark[] = [];
const demoDownloads: DownloadEntry[] = [];
let demoActiveId: string | null = null;
let demoNextId = 0;

function demoSnapshot(): BrowserSnapshot {
  return {
    tabs: [...demo],
    activeTabId: demoActiveId,
    history: [...demoHistory],
    bookmarks: [...demoBookmarks],
    downloads: [...demoDownloads],
  };
}

function titleFromInput(input: string): string {
  const value = input.trim();
  if (!value || value === "lumen://newtab") return "Новая вкладка";
  return value.length > 34 ? `${value.slice(0, 34)}…` : value;
}

function demoUrl(input: string): string {
  const value = input.trim();
  if (!value || value === "lumen://newtab") return "lumen://newtab";
  if (value.startsWith("lumen://")) return value;
  if (/^https?:\/\//i.test(value)) return value;
  if (value.includes(".") && !/\s/.test(value)) return `https://${value}/`;
  return `https://www.google.com/search?q=${encodeURIComponent(value)}`;
}

function demoVisit(url: string, title: string): void {
  if (!url.startsWith("http")) return;
  const last = demoHistory.at(-1);
  if (last?.url === url) {
    last.visitedAt = Math.floor(Date.now() / 1000);
    return;
  }
  demoNextId += 1;
  demoHistory.push({
    id: `h-${demoNextId}`,
    title,
    url,
    visitedAt: Math.floor(Date.now() / 1000),
  });
  if (demoHistory.length > 500) demoHistory.shift();
}

function demoTab(): TabMeta {
  const id = `demo-${Date.now().toString(36)}`;
  const tab: TabMeta = {
    id,
    title: "Новая вкладка",
    url: "lumen://newtab",
    loading: false,
    progress: 0,
    favicon: null,
    canBack: false,
    canForward: false,
    pinned: false,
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
      tab.url === "lumen://history"
        ? "История"
        : tab.url === "lumen://downloads"
          ? "Загрузки"
          : tab.url === "lumen://settings"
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

export const ipc = {
  async snapshot(): Promise<BrowserSnapshot> {
    if (!isDesktop) return demoSnapshot();
    return invoke<BrowserSnapshot>("snapshot");
  },

  async tabNew(): Promise<BrowserSnapshot> {
    if (!isDesktop) {
      demoTab();
      return demoSnapshot();
    }
    return invoke<BrowserSnapshot>("tab_new");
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
      if (!tab || tab.url === "lumen://newtab") return demoSnapshot();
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
  );
}
