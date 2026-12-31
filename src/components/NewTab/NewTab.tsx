import { useEffect, useMemo, useRef, useState } from "preact/hooks";
import appIcon from "../../../app-icon-128.png";
import {
  bookmarks,
  navigate,
  openInNewTab,
  removeBookmark,
  saveBookmark,
} from "../../store/app";
import type { Bookmark, BookmarkInput } from "../../ipc/bridge";
import { copyText } from "../../utils/dom";
import { hostOf } from "../../utils/downloads";
import { SuggestionList } from "../SearchSuggest/SuggestionList";
import { useSearchSuggest } from "../SearchSuggest/useSearchSuggest";
import { Icon, type IconName } from "../ui/Icon";
import { Favicon } from "../ui/Favicon";

interface BookmarkErrors {
  title?: string;
  url?: string;
}

interface BookmarkMenuState {
  id: string;
  x: number;
  y: number;
}

function initialOf(item: Bookmark): string {
  const source = item.title.trim() || hostOf(item.url);
  return source.charAt(0).toUpperCase() || "?";
}

export function NewTab() {
  const [value, setValue] = useState("");
  const [draft, setDraft] = useState<BookmarkInput | null>(null);
  const [errors, setErrors] = useState<BookmarkErrors>({});
  const [saving, setSaving] = useState(false);
  const [dialogSeq, setDialogSeq] = useState(0);
  const [menu, setMenu] = useState<BookmarkMenuState | null>(null);
  const titleRef = useRef<HTMLInputElement>(null);
  const pressedBackdrop = useRef(false);
  const searchRef = useRef<HTMLInputElement>(null);
  const saved = bookmarks.value;
  const [folder, setFolder] = useState<string[]>([]);
  const [limit, setLimit] = useState(120);
  const { folders, links } = useMemo(() => {
    const children = new Set<string>();
    const links: Bookmark[] = [];
    for (const item of saved) {
      const path = item.folder ?? [];
      if (!folder.every((name, i) => path[i] === name)) continue;
      if (path.length > folder.length) children.add(path[folder.length]);
      else links.push(item);
    }
    return { folders: [...children], links };
  }, [saved, folder]);

  function browse(path: string[]) {
    setFolder(path);
    setLimit(120);
  }

  const search = useSearchSuggest({
    value,
    onValueChange: setValue,
    onSubmit: (target) => {
      setValue("");
      void navigate(target);
    },
    inputRef: searchRef,
  });

  // Открытие диалога — отдельное событие: набор текста не должен сбрасывать фокус.
  useEffect(() => {
    if (!draft) return;
    requestAnimationFrame(() => titleRef.current?.focus());
  }, [dialogSeq]);

  useEffect(() => {
    if (!menu) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") setMenu(null);
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [menu]);

  const openDialog = (item?: Bookmark) => {
    setMenu(null);
    setErrors({});
    setSaving(false);
    setDraft(
      item
        ? { id: item.id, title: item.title, url: item.url }
        : { id: null, title: "", url: "" },
    );
    setDialogSeq((current) => current + 1);
  };

  const submit = async () => {
    if (!draft || saving) return;
    const url = draft.url.trim();
    if (!url) {
      setErrors({ url: "Введите адрес" });
      return;
    }
    setSaving(true);
    setErrors({});
    try {
      await saveBookmark({ id: draft.id, title: draft.title, url });
      setDraft(null);
    } catch (error) {
      const message = error instanceof Error ? error.message : String(error);
      const field = /назван|заголов|title/i.test(message) ? "title" : "url";
      setErrors(field === "title" ? { title: message } : { url: message });
    } finally {
      setSaving(false);
    }
  };

  const menuActions: { label: string; icon: IconName; run: () => void }[] = (() => {
    if (!menu) return [];
    const item = saved.find((entry) => entry.id === menu.id);
    if (!item) return [];
    return [
      { label: "Открыть", icon: "enter", run: () => void navigate(item.url) },
      { label: "Открыть в новой вкладке", icon: "plus", run: () => void openInNewTab(item.url) },
      { label: "Изменить", icon: "star", run: () => openDialog(item) },
      { label: "Копировать адрес", icon: "link", run: () => void copyText(item.url) },
      { label: "Удалить", icon: "trash", run: () => void removeBookmark(item.id) },
    ];
  })();

  return (
    <>
      <main class="newtab">
        <div class="newtab-inner">
          <div class="brand">
            <img class="brand-icon" src={appIcon} alt="" draggable={false} />
            <span>ALTRO</span>
          </div>

          <p class="newtab-tagline">Браузер, который не мешает.</p>

          <form
            class="newtab-search"
            onSubmit={(event) => {
              event.preventDefault();
              search.submit();
            }}
          >
            <div class="newtab-search-row">
              <Icon name="search" size={18} />
              <input
                ref={searchRef}
                class="newtab-search-input"
                type="text"
                placeholder="Введите адрес или запрос"
                value={value + search.suffix}
                autocomplete="off"
                spellcheck={false}
                aria-label="Поиск на новой вкладке"
                role="combobox"
                aria-autocomplete="list"
                aria-expanded={search.open}
                onInput={(event) => search.change((event.target as HTMLInputElement).value)}
                onFocus={search.focus}
                onBlur={search.blur}
                onKeyDown={search.keyDown}
              />
              <kbd>/</kbd>
            </div>

            {search.open && (
              <SuggestionList
                suggestions={search.suggestions}
                selected={search.selected}
                variant="newtab"
                onHover={search.select}
                onPick={search.pick}
              />
            )}
          </form>

          <section class="newtab-bookmarks" aria-label="Закладки">
            {folder.length ? (
              <nav class="bookmark-path" aria-label="Папка закладок">
                <button type="button" onClick={() => browse([])}>Закладки</button>
                {folder.map((name, i) => (
                  <button type="button" key={i} title={name} onClick={() => browse(folder.slice(0, i + 1))}>
                    › {name}
                  </button>
                ))}
              </nav>
            ) : <h2 class="newtab-bookmarks-title">Закладки</h2>}
            <div class="bookmark-grid">
              {folders.map(name => (
                <div class="bookmark-tile" key={`folder-${name}`}>
                  <button type="button" class="bookmark-tile-open" title={name}
                    onClick={() => browse([...folder, name])}>
                    <span class="bookmark-tile-mark"><Icon name="folder" size={22} /></span>
                    <span class="bookmark-tile-title">{name}</span>
                  </button>
                </div>
              ))}
              {links.slice(0, limit).map((item) => (
                <div
                  key={item.id}
                  class="bookmark-tile"
                  onContextMenu={(event) => {
                    event.preventDefault();
                    setMenu({ id: item.id, x: event.clientX, y: event.clientY });
                  }}
                >
                  <button
                    class="bookmark-tile-open"
                    type="button"
                    title={item.url}
                    onClick={() => void navigate(item.url)}
                  >
                    <span class="bookmark-tile-mark" aria-hidden="true">
                      <Favicon src={item.favicon} fallback={initialOf(item)} />
                    </span>
                    <span class="bookmark-tile-title">{item.title || hostOf(item.url)}</span>
                  </button>
                  <button
                    class="bookmark-tile-more"
                    type="button"
                    aria-label={`Действия с закладкой «${item.title || hostOf(item.url)}»`}
                    onClick={(event) => {
                      const rect = (event.currentTarget as HTMLElement).getBoundingClientRect();
                      setMenu({ id: item.id, x: rect.right - 8, y: rect.bottom + 2 });
                    }}
                  >
                    <Icon name="more" size={14} />
                  </button>
                </div>
              ))}
              {folder.length === 0 && <button
                class="bookmark-tile bookmark-tile-add"
                type="button"
                onClick={() => openDialog()}
              >
                <span class="bookmark-tile-add-label">+ Добавить</span>
              </button>}
            </div>
            {links.length > limit && <button class="secondary-btn" type="button"
              onClick={() => setLimit(limit + 120)}>Показать ещё · {links.length - limit}</button>}
          </section>
        </div>
      </main>

      {menu && menuActions.length > 0 && (
        <div class="bookmark-menu-backdrop" onClick={() => setMenu(null)}>
          <div
            class="bookmark-menu"
            role="menu"
            aria-label="Действия с закладкой"
            style={{
              left: `${Math.max(8, Math.min(menu.x, window.innerWidth - 216))}px`,
              top: `${Math.max(8, Math.min(menu.y, window.innerHeight - 220))}px`,
            }}
            onClick={(event) => event.stopPropagation()}
          >
            {menuActions.map((action) => (
              <button
                key={action.label}
                class="bookmark-menu-item"
                type="button"
                role="menuitem"
                onClick={() => {
                  setMenu(null);
                  action.run();
                }}
              >
                <Icon name={action.icon} size={14} />
                <span>{action.label}</span>
              </button>
            ))}
          </div>
        </div>
      )}

      {draft && (
        <div
          class="bookmark-dialog-backdrop"
          onPointerDown={(event) => {
            // Выделение текста может закончиться кликом на фоне.
            pressedBackdrop.current = event.target === event.currentTarget;
          }}
          onClick={(event) => {
            if (pressedBackdrop.current && event.target === event.currentTarget) setDraft(null);
          }}
        >
          <div
            class="bookmark-dialog"
            role="dialog"
            aria-modal="true"
            aria-label={draft.id ? "Изменить закладку" : "Добавить закладку"}
            onKeyDown={(event) => {
              // Ни одно нажатие из формы не должно дойти до глобальных хоткеев хрома.
              event.stopPropagation();
              if (event.key === "Enter") {
                // На кнопке Enter должен нажимать именно её (в том числе «Отмена»).
                if ((event.target as HTMLElement).tagName === "BUTTON") return;
                event.preventDefault();
                void submit();
              } else if (event.key === "Escape") {
                event.preventDefault();
                setDraft(null);
              }
            }}
          >
            <h2 class="bookmark-dialog-title">
              {draft.id ? "Изменить закладку" : "Новая закладка"}
            </h2>
            <label class="bookmark-field">
              <span>Название</span>
              <input
                ref={titleRef}
                class="bookmark-field-input"
                type="text"
                value={draft.title}
                placeholder="Необязательно"
                autocomplete="off"
                onInput={(event) => {
                  const title = (event.target as HTMLInputElement).value;
                  setDraft((current) => (current ? { ...current, title } : current));
                  setErrors((current) => ({ ...current, title: undefined }));
                }}
              />
              {errors.title && (
                <small class="bookmark-field-error" role="alert">{errors.title}</small>
              )}
            </label>
            <label class="bookmark-field">
              <span>Адрес (URL)</span>
              <input
                class="bookmark-field-input"
                type="text"
                value={draft.url}
                placeholder="https://example.com"
                autocomplete="off"
                spellcheck={false}
                onInput={(event) => {
                  const url = (event.target as HTMLInputElement).value;
                  setDraft((current) => (current ? { ...current, url } : current));
                  setErrors((current) => ({ ...current, url: undefined }));
                }}
              />
              {errors.url && (
                <small class="bookmark-field-error" role="alert">{errors.url}</small>
              )}
            </label>
            <div class="bookmark-dialog-actions">
              <button
                class="bookmark-dialog-btn is-primary"
                type="button"
                disabled={saving}
                onClick={() => void submit()}
              >
                Сохранить
              </button>
              <button
                class="bookmark-dialog-btn"
                type="button"
                onClick={() => setDraft(null)}
              >
                Отмена
              </button>
            </div>
          </div>
        </div>
      )}
    </>
  );
}
