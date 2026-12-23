import { lazy, Suspense } from "preact/compat";
import { computed } from "@preact/signals";
import { listen } from "@tauri-apps/api/event";
import { Welcome, sources, showImport } from "../components/Welcome";
import { useEffect } from "preact/hooks";
import { BrowserMenu } from "../components/BrowserMenu/BrowserMenu";
import { CommandPalette } from "../components/CommandPalette/CommandPalette";
import { DownloadsBubble } from "../components/DownloadsBubble/DownloadsBubble";
import { NewTab } from "../components/NewTab/NewTab";
import { ShieldButton, ShieldMenu } from "../components/Shield/Shield";
import { NavBar } from "../components/NavBar/NavBar";
import { Omnibox } from "../components/Omnibox/Omnibox";
import { PasswordPrompt, passwordDialog } from "../components/PasswordPrompt";
import { FindBar, openFind, closeFind, findTab, inspectorTab } from "../components/PageTools/FindBar";
import { TabContextMenu } from "../components/TabContextMenu/TabContextMenu";
import { TabStrip } from "../components/TabStrip/TabStrip";
import { UpdateNotice } from "../components/UpdateNotice/UpdateNotice";
import { WhatsNew } from "../components/UpdateNotice/WhatsNew";
import {
  toggleMaximizeWindow,
  WindowControls,
} from "../components/WindowControls/WindowControls";
import { Icon } from "../components/ui/Icon";
import { ConfirmDialog } from "../components/ui/ConfirmDialog";
import { HOTKEY_EVENT, ipc, isDesktop, onSnapshot } from "../ipc/bridge";
import {
  activeBookmarked,
  activeTab,
  activeTabId,
  activeUrl,
  addTab,
  applySnapshot,
  applyTheme,
  closeTab,
  confirmHistoryClear,
  historyClearOpen,
  activeDownloadCount,
  downloadsOpen,
  shieldOpen,
  menuOpen,
  navBack,
  navForward,
  navReload,
  navStop,
  openInNewTab,
  paletteOpen,
  reopenClosedTab,
  suggestOpen,
  switchTab,
  tabMenu,
  theme,
  toggleBookmark,
} from "../store/app";
import { startUpdateChecks, updateNoticeOpen, whatsNewOpen } from "../updater";
import { focusOmnibox } from "../utils/dom";

const Inspector = lazy(() => import("../components/PageTools/Inspector").then(m => ({ default: m.Inspector })));
const HistoryPage = lazy(() => import("../components/HistoryPage/HistoryPage").then(m => ({ default: m.HistoryPage })));
const DownloadsPage = lazy(() => import("../components/DownloadsPage/DownloadsPage").then(m => ({ default: m.DownloadsPage })));
const SettingsPage = lazy(() => import("../components/SettingsPage/SettingsPage").then(m => ({ default: m.SettingsPage })));

function isTyping(target: EventTarget | null): boolean {
  const element = target as HTMLElement | null;
  return (
    !!element &&
    (element.tagName === "INPUT" ||
      element.tagName === "TEXTAREA" ||
      element.isContentEditable)
  );
}

type ShortcutAction =
  | "find" | "inspector"
  | `tab-${number}` | "next-tab" | "previous-tab" | "zoom-in" | "zoom-out" | "zoom-reset"
  | "palette"
  | "new-tab"
  | "new-private-tab"
  | "reopen-tab"
  | "close-tab"
  | "omnibox"
  | "reload"
  | "bookmark"
  | "history"
  | "downloads"
  | "back"
  | "forward"
  | "escape";

