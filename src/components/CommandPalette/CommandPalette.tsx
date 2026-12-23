import { useEffect, useRef, useState } from "preact/hooks";
import { ipc } from "../../ipc/bridge";
import {
  activeBookmarked,
  activeTabId,
  addTab,
  bookmarks,
  clearHistory,
  closeTab,
  creatingBlank,
  history,
  navigate,
  navReload,
  openInNewTab,
  paletteOpen,
  selectTab,
  tabs,
  theme,
  toggleBookmark,
  toggleTheme,
} from "../../store/app";
import { focusOmnibox } from "../../utils/dom";
import { Icon, type IconName } from "../ui/Icon";

interface Command {
  id: string;
  label: string;
  hint: string;
  icon: IconName;
  run: () => void;
}

export function CommandPalette() {
  const [query, setQuery] = useState("");
  const [selected, setSelected] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (!paletteOpen.value) return;
    setQuery("");
    setSelected(0);
    requestAnimationFrame(() => inputRef.current?.focus());
  }, [paletteOpen.value]);

  const wasOpen = useRef(false);
  useEffect(() => {
    if (wasOpen.current && !paletteOpen.value && !creatingBlank.value && document.activeElement?.id !== "omnibox") void ipc.uiFocusTab();
    wasOpen.current = paletteOpen.value;
  }, [paletteOpen.value]);

  if (!paletteOpen.value) return null;

  const commands: Command[] = [
    { id: "new", label: "Новая вкладка", hint: "Ctrl+T", icon: "plus", run: () => void addTab() },
    {
      id: "private",
      label: "Приватная вкладка",
      hint: "Ctrl+Shift+N",
      icon: "moon",
      run: () => void addTab(true),
    },
    {
      id: "close",
      label: "Закрыть вкладку",
      hint: "Ctrl+W",
      icon: "close",
      run: () => {
        const id = activeTabId.value;
        if (id) void closeTab(id);
      },
    },
    {
      id: "history-page",
      label: "Открыть историю",
      hint: "Ctrl+H",
      icon: "history",
      run: () => void openInNewTab("altro://history"),
    },
    {
      id: "downloads-page",
      label: "Открыть загрузки",
      hint: "Ctrl+J",
      icon: "download",
      run: () => void openInNewTab("altro://downloads"),
    },
    {
      id: "settings-page",
      label: "Открыть настройки",
      hint: "страница",
      icon: "command",
      run: () => void openInNewTab("altro://settings"),
    },
    { id: "focus", label: "Перейти к адресной строке", hint: "Ctrl+L", icon: "search", run: focusOmnibox },
    { id: "reload", label: "Обновить страницу", hint: "Ctrl+R", icon: "reload", run: () => void navReload() },
    {
      id: "bookmark",
      label: activeBookmarked.value ? "Убрать закладку" : "Добавить закладку",
      hint: "Ctrl+D",
      icon: "star",
      run: () => void toggleBookmark(),
    },
    {
      id: "history-clear",
      label: "Очистить историю",
      hint: "история",
      icon: "trash",
      run: () => void clearHistory(),
    },
    {
      id: "theme",
      label: `Переключить на ${theme.value === "dark" ? "светлую" : "тёмную"} тему`,
      hint: "тема",
      icon: theme.value === "dark" ? "sun" : "moon",
      run: toggleTheme,
    },
  ];

  for (const tab of tabs.value.slice(0, 6)) {
    commands.push({
      id: `tab-${tab.id}`,
      label: tab.title,
      hint: "вкладка",
      icon: "command",
      run: () => void selectTab(tab.id),
    });
  }

  const needle = query.trim().toLowerCase();
  if (needle) {
    const matches = (item: { title: string; url: string }) =>
      item.title.toLowerCase().includes(needle) || item.url.toLowerCase().includes(needle);

    const saved = bookmarks.value;
    for (let i = 0, found = 0; i < saved.length && found < 5; i++) {
      const item = saved[i];
      if (!matches(item)) continue;
      found++;
      commands.push({
        id: `bookmark-${item.id}`,
        label: item.title || item.url,
        hint: "закладка",
        icon: "home",
        run: () => void navigate(item.url),
      });
    }
    const visits = history.value;
    for (let i = visits.length - 1, found = 0; i >= 0 && found < 5; i--) {
      const item = visits[i];
      if (!matches(item)) continue;
      found++;
      commands.push({
        id: `history-${item.id}`,
        label: item.title || item.url,
        hint: "история",
        icon: "history",
        run: () => void navigate(item.url),
      });
    }
  }

  const results = commands.filter((command) =>
    command.label.toLowerCase().includes(needle) || command.hint.includes(needle),
  );

  const runCommand = (command: Command | undefined) => {
    if (!command) return;
    paletteOpen.value = false;
    command.run();
  };

  return (
    <div class="palette-backdrop" onClick={() => (paletteOpen.value = false)}>
      <div
        class="palette"
        role="dialog"
        aria-modal="true"
        aria-label="Командная палитра"
        onClick={(event) => event.stopPropagation()}
      >
        <div class="palette-input-row">
          <Icon name="command" size={17} />
          <input
            ref={inputRef}
            class="palette-input"
            placeholder="Введите команду…"
            value={query}
            onInput={(event) => {
              setQuery((event.target as HTMLInputElement).value);
              setSelected(0);
            }}
            onKeyDown={(event) => {
              if (event.key === "ArrowDown") {
                event.preventDefault();
                setSelected((value) => Math.min(value + 1, results.length - 1));
              } else if (event.key === "ArrowUp") {
                event.preventDefault();
                setSelected((value) => Math.max(value - 1, 0));
              } else if (event.key === "Enter") {
                event.preventDefault();
                runCommand(results[selected]);
              } else if (event.key === "Escape") {
                event.preventDefault();
                paletteOpen.value = false;
              }
            }}
          />
          <kbd>esc</kbd>
        </div>

        <div class="palette-list">
          {results.length === 0 ? (
            <div class="palette-empty">Ничего не найдено</div>
          ) : (
            results.map((command, index) => (
              <button
                key={command.id}
                type="button"
                class={`palette-item${index === selected ? " is-selected" : ""}`}
                onMouseEnter={() => setSelected(index)}
                onClick={() => runCommand(command)}
              >
                <Icon name={command.icon} size={15} />
                <span>{command.label}</span>
                <small>{command.hint}</small>
              </button>
            ))
          )}
        </div>

        <div class="palette-footer">
          <span><kbd>↑</kbd><kbd>↓</kbd> выбрать</span>
          <span><kbd>↵</kbd> выполнить</span>
        </div>
      </div>
    </div>
  );
}
