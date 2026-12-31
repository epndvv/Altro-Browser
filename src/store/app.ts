import { computed, signal } from "@preact/signals";
import { invoke } from "@tauri-apps/api/core";
import { ipc, isDesktop, type BookmarkInput, type BrowserSnapshot, type BrowserUpdate, type TabMeta } from "../ipc/bridge";

type Theme = "dark" | "light";

type StoredItem = { id: string };

const empty: BrowserSnapshot = {
  tabs: [],
  activeTabId: null,
  history: [],
  bookmarks: [],
  downloads: [],
  favicons: {},
};

const browser = signal<BrowserSnapshot>(empty);
export const tabs = computed(() => browser.value.tabs);
export const activeTabId = computed(() => browser.value.activeTabId);
export const activeTab = computed(() =>
  tabs.value.find((tab) => tab.id === activeTabId.value),
);
export const activeUrl = computed(() => activeTab.value?.url ?? "");
export const canBack = computed(() => activeTab.value?.canBack ?? false);
export const canForward = computed(() => activeTab.value?.canForward ?? false);
export const history = computed(() => browser.value.history);
export const historyTotal = computed(() => browser.value.historyTotal ?? history.value.length);
export const downloadFolder = computed(() => browser.value.downloadFolder ?? null);
export const systemDownloadFolder = computed(() => browser.value.systemDownloadFolder ?? "Системная папка «Загрузки»");
export const askDownloadLocation = computed(() => browser.value.askDownloadLocation ?? false);
export const searchEngine = computed(() => browser.value.searchEngine ?? "Google");
const EMPTY_NAMES: string[] = [];
export const extensionNames = computed(() => browser.value.extensionNames ?? EMPTY_NAMES);
export const bookmarks = computed(() => browser.value.bookmarks);
export const downloads = computed(() => browser.value.downloads);
export const activeDownloadCount = computed(() =>
  downloads.value.reduce((count, item) => count + Number(item.state === "active"), 0),
);
/** Общий кэш иконок по домену — им пользуется история. */
export const favicons = computed(() => browser.value.favicons ?? {});
export const activeBookmarked = computed(() => {
  const url = activeUrl.value;
  return !!url && url !== "altro://newtab" && bookmarks.value.some((item) => item.url === url);
});

export const paletteOpen = signal(false);
export const menuOpen = signal(false);
export const downloadsOpen = signal(false);
export const shieldOpen = signal(false);
export const historyClearOpen = signal(false);
/** Подсказки адресной строки — хром нужно поднять над WebView страницы. */
export const suggestOpen = signal(false);
export const theme = signal<Theme>(readTheme());
export type SettingsSection = "appearance" | "shield" | "passwords" | "downloads" | "data" | "search" | "shortcuts" | "updates" | "about";
export const settingsSection = signal<SettingsSection>("appearance");
export type TabPosition = "top" | "left";
export type TabShape = "attached" | "floating";
export const tabPosition = signal<TabPosition>("top");
export const tabShape = signal<TabShape>(readLayoutValue("altro.tabShape") === "floating" ? "floating" : "attached");
export const tabLayoutBusy = signal(false);
export const tabLayoutError = signal("");
function readLayoutValue(key: string) { try { return localStorage.getItem(key); } catch { return null; } }
function saveLayoutValue(key: string, value: string) { try { localStorage.setItem(key, value); } catch { /* local storage unavailable */ } }
export function readTabPosition(): TabPosition { return readLayoutValue("altro.tabPosition") === "left" ? "left" : "top"; }
export async function applyTabPosition(next: TabPosition) {
  if (tabLayoutBusy.value) return;
  tabLayoutBusy.value = true; tabLayoutError.value = "";
  try {
    if (isDesktop) await invoke("tab_sidebar", {visible: next === "left"});
    tabPosition.value = next; saveLayoutValue("altro.tabPosition", next);
  } catch (error) { tabLayoutError.value = "Не удалось изменить расположение вкладок."; console.error(error); }
  finally { tabLayoutBusy.value = false; }
}
export function applyTabShape(next: TabShape) { tabShape.value = next; saveLayoutValue("altro.tabShape", next); }

interface TabMenuState {
  tabId: string;
  /** Координаты относительно окна, уже с учётом границ. */
  x: number;
  y: number;
}