/** Одно место для хоткеев: клавиатура хрома и события из вкладок. */
function runShortcut(action: ShortcutAction, fromPage = false): void {
  if (sources.value) return;
  if (whatsNewOpen.value) {
    if (action === "escape") whatsNewOpen.value = false;
    return;
  }
  if (shieldOpen.value) {
    shieldOpen.value = false;
    if (action === "escape") return;
  }
  if (historyClearOpen.value) {
    if (action === "escape") historyClearOpen.value = false;
    return;
  }
  if (/^tab-[1-9]$/.test(action) || action === "next-tab" || action === "previous-tab") {
    void switchTab(action);
    return;
  }
  if (action.startsWith("zoom-")) {
    const id = activeTabId.value;
    if (id) void ipc.pageZoom(id, action === "zoom-in" ? 1 : action === "zoom-out" ? -1 : 0);
    return;
  }
  switch (action) {
    case "find":
    case "inspector": {
      const tab = activeTab.value;
      if (!tab || tab.loadError || tab.url.startsWith("altro://")) return;
      menuOpen.value = paletteOpen.value = downloadsOpen.value = false;
      tabMenu.value = null;
      if (action === "find") openFind(tab.id);
      else if (inspectorTab.value === tab.id) {
        inspectorTab.value = null;
        void ipc.uiFocusTab();
      } else inspectorTab.value = tab.id;
      break;
    }
    case "palette":
      menuOpen.value = false;
      tabMenu.value = null;
      paletteOpen.value = !paletteOpen.value;
      break;
    case "new-tab":
      void addTab(false, fromPage);
      break;
    case "new-private-tab":
      void addTab(true, fromPage);
      break;
    case "reopen-tab":
      void reopenClosedTab();
      break;
    case "close-tab": {
      const id = activeTabId.value;
      if (id) void closeTab(id);
      break;
    }
    case "omnibox":
      focusOmnibox();
      break;
    case "reload":
      void navReload();
      break;
    case "bookmark":
      void toggleBookmark();
      break;
    case "history":
      menuOpen.value = false;
      tabMenu.value = null;
      downloadsOpen.value = false;
      void openInNewTab("altro://history");
      break;
    case "downloads":
      menuOpen.value = false;
      tabMenu.value = null;
      downloadsOpen.value = false;
      void openInNewTab("altro://downloads");
      break;
    case "back":
      void navBack();
      break;
    case "forward":
      void navForward();
      break;
    case "escape":
      if (findTab.value && !paletteOpen.value && !menuOpen.value && !tabMenu.value &&
          !downloadsOpen.value && !suggestOpen.value) {
        closeFind();
        return;
      }
      if (!paletteOpen.value && !menuOpen.value && !tabMenu.value &&
          !downloadsOpen.value && !suggestOpen.value && activeTab.value?.loading) {
        void navStop();
      }
      paletteOpen.value = false;
      menuOpen.value = false;
      tabMenu.value = null;
      downloadsOpen.value = false;
      break;
  }
}

const loadError = computed(() => activeTab.value?.loadError);

