import {
  addPrivateTab,
  addTab,
  clearHistory,
  menuOpen,
  navReload,
  openInNewTab,
  theme,
  toggleTheme,
} from "../../store/app";
import { Icon, type IconName } from "../ui/Icon";

interface MenuItem {
  id: string;
  label: string;
  hint?: string;
  icon: IconName;
  run: () => void;
}

export function BrowserMenu() {
  if (!menuOpen.value) return null;

  const items: MenuItem[] = [
    { id: "new", label: "Новая вкладка", hint: "Ctrl+T", icon: "plus", run: () => void addTab() },
    {
      id: "private",
      label: "Приватная вкладка",
      hint: "Ctrl+Shift+N",
      icon: "moon",
      run: () => void addPrivateTab(),
    },
    {
      id: "history",
      label: "История",
      hint: "Ctrl+H",
      icon: "search",
      run: () => void openInNewTab("altro://history"),
    },
    {
      id: "downloads",
      label: "Загрузки",
      hint: "Ctrl+J",
      icon: "download",
      run: () => void openInNewTab("altro://downloads"),
    },
    {
      id: "settings",
      label: "Настройки",
      icon: "command",
      run: () => void openInNewTab("altro://settings"),
    },
    { id: "reload", label: "Обновить", hint: "Ctrl+R", icon: "reload", run: () => void navReload() },
    {
      id: "theme",
      label: theme.value === "dark" ? "Светлая тема" : "Тёмная тема",
      icon: theme.value === "dark" ? "sun" : "moon",
      run: toggleTheme,
    },
    {
      id: "clear",
      label: "Очистить историю",
      icon: "trash",
      run: () => void clearHistory(),
    },
  ];

  const run = (item: MenuItem) => {
    menuOpen.value = false;
    item.run();
  };

  return (
    <div class="menu-backdrop" onClick={() => (menuOpen.value = false)}>
      <div class="browser-menu" role="menu" onClick={(event) => event.stopPropagation()}>
        {items.map((item) => (
          <div key={item.id}>
            {(item.id === "reload" || item.id === "clear") && <div class="menu-separator" />}
            <button class="menu-item" type="button" role="menuitem" onClick={() => run(item)}>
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
