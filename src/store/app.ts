import { computed, signal } from "@preact/signals";
import { ipc, type BookmarkInput, type BrowserSnapshot, type TabMeta } from "../ipc/bridge";

/** Общий помощник копирования: Clipboard API с fallback на textarea (utils/dom.ts). */
export { copyText } from "../utils/dom";

type Theme = "dark" | "light";

const empty: BrowserSnapshot = {
  tabs: [],
  activeTabId: null,
  history: [],
  bookmarks: [],
  downloads: [],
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
export const activeBookmarked = computed(() => {
  const url = activeTab.value?.url;
  return !!url && url !== "lumen://newtab" && bookmarks.value.some((item) => item.url === url);
});

export const paletteOpen = signal(false);
export const menuOpen = signal(false);
export const downloadsOpen = signal(false);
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
    return localStorage.getItem("lumen.theme") === "light" ? "light" : "dark";
  } catch {
    return "dark";
  }
}

export function applyTheme(next: Theme) {
  theme.value = next;
  document.documentElement.dataset.theme = next;
  try {
    localStorage.setItem("lumen.theme", next);
  } catch {
    /* приватный режим — просто не сохраняем */
  }
}

export function toggleTheme() {
  applyTheme(theme.value === "dark" ? "light" : "dark");
}

export function applySnapshot(next: BrowserSnapshot) {
  const removed = browser.value.tabs.filter(
    (tab) => !next.tabs.some((item) => item.id === tab.id),
  );
  if (removed.length > 0) {
    closedTabs.value = [...closedTabs.value, ...removed].slice(-50);
  }
  browser.value = {
    ...next,
    history: next.history ?? [],
    bookmarks: next.bookmarks ?? [],
    downloads: next.downloads ?? [],
  };
}

export async function addTab(): Promise<void> {
  applySnapshot(await ipc.tabNew());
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
  const created = await ipc.tabNew();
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

export async function selectTab(id: string): Promise<void> {
  applySnapshot(await ipc.tabSelect(id));
}

export async function navigate(input: string): Promise<void> {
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
  await addTab();
  await navigate(url);
}
