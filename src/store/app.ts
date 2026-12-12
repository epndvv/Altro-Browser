import { computed, signal } from "@preact/signals";
import { ipc, type BookmarkInput, type BrowserSnapshot, type TabMeta } from "../ipc/bridge";

/** Общий помощник копирования: Clipboard API с fallback на textarea (utils/dom.ts). */
export { copyText } from "../utils/dom";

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
export const canBack = computed(() => activeTab.value?.canBack ?? false);
export const canForward = computed(() => activeTab.value?.canForward ?? false);
export const history = computed(() => browser.value.history);
export const bookmarks = computed(() => browser.value.bookmarks);
export const downloads = computed(() => browser.value.downloads);
/** Общий кэш иконок по домену — им пользуется история. */
export const favicons = computed(() => browser.value.favicons ?? {});
export const activeBookmarked = computed(() => {
  const url = activeTab.value?.url;
  return !!url && url !== "altro://newtab" && bookmarks.value.some((item) => item.url === url);
});

export const paletteOpen = signal(false);
export const menuOpen = signal(false);
export const downloadsOpen = signal(false);
/** Подсказки адресной строки — хром нужно поднять над WebView страницы. */
export const suggestOpen = signal(false);
export const theme = signal<Theme>(readTheme());

export interface TabMenuState {
  tabId: string;
  /** Координаты относительно окна, уже с учётом границ. */
  x: number;
  y: number;
}

export const tabMenu = signal<TabMenuState | null>(null);
/** Закрытые вкладки живут только в памяти и нужны для Ctrl+Shift+T. */
export const closedTabs = signal<TabMeta[]>([]);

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

function sameValue(a: unknown, b: unknown): boolean {
  if (a === b) return true;
  if (typeof a !== "object" || a === null || typeof b !== "object" || b === null) return false;

  const left = a as Record<string, unknown>;
  const right = b as Record<string, unknown>;
  const leftKeys = Object.keys(left);
  const rightKeys = Object.keys(right);
  if (leftKeys.length !== rightKeys.length) return false;
  return leftKeys.every((key) => left[key] === right[key]);
}

function reuseItems<T extends StoredItem>(previous: T[], next: T[]): T[] {
  if (previous.length === 0 || next.length === 0) return next;

  const previousById = new Map(previous.map((item) => [item.id, item]));
  let changed = previous.length !== next.length;
  const merged = next.map((item) => {
    const old = previousById.get(item.id);
    if (old && sameValue(old, item)) return old;
    changed = true;
    return item;
  });

  if (!changed && previous.every((item, index) => item === merged[index])) return previous;
  return merged;
}

function sameRecord(a: Record<string, string>, b: Record<string, string>): boolean {
  const aKeys = Object.keys(a);
  const bKeys = Object.keys(b);
  return aKeys.length === bKeys.length && aKeys.every((key) => a[key] === b[key]);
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

export function applySnapshot(next: BrowserSnapshot) {
  if ((next.sequence ?? 0) < (browser.value.sequence ?? 0)) return;
  const removed = browser.value.tabs.filter(
    (tab) => !tab.private && !next.tabs.some((item) => item.id === tab.id),
  );
  if (removed.length > 0) {
    closedTabs.value = [...closedTabs.value, ...removed].slice(-50);
  }
  const previous = browser.value;
  const favicons = next.favicons ?? {};
  browser.value = {
    ...next,
    tabs: reuseItems(previous.tabs, next.tabs ?? []),
    history: reuseItems(previous.history, next.history ?? []),
    bookmarks: reuseItems(previous.bookmarks, next.bookmarks ?? []),
    downloads: reuseItems(previous.downloads, next.downloads ?? []),
    favicons: sameRecord(previous.favicons, favicons) ? previous.favicons : favicons,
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
    try { applySnapshot(await ipc.tabNew(privateTab)); }
    finally { creatingBlank.value--; }
  });
}

/** Приватная вкладка не пишется в сессию и не оставляет историю. */
export async function addPrivateTab(): Promise<void> {
  await addTab(true);
}

export async function closeTab(id: string, force = false): Promise<void> {
  let next = force ? await ipc.tabCloseForced(id) : await ipc.tabClose(id);
  if (next.tabs.length === 0) next = await ipc.tabNew();
  applySnapshot(next);
}

export async function togglePin(id: string): Promise<void> {
  const tab = tabs.value.find((item) => item.id === id);
  if (!tab) return;
  applySnapshot(await ipc.tabPin(id, !tab.pinned));
}

export async function closeOtherTabs(id: string): Promise<void> {
  applySnapshot(await ipc.tabCloseOthers(id));
}

