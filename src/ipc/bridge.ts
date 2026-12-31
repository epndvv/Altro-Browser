import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export interface TabMeta {
  loadError?: string | null;
  id: string;
  title: string;
  url: string;
  loading: boolean;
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
  folder?: string[];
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
  failureReason?: string;
  /** Файл уже удалён с устройства после завершения. */
  deleted: boolean;
  startedAt: number;
  finishedAt: number | null;
}

export interface BrowserSnapshot {
  sequence?: number;
  searchEngine?: string;
  askDownloadLocation?: boolean;
  downloadFolder?: string | null;
  systemDownloadFolder?: string | null;
  extensionNames?: string[];
  historyTotal?: number;
  recordsRevision?: number;
  tabs: TabMeta[];
  activeTabId: string | null;
  history: HistoryEntry[];
  bookmarks: Bookmark[];
  downloads: DownloadEntry[];
  /** Общий кэш иконок по домену (без `www.`). */
  faviconRevision?: number;
  favicons: Record<string, string>;
}

export type BrowserUpdate = BrowserSnapshot | Pick<BrowserSnapshot, "sequence" | "downloads">;

/** Имя события, которым контентные WebView просят хром выполнить горячую клавишу. */
export const HOTKEY_EVENT = "altro://hotkey";

/** В браузере (npm run dev без Tauri) включается демо-режим. */
export const isDesktop =
  typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

// Восстанавливаем пропущенные части из снимка, с которым отправлена команда.
// Пока WebView отвечает, в store уже могло прийти более новое событие.
async function snapshotCommand(command: string, args: Record<string, unknown>, known?: BrowserSnapshot) {
  const next = await invoke<BrowserSnapshot>(command, {
    ...args, faviconRevision: known?.faviconRevision, recordsRevision: known?.recordsRevision,
  });
  if (known?.recordsRevision !== undefined && next.recordsRevision === known.recordsRevision) {
    next.history = known.history;
    next.bookmarks = known.bookmarks;
  }
  if (known?.faviconRevision !== undefined && next.faviconRevision === known.faviconRevision) {
    next.favicons = known.favicons;
  }
  return next;
}

const desktop = {
  pageZoom(id: string, direction: number): Promise<void> {
    return invoke<void>("page_zoom", { id, direction });
  },
  snapshot(): Promise<BrowserSnapshot> {
    return invoke<BrowserSnapshot>("snapshot");
  },

  tabNew(privateTab = false, known?: BrowserSnapshot, target?: { input: string; pinned?: boolean }) {
    return snapshotCommand("tab_new", { private: privateTab, ...target }, known);
  },

  /** До шести подсказок: история и закладки, отранжированные в Rust. */
  suggest(query: string): Promise<Suggestion[]> {
    return invoke<Suggestion[]>("suggest", { query });
  },

  tabClose(id: string, known?: BrowserSnapshot) {
    return snapshotCommand("tab_close", { id }, known);
  },

  tabCloseForced(id: string, known?: BrowserSnapshot) {
    return snapshotCommand("tab_close_force", { id }, known);
  },

  tabPin(id: string, pinned: boolean, known?: BrowserSnapshot) {
    return snapshotCommand("tab_pin", { id, pinned }, known);
  },

  tabCloseOthers(id: string, known?: BrowserSnapshot) {
    return snapshotCommand("tab_close_others", { id }, known);
  },

  tabCloseRight(id: string, known?: BrowserSnapshot) {
    return snapshotCommand("tab_close_right", { id }, known);
  },

  tabSelect(id: string, known?: BrowserSnapshot) {
    return snapshotCommand("tab_select", { id }, known);
  },

  tabMove(id: string, toIndex: number, known?: BrowserSnapshot) {
    return snapshotCommand("tab_move", { id, toIndex }, known);
  },

  navTo(id: string, input: string, known?: BrowserSnapshot) {
    return snapshotCommand("nav_to", { id, input }, known);
  },

  navBack(id: string, known?: BrowserSnapshot) {
    return snapshotCommand("nav_back", { id }, known);
  },

  navForward(id: string, known?: BrowserSnapshot) {
    return snapshotCommand("nav_forward", { id }, known);
  },

  navReload(id: string, known?: BrowserSnapshot) {
    return snapshotCommand("nav_reload", { id }, known);
  },

  navStop(id: string, known?: BrowserSnapshot) {
    return snapshotCommand("nav_stop", { id }, known);
  },

  uiOverlay(active: boolean): Promise<void> {
    return invoke<void>("ui_overlay", { active });
  },

  /** Возвращает нативный фокус активной вкладке после закрытия палитры. */
  uiFocusTab(): Promise<void> {
    return invoke<void>("ui_focus_tab");
  },

  historyClear(known?: BrowserSnapshot) {
    return snapshotCommand("history_clear", {}, known);
  },

  historyRemove(id: string, known?: BrowserSnapshot) {
    return snapshotCommand("history_remove", { id }, known);
  },

  bookmarkToggle(id: string, known?: BrowserSnapshot) {
    return snapshotCommand("bookmark_toggle", { id }, known);
  },

  bookmarksImport(entries: [string, string, string[]][], asTabs: boolean): Promise<[BrowserSnapshot, number]> {
    return invoke<[BrowserSnapshot, number]>("bookmarks_import", { entries, asTabs });
  },

  bookmarkSave(input: BookmarkInput, known?: BrowserSnapshot) {
    return snapshotCommand("bookmark_save", {
      id: input.id,
      title: input.title,
      url: input.url,
    }, known);
  },

  bookmarkRemove(id: string, known?: BrowserSnapshot) {
    return snapshotCommand("bookmark_remove", { id }, known);
  },

  downloadsClear(known?: BrowserSnapshot) {
    return snapshotCommand("downloads_clear", {}, known);
  },

  downloadsRemove(id: string, known?: BrowserSnapshot) {
    return snapshotCommand("downloads_remove", { id }, known);
  },

  downloadPause(id: string, known?: BrowserSnapshot) {
    return snapshotCommand("download_pause", { id }, known);
  },

  downloadResume(id: string, known?: BrowserSnapshot) {
    return snapshotCommand("download_resume", { id }, known);
  },

  downloadCancel(id: string, known?: BrowserSnapshot) {
    return snapshotCommand("download_cancel", { id }, known);
  },

  /** Удаляет файл завершённой загрузки в корзину; путь на фронт не передаётся. */
  downloadDelete(id: string, known?: BrowserSnapshot) {
    return snapshotCommand("download_delete", { id }, known);
  },

  /** Открывает завершённый файл системной программой по умолчанию. */
  downloadOpen(id: string): Promise<void> {
    return invoke<void>("download_open", { id });
  },

  /** Показывает завершённый файл в папке загрузок. */
  downloadShow(id: string): Promise<void> {
    return invoke<void>("download_show", { id });
  },

  openProtectionHistory(): Promise<void> {
    return invoke<void>("open_protection_history");
  },
};

export type BrowserIpc = typeof desktop;
export const ipc: BrowserIpc = isDesktop ? desktop : (await import("./demo")).demoIpc;

/** Нативные события вкладок и обновления списка загрузок. */
export function onSnapshot(handler: (snapshot: BrowserUpdate) => void) {
  if (!isDesktop) return Promise.resolve(() => {});
  return listen<BrowserUpdate>("tab://updated", (event) =>
    handler(event.payload),
    { target: "chrome" },
  );
}