export function App() {
  useEffect(() => { if (isDesktop) void showImport(true); }, []);
  useEffect(() => {
    applyTheme(theme.value);

    let disposed = false;
    let dispose: (() => void) | undefined;

    void (async () => {
      try {
        dispose = await onSnapshot(applySnapshot);
        if (disposed) {
          dispose();
          return;
        }

        const initial = await ipc.snapshot();
        if (disposed) return;
        const snapshot = initial.tabs.length > 0 ? initial : await ipc.tabNew();
        if (!disposed) applySnapshot(snapshot);
      } catch (error) {
        console.error("Не удалось инициализировать состояние браузера", error);
      }
    })();

    return () => {
      disposed = true;
      dispose?.();
    };
  }, []);

  // Проверяем обновления после старта и затем раз в несколько часов.
  useEffect(() => startUpdateChecks(), []);

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      // Горячие клавиши привязаны к физическим кнопкам, как в Chrome:
      // event.key меняется с раскладкой, а event.code — нет.
      const code = event.code;
      const key = event.key.toLowerCase();
      const pressed = (physical: string, letter: string) =>
        code === physical || key === letter;
      if (event.isComposing || event.getModifierState("AltGraph")) return;
      const mod = !event.altKey && (event.ctrlKey || event.metaKey);

      let action: ShortcutAction | undefined;
      if (mod && key === "tab") action = event.shiftKey ? "previous-tab" : "next-tab";
      else if (mod && !event.shiftKey && /^Digit[1-9]$/.test(code)) action = `tab-${Number(code.slice(-1))}`;
      else if (mod && (key === "+" || key === "=")) action = "zoom-in";
      else if (mod && key === "-") action = "zoom-out";
      else if (mod && key === "0") action = "zoom-reset";
      else if (mod && pressed("KeyK", "k")) action = "palette";
      else if (mod && event.shiftKey && pressed("KeyT", "t")) action = "reopen-tab";
      else if (mod && event.shiftKey && pressed("KeyN", "n")) action = "new-private-tab";
      else if (mod && pressed("KeyT", "t")) action = "new-tab";
      else if (mod && pressed("KeyW", "w")) action = "close-tab";
      else if (mod && pressed("KeyL", "l")) action = "omnibox";
      else if (mod && pressed("KeyR", "r")) action = "reload";
      else if (mod && pressed("KeyD", "d")) action = "bookmark";
      else if (mod && pressed("KeyH", "h")) action = "history";
      else if (mod && pressed("KeyJ", "j")) action = "downloads";
      else if (event.altKey && event.key === "ArrowLeft") action = "back";
      else if (event.altKey && event.key === "ArrowRight") action = "forward";
      else if ((code === "Slash" || key === "/") && !isTyping(event.target))
        action = "omnibox";
      else if (event.key === "Escape" && !event.defaultPrevented) {
        runShortcut("escape");
        return;
      }

      if (action) {
        event.preventDefault();
        if (!event.repeat || action.startsWith("zoom-")) runShortcut(action);
      }
    };

    // Page webviews handle side buttons natively. The shell has its own history,
    // so route clicks over browser controls to the active tab instead.
    const onAuxClick = (event: MouseEvent) => {
      if (event.defaultPrevented || (event.button !== 3 && event.button !== 4)) return;
      event.preventDefault();
      if (whatsNewOpen.value || sources.value) return;
      if (event.button === 3) void navBack();
      else void navForward();
    };
    window.addEventListener("auxclick", onAuxClick, true);
    window.addEventListener("keydown", onKeyDown);

    let disposed = false;
    let unlisten: (() => void) | undefined;
    if (isDesktop) {
      void listen<string>(HOTKEY_EVENT, (event) => {
        runShortcut(event.payload as ShortcutAction, true);
      }, { target: "chrome" }).then((remove) => {
        if (disposed) remove();
        else unlisten = remove;
      });
    }

    return () => {
      disposed = true;
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("auxclick", onAuxClick, true);
      unlisten?.();
    };
  }, []);

  const overlayOpen =
    passwordDialog.value ||
    whatsNewOpen.value ||
    !!sources.value ||
    shieldOpen.value ||
    historyClearOpen.value ||
    paletteOpen.value ||
    menuOpen.value ||
    tabMenu.value !== null ||
    downloadsOpen.value ||
    suggestOpen.value || updateNoticeOpen.value;
  const activeDownloads = activeDownloadCount.value;

  useEffect(() => {
    void ipc.uiOverlay(overlayOpen).catch((error) => {
      console.error("Не удалось переключить overlay хрома", error);
    });
  }, [overlayOpen]);

  const page = activeUrl.value;
  const toolTarget = page && !page.startsWith("altro://") && !loadError.value
    ? activeTabId.value : null;
  useEffect(() => {
    if (findTab.peek() !== toolTarget) findTab.value = null;
    if (inspectorTab.peek() !== toolTarget) inspectorTab.value = null;
  }, [toolTarget]);
  let content;
  if (loadError.value) {
    content = <main class="internal-page"><div class="internal-inner" role="alert">
      <h1>Страница не открыта</h1><p>{loadError.value}</p>
      <button class="secondary-btn" onClick={() => void navReload()}>Повторить</button>
    </div></main>;
  } else if (!page || page === "altro://newtab") {
    content = <NewTab />;
  } else if (page === "altro://history") {
    content = <Suspense fallback={null}><HistoryPage /></Suspense>;
  } else if (page === "altro://downloads") {
    content = <Suspense fallback={null}><DownloadsPage /></Suspense>;
  } else if (page === "altro://settings") {
    content = <Suspense fallback={null}><SettingsPage /></Suspense>;
  } else {
    content = <div class="page-space" aria-hidden="true" />;
  }

  return (
    <div class="app">
      <header class="chrome">
        <div
          class="tabbar"
          onDblClick={(event) => {
            const target = event.target as HTMLElement;
            if (target.closest(".tab, button, input")) return;
            toggleMaximizeWindow();
          }}
        >
          <div class="tabbar-drag tabbar-drag-start" data-tauri-drag-region="" />
          <TabStrip />
          <div class="tabbar-drag" data-tauri-drag-region="" />
          <WindowControls />
        </div>
        <div class="toolbar">
          <NavBar />
          <Omnibox />
          {isDesktop && <PasswordPrompt />}
          {toolTarget && findTab.value === toolTarget && <FindBar key={toolTarget} id={toolTarget} url={page} />}
          <div class="chrome-actions">
            <ShieldButton />
            <button
              class={`icon-btn bookmark-btn${activeBookmarked.value ? " is-on" : ""}`}
              type="button"
              title={activeBookmarked.value ? "Убрать закладку · Ctrl+D" : "Добавить закладку · Ctrl+D"}
              aria-label="Закладка"
              aria-pressed={activeBookmarked.value}
              disabled={!page || page === "altro://newtab"}
              onClick={() => void toggleBookmark()}
            >
              <Icon name="star" size={15} class={activeBookmarked.value ? "star-filled" : undefined} />
            </button>
            <button
              class={`icon-btn download-btn${downloadsOpen.value ? " is-on" : ""}`}
              type="button"
              title={activeDownloads > 0 ? `Загрузки · ${activeDownloads} активных` : "Загрузки · Ctrl+J"}
              aria-label="Загрузки"
              onClick={() => {
                menuOpen.value = false;
                paletteOpen.value = false;
                tabMenu.value = null;
                downloadsOpen.value = !downloadsOpen.value;
              }}
            >
              <Icon name="download" size={15} />
              {activeDownloads > 0 && <span class="download-badge">{activeDownloads}</span>}
            </button>
            <button
              class="icon-btn"
              type="button"
              title="Команды · Ctrl+K"
              aria-label="Открыть командную палитру"
              onClick={() => {
                menuOpen.value = false;
                tabMenu.value = null;
                paletteOpen.value = true;
              }}
            >
              <Icon name="command" size={15} />
            </button>
            <button
              class={`icon-btn${menuOpen.value ? " is-on" : ""}`}
              type="button"
              title="Ещё"
              aria-label="Меню"
              onClick={() => {
                paletteOpen.value = false;
                tabMenu.value = null;
                downloadsOpen.value = false;
                menuOpen.value = !menuOpen.value;
              }}
            >
              <Icon name="more" size={16} />
            </button>
          </div>
        </div>
      </header>

      {content}
      {toolTarget && inspectorTab.value === toolTarget &&
        <Suspense fallback={null}><Inspector key={toolTarget} id={toolTarget} onClose={() => runShortcut("inspector")} /></Suspense>}
      <CommandPalette />
      <BrowserMenu />
      <TabContextMenu />
      <DownloadsBubble />
      {shieldOpen.value && <ShieldMenu />}
      {whatsNewOpen.value
        ? !sources.value && <WhatsNew />
        : <UpdateNotice />}
      {sources.value && <Welcome profiles={sources.value} />}
      {historyClearOpen.value && (
        <ConfirmDialog
          title="Очистить всю историю?"
          message="Все записи о посещённых страницах будут удалены. Закладки и открытые вкладки сохранятся."
          confirmLabel="Очистить"
          onCancel={() => (historyClearOpen.value = false)}
          onConfirm={() => void confirmHistoryClear()}
        />
      )}
    </div>
  );
}