export const tabMenu = signal<TabMenuState | null>(null);
/** Закрытые вкладки живут только в памяти и нужны для Ctrl+Shift+T. */
export const closedTabs = signal<Pick<TabMeta, "url" | "pinned">[]>([]);

function readTheme(): Theme {
  try {
    // `lumen.theme` — legacy-ключ; читаем один раз для совместимости.
    const stored =
      localStorage.getItem("altro.theme") ?? localStorage.getItem("lumen.theme");
    if (stored === "light" || stored === "dark") return stored;
  } catch {
    /* нет доступа к localStorage — ниже системная тема */
  }

  return window.matchMedia?.("(prefers-color-scheme: light)").matches ? "light" : "dark";
}

function sameStrings(a: string[] = EMPTY_NAMES, b: string[] = EMPTY_NAMES): boolean {
  return a === b || (a.length === b.length && a.every((name, i) => name === b[i]));
}

function sameRecord(a: object, b: object): boolean {
  if (a === b) return true;
  const left = a as Record<string, unknown>;
  const right = b as Record<string, unknown>;
  const keys = Object.keys(left);
  return keys.length === Object.keys(right).length &&
    keys.every((key) => {
      const a = left[key], b = right[key];
      if (key === "folder" && Array.isArray(a) && Array.isArray(b))
        return sameStrings(a, b);
      return Object.hasOwn(right, key) && a === b;
    });
}

function reuseItems<T extends StoredItem>(previous: T[], next: T[]): T[] {
  if (previous === next || (!previous.length && !next.length)) return previous;
  if (!previous.length || !next.length) return next;

  // При неизменном порядке обходится без индекса по id и копии массива.
  let byId: Map<string, T> | undefined;
  let merged: T[] | undefined;
  for (let i = 0; i < next.length; i++) {
    const item = next[i];
    let old: T | undefined = previous[i];
    if (old && old.id !== item.id) {
      byId ??= new Map(previous.map((entry) => [entry.id, entry]));
      old = byId.get(item.id);
    }
    const value = old && sameRecord(old, item) ? old : item;
    if (value !== previous[i]) {
      merged ??= previous.slice(0, next.length);
      merged[i] = value;
    }
  }
  return merged ?? (previous.length === next.length ? previous : previous.slice(0, next.length));
}

export function applyTheme(next: Theme) {
  theme.value = next;
  document.documentElement.dataset.theme = next;
  try {
    localStorage.setItem("altro.theme", next);
  } catch {
    /* приватный режим — просто не сохраняем */
  }
}

export function toggleTheme() {
  applyTheme(theme.value === "dark" ? "light" : "dark");
}

// Событие прогресса может обогнать ответ команды. У вкладок и загрузок
// отдельные номера последних изменений, чтобы ни одна часть не откатилась.
let downloadsSequence = 0;

export function applySnapshot(next: BrowserUpdate) {
  const previous = browser.peek();
  const sequence = next.sequence ?? 0;
  if (sequence < (previous.sequence ?? 0)) return;

  let currentDownloads = previous.downloads;
  if (sequence >= downloadsSequence) {
    downloadsSequence = sequence;
    currentDownloads = reuseItems(previous.downloads, next.downloads);
    // Новые загрузки добавляются в конец, при обычном прогрессе список id не нужен.
    if (currentDownloads.at(-1)?.id !== previous.downloads.at(-1)?.id) {
      const known = new Set(previous.downloads.map((item) => item.id));
      if (currentDownloads.some((item) => item.state === "active" && !known.has(item.id))) {
        menuOpen.value = false;
        paletteOpen.value = false;
        tabMenu.value = null;
        downloadsOpen.value = true;
        shieldOpen.value = false;
      }
    }
  }
  if (!("tabs" in next)) {
    if (currentDownloads !== previous.downloads) {
      browser.value = { ...previous, downloads: currentDownloads };
    }
    return;
  }

  const nextTabs = reuseItems(previous.tabs, next.tabs);
  if (next.activeTabId !== previous.activeTabId) shieldOpen.value = false;
  if (nextTabs !== previous.tabs && (nextTabs.length < previous.tabs.length ||
    previous.tabs.some((tab, i) => tab.id !== nextTabs[i].id))) {
    const ids = new Set(nextTabs.map((tab) => tab.id));
    const removed = previous.tabs
      .filter((tab) => !tab.private && !ids.has(tab.id))
      .map(({ url, pinned }) => ({ url, pinned }));
    if (removed.length) closedTabs.value = [...closedTabs.value, ...removed].slice(-50);
  }
  // Full WebView events also carry revision numbers. Avoid comparing every
  // record when only a page title or its loading state changed.
  const sameRecords = next.recordsRevision !== undefined && next.recordsRevision === previous.recordsRevision;
  browser.value = {
    ...next,
    tabs: nextTabs,
    extensionNames: sameStrings(previous.extensionNames, next.extensionNames)
      ? previous.extensionNames : next.extensionNames,
    history: sameRecords ? previous.history : reuseItems(previous.history, next.history),
    bookmarks: sameRecords ? previous.bookmarks : reuseItems(previous.bookmarks, next.bookmarks),
    downloads: currentDownloads,
    favicons: next.faviconRevision !== undefined && next.faviconRevision === previous.faviconRevision
      ? previous.favicons
      : next.favicons,
  };
}

