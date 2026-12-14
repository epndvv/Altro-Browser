import { Icon, type IconName } from "../ui/Icon";
import {
  addTab,
  bookmarks,
  closeOtherTabs,
  closeTab,
  closeTabsToRight,
  closedTabs,
  openInNewTab,
  navReload,
  navStop,
  reopenClosedTab,
  togglePin,
  tabMenu,
  tabs,
  toggleBookmark,
} from "../../store/app";
import { copyText } from "../../utils/dom";

interface MenuItem {
  id: string;
  label: string;
  hint?: string;
  icon: IconName;
  disabled?: boolean;
  run: () => void;
}

/** Контекстное меню вкладки: пункты применяются к вкладке под курсором. */
export function TabContextMenu() {
  const state = tabMenu.value;
  if (!state) return null;

  const index = tabs.value.findIndex((item) => item.id === state.tabId);
  const tab = tabs.value[index];
  if (!tab) return null;

  const internal = tab.url.startsWith("altro://");
  const bookmarked = bookmarks.value.some((item) => item.url === tab.url);

  const items: MenuItem[] = [
    { id: "new", label: "Новая вкладка", hint: "Ctrl+T", icon: "plus", run: () => void addTab() },
    {
      id: "reload",
        label: tab.loading ? "Остановить загрузку" : "Обновить",
        hint: tab.loading ? "Esc" : "Ctrl+R",
        icon: tab.loading ? "close" : "reload",
      disabled: internal,
        run: () => void (tab.loading ? navStop(tab.id) : navReload(tab.id)),
    },
    {
      id: "duplicate",
      label: "Дублировать",
      icon: "copy",
      run: () => void openInNewTab(tab.url, tab.private),
    },
    {
      id: "pin",
      label: tab.pinned ? "Открепить вкладку" : "Закрепить вкладку",
      icon: "pin",
      run: () => void togglePin(tab.id),
    },
    {
      id: "copy",
      label: "Копировать адрес",
      icon: "link",
      disabled: internal,
      run: () => void copyText(tab.url),
    },
    {
      id: "bookmark",
      label: bookmarked ? "Убрать закладку" : "Добавить закладку",
      icon: "star",
      disabled: internal,
      run: () => void toggleBookmark(tab.id),
    },
    {
      id: "close",
      label: "Закрыть",
      hint: "Ctrl+W",
      icon: "close",
      run: () => void closeTab(tab.id, true),
    },
    {
      id: "close-others",
      label: "Закрыть другие",
      icon: "close",
      disabled: tabs.value.length < 2,
      run: () => void closeOtherTabs(tab.id),
    },
    {
      id: "close-right",
      label: "Закрыть вкладки справа",
      icon: "close",
      disabled: index === tabs.value.length - 1,
      run: () => void closeTabsToRight(tab.id),
    },
    {
      id: "reopen",
      label: "Открыть закрытую вкладку",
      hint: "Ctrl+Shift+T",
      icon: "restore",
      disabled: closedTabs.value.length === 0,
      run: () => void reopenClosedTab(),
    },
  ];

  const run = (item: MenuItem) => {
    if (item.disabled) return;
    tabMenu.value = null;
    item.run();
  };

  const app = document.querySelector(".app")?.getBoundingClientRect();
  const width = app?.width ?? window.innerWidth;
  const height = app?.height ?? window.innerHeight;
  const left = Math.max(8, Math.min(state.x, width - 228));
  const top = Math.max(8, Math.min(state.y, height - 360));

  return (
    <div class="menu-backdrop" onClick={() => (tabMenu.value = null)}>
      <div
        class="browser-menu tab-menu"
        role="menu"
        aria-label={`Меню вкладки «${tab.title}»`}
        style={{ left: `${left}px`, top: `${top}px` }}
        onClick={(event) => event.stopPropagation()}
      >
        {items.map((item) => (
          <div key={item.id}>
            {(item.id === "close" || item.id === "reopen") && <div class="menu-separator" />}
            <button
              class="menu-item"
              type="button"
              role="menuitem"
              disabled={item.disabled}
              onClick={() => run(item)}
            >
              <Icon name={item.icon} size={14} />
              <span>{item.label}</span>
              {item.hint && <small>{item.hint}</small>}
            </button>
          </div>
        ))}
      </div>
    </div>
  );
}