export async function closeTabsToRight(id: string): Promise<void> {
  applySnapshot(await ipc.tabCloseRight(id));
}

export async function duplicateTab(tab: TabMeta): Promise<void> {
  const created = await ipc.tabNew(tab.private);
  const id = created.activeTabId;
  if (!id) {
    applySnapshot(created);
    return;
  }
  applySnapshot(await ipc.navTo(id, tab.url));
}

export async function reopenClosedTab(): Promise<void> {
  const index = closedTabs.value.length - 1;
  const closed = closedTabs.value[index];
  if (!closed) return;
  // Забираем запись синхронно: быстрые Ctrl+Shift+T не должны открыть одну вкладку дважды.
  closedTabs.value = closedTabs.value.slice(0, index);
  const restoreOnError = () => {
    closedTabs.value = [...closedTabs.value.slice(0, index), closed, ...closedTabs.value.slice(index)].slice(-50);
  };
  try {
    const created = await ipc.tabNew();
    const id = created.activeTabId;
    if (!id) throw new Error("reopened tab has no id");
    let next = await ipc.navTo(id, closed.url);
    if (closed.pinned) next = await ipc.tabPin(id, true);
    applySnapshot(next);
  } catch (error) {
    console.error("Не удалось восстановить вкладку", error);
    restoreOnError();
  }
}

export function selectTab(id: string): Promise<void> {
  return enqueueTab(async () => applySnapshot(await ipc.tabSelect(id)));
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
    if (target && index !== current) applySnapshot(await ipc.tabSelect(target.id));
  });
}

/** Переставляет вкладку, не трогая её WebView и активную страницу. */
export async function moveTab(id: string, toIndex: number): Promise<void> {
  applySnapshot(await ipc.tabMove(id, toIndex));
}

export async function navigate(input: string): Promise<void> {
  if (creatingBlank.value) await tabQueue;
  const id = activeTabId.value;
  if (!id) return;
  applySnapshot(await ipc.navTo(id, input));
}

export async function navBack(): Promise<void> {
  const id = activeTabId.value;
  if (!id) return;
  applySnapshot(await ipc.navBack(id));
}

export async function navForward(): Promise<void> {
  const id = activeTabId.value;
  if (!id) return;
  applySnapshot(await ipc.navForward(id));
}

export async function navReload(id?: string): Promise<void> {
  const target = id ?? activeTabId.value;
  if (!target) return;
  const failed = tabs.value.find(t => t.id === target && t.loadError);
  if (failed) { applySnapshot(await ipc.navTo(target, failed.url)); return; }
  applySnapshot(await ipc.navReload(target));
}

export async function clearHistory(): Promise<void> {
  applySnapshot(await ipc.historyClear());
}

export async function clearDownloads(): Promise<void> {
  applySnapshot(await ipc.downloadsClear());
}

export async function removeDownload(id: string): Promise<void> {
  applySnapshot(await ipc.downloadsRemove(id));
}

export async function pauseDownload(id: string): Promise<void> {
  try {
    applySnapshot(await ipc.downloadPause(id));
  } catch (error) {
    console.error("Не удалось поставить загрузку на паузу", error);
  }
}

export async function resumeDownload(id: string): Promise<void> {
  try {
    applySnapshot(await ipc.downloadResume(id));
  } catch (error) {
    console.error("Не удалось продолжить загрузку", error);
  }
}

export async function cancelDownload(id: string): Promise<void> {
  try {
    applySnapshot(await ipc.downloadCancel(id));
  } catch (error) {
    console.error("Не удалось отменить загрузку", error);
  }
}

/** Удаляет скачанный файл в корзину. Подтверждение — в интерфейсе. */
export async function deleteDownload(id: string): Promise<void> {
  try {
    applySnapshot(await ipc.downloadDelete(id));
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
  applySnapshot(await ipc.bookmarkToggle(target));
}

/** Создаёт («id: null») или редактирует закладку; ошибки IPC остаются для формы. */
export async function saveBookmark(input: BookmarkInput): Promise<void> {
  applySnapshot(await ipc.bookmarkSave(input));
}

export async function removeBookmark(id: string): Promise<void> {
  applySnapshot(await ipc.bookmarkRemove(id));
}

/** Открывает страницу в отдельной вкладке — так ведут себя внутренние страницы Chrome. */
export async function openInNewTab(url: string): Promise<void> {
  const created = await ipc.tabNew();
  const id = created.activeTabId;
  if (!id) {
    applySnapshot(created);
    return;
  }
  applySnapshot(await ipc.navTo(id, url));
}