let tabQueue: Promise<void> = Promise.resolve();
function enqueueTab(action: () => Promise<void>): Promise<void> {
  tabQueue = tabQueue.then(action).catch(() => console.error("Не удалось изменить вкладку"));
  return tabQueue;
}

export const creatingBlank = signal(0);
export function addTab(privateTab = false, fromPage = false): Promise<void> {
  paletteOpen.value = false;
  menuOpen.value = false;
  tabMenu.value = null;
  downloadsOpen.value = false;
  creatingBlank.value++;
  window.dispatchEvent(new CustomEvent("altro:blank-input", { detail: { fromPage } }));
  return enqueueTab(async () => {
    try { applySnapshot(await ipc.tabNew(privateTab, browser.peek())); }
    finally { creatingBlank.value--; }
  });
}

export function closeTab(id: string, force = false): Promise<void> {
  return enqueueTab(async () => {
    const close = force ? ipc.tabCloseForced : ipc.tabClose;
    const next = await close(id, browser.peek());
    applySnapshot(next.tabs.length ? next : await ipc.tabNew(false, browser.peek()));
  });
}

export async function togglePin(id: string): Promise<void> {
  const tab = tabs.value.find((item) => item.id === id);
  if (!tab) return;
  applySnapshot(await ipc.tabPin(id, !tab.pinned, browser.peek()));
}

export async function closeOtherTabs(id: string): Promise<void> {
  applySnapshot(await ipc.tabCloseOthers(id, browser.peek()));
}

export async function closeTabsToRight(id: string): Promise<void> {
  applySnapshot(await ipc.tabCloseRight(id, browser.peek()));
}

export async function reopenClosedTab(): Promise<void> {
  const index = closedTabs.value.length - 1;
  const closed = closedTabs.value[index];
  if (!closed) return;
  // Забираем запись синхронно: быстрые Ctrl+Shift+T не должны открыть одну вкладку дважды.
  closedTabs.value = closedTabs.value.slice(0, index);
  return enqueueTab(async () => {
    try {
      applySnapshot(await ipc.tabNew(false, browser.peek(), { input: closed.url, pinned: closed.pinned }));
    } catch (error) {
      console.error("Не удалось восстановить вкладку", error);
      closedTabs.value = [...closedTabs.value.slice(0, index), closed, ...closedTabs.value.slice(index)].slice(-50);
    }
  });
}

export function selectTab(id: string): Promise<void> {
  return enqueueTab(async () => applySnapshot(await ipc.tabSelect(id, browser.peek())));
}

export function switchTab(action: string): Promise<void> {
  return enqueueTab(async () => {
    const list = tabs.value;
    if (!list.length) return;
    const current = list.findIndex(tab => tab.id === activeTabId.value);
    let index = Number(action.slice(4)) - 1;
    if (action === "next-tab") index = (current + 1) % list.length;
    if (action === "previous-tab") index = (current + list.length - 1) % list.length;
    if (action === "tab-9") index = list.length - 1;
    const target = list[index];
    if (target && index !== current) applySnapshot(await ipc.tabSelect(target.id, browser.peek()));
  });
}

/** Переставляет вкладку, не трогая её WebView и активную страницу. */
export async function moveTab(id: string, toIndex: number): Promise<void> {
  applySnapshot(await ipc.tabMove(id, toIndex, browser.peek()));
}

