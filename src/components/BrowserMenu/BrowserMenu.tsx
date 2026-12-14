import {
  activeTab,
  addTab,
  clearHistory,
  favicons,
  history,
  menuOpen,
  navReload,
  navStop,
  openInNewTab,
  theme,
  toggleTheme,
} from "../../store/app";
import { faviconKeyOf, hostOf } from "../../utils/downloads";
import { Favicon } from "../ui/Favicon";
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
  const loading = activeTab.value?.loading;
  const seen = new Set<string>();
  const recent: typeof history.value = [];
  for (let i = history.value.length - 1; i >= 0 && recent.length < 5; i--) {
    const visit = history.value[i];
    if (seen.has(visit.url)) continue;
    seen.add(visit.url);
    recent.push(visit);
  }

  const items: MenuItem[] = [
    { id: "new", label: "Новая вкладка", hint: "Ctrl+T", icon: "plus", run: () => void addTab() },
    {
      id: "private",
      label: "Приватная вкладка",
      hint: "Ctrl+Shift+N",
      icon: "moon",
      run: () => void addTab(true),
    },
    {
      id: "history",
      label: "История",
      hint: "Ctrl+H",
      icon: "history",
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
    { id: "reload", label: loading ? "Остановить загрузку" : "Обновить",
      hint: loading ? "Esc" : "Ctrl+R", icon: loading ? "close" : "reload",
      run: () => void (loading ? navStop() : navReload()) },
    {
      id: "theme",
      label: theme.value === "dark" ? "Светлая тема" : "Тёмная тема",
      icon: theme.value === "dark" ? "sun" : "moon",
      run: toggleTheme,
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
          <div key={item.id} class={item.id === "history" ? "history-menu" : undefined}>
            {(item.id === "reload" || item.id === "history") && <div class="menu-separator" />}
            <button class="menu-item" type="button" role="menuitem" onClick={() => run(item)}>
              <Icon name={item.icon} size={14} />
              <span>{item.label}</span>
              {item.hint && <small>{item.hint}</small>}
              {item.id === "history" && recent.length > 0 && <Icon name="chevronLeft" size={12} />}
            </button>
            {item.id === "history" && recent.length > 0 && (
              <div class="history-flyout">
                <div class="browser-menu recent-pages" role="menu" aria-label="Недавние страницы">
                  <div class="recent-pages-heading">Недавние страницы</div>
                  {recent.map((visit) => (
                    <button class="menu-item" role="menuitem" key={visit.id} type="button"
                      title={visit.url} onClick={() => {
                        menuOpen.value = false;
                        void openInNewTab(visit.url);
                      }}>
                      <Favicon src={favicons.value[faviconKeyOf(visit.url)]} fallback={<Icon name="history" size={16} />} />
                      <span dir="auto">{visit.title || hostOf(visit.url)}</span>
                    </button>
                  ))}
                  <div class="menu-separator" />
                  <button class="menu-item" type="button" role="menuitem" onClick={() => run(item)}>
                    <Icon name="history" size={14} /> <span>Вся история</span><small>Ctrl+H</small>
                  </button>
                  <button class="menu-item" type="button" role="menuitem" onClick={() => {
                    menuOpen.value = false;
                    clearHistory();
                  }}>
                    <Icon name="trash" size={14} /> <span>Очистить историю</span>
                  </button>
                </div>
              </div>
            )}
          </div>
        ))}
      </div>
    </div>
  );
}