export async function navigate(input: string): Promise<void> {
  if (creatingBlank.value) await tabQueue;
  const id = activeTabId.value;
  if (!id) return;
  // Two quick submissions on a new tab must share one native WebView.
  return enqueueTab(async () => applySnapshot(await ipc.navTo(id, input, browser.peek())));
}

export async function navBack(): Promise<void> {
  const id = activeTabId.value;
  if (!id) return;
  applySnapshot(await ipc.navBack(id, browser.peek()));
}

export async function navForward(): Promise<void> {
  const id = activeTabId.value;
  if (!id) return;
  applySnapshot(await ipc.navForward(id, browser.peek()));
}

export async function navReload(id?: string): Promise<void> {
  const target = id ?? activeTabId.value;
  if (!target) return;
  const failed = tabs.value.find(t => t.id === target && t.loadError);
  if (failed) { applySnapshot(await ipc.navTo(target, failed.url, browser.peek())); return; }
  applySnapshot(await ipc.navReload(target, browser.peek()));
}

export async function navStop(id = activeTabId.value): Promise<void> {
  if (!id || !tabs.value.some(tab => tab.id === id && tab.loading)) return;
  applySnapshot(await ipc.navStop(id, browser.peek()));
}

export async function removeHistoryEntry(id: string): Promise<void> {
  applySnapshot(await ipc.historyRemove(id, browser.peek()));
}

export function clearHistory(): void {
  if (history.value.length) historyClearOpen.value = true;
}

export async function confirmHistoryClear(): Promise<void> {
  applySnapshot(await ipc.historyClear(browser.peek()));
  historyClearOpen.value = false;
}

export async function clearDownloads(): Promise<void> {
  applySnapshot(await ipc.downloadsClear(browser.peek()));
}

export async function removeDownload(id: string): Promise<void> {
  applySnapshot(await ipc.downloadsRemove(id, browser.peek()));
}

export async function pauseDownload(id: string): Promise<void> {
  try {
    applySnapshot(await ipc.downloadPause(id, browser.peek()));
  } catch (error) {
    console.error("Не удалось поставить загрузку на паузу", error);
  }
}

export async function resumeDownload(id: string): Promise<void> {
  try {
    applySnapshot(await ipc.downloadResume(id, browser.peek()));
  } catch (error) {
    console.error("Не удалось продолжить загрузку", error);
  }
}

export async function cancelDownload(id: string): Promise<void> {
  try {
    applySnapshot(await ipc.downloadCancel(id, browser.peek()));
  } catch (error) {
    console.error("Не удалось отменить загрузку", error);
  }
}

/** Удаляет скачанный файл в корзину. Подтверждение — в интерфейсе. */
export async function deleteDownload(id: string): Promise<void> {
  try {
    applySnapshot(await ipc.downloadDelete(id, browser.peek()));
  } catch (error) {
    console.error("Не удалось удалить файл", error);
  }
}

export async function openDownload(id: string): Promise<void> {
  try {
    await ipc.downloadOpen(id);
  } catch (error) {
    console.error("Не удалось открыть загрузку", error);
  }
}

export async function showDownloadInFolder(id: string): Promise<void> {
  try {
    await ipc.downloadShow(id);
  } catch (error) {
    console.error("Не удалось показать файл в папке", error);
  }
}

export async function toggleBookmark(id?: string): Promise<void> {
  const target = id ?? activeTabId.value;
  if (!target) return;
  applySnapshot(await ipc.bookmarkToggle(target, browser.peek()));
}

/** Создаёт («id: null») или редактирует закладку; ошибки IPC остаются для формы. */
export async function saveBookmark(input: BookmarkInput): Promise<void> {
  applySnapshot(await ipc.bookmarkSave(input, browser.peek()));
}

export async function removeBookmark(id: string): Promise<void> {
  applySnapshot(await ipc.bookmarkRemove(id, browser.peek()));
}

/** Открывает страницу в отдельной вкладке — так ведут себя внутренние страницы Chrome. */
export function openInNewTab(url: string, privateTab = false): Promise<void> {
  return enqueueTab(async () => applySnapshot(await ipc.tabNew(privateTab, browser.peek(), { input: url })));
}
