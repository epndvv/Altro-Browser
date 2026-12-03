import { useEffect, useRef, useState } from "preact/hooks";
import appIcon from "../../../app-icon-128.png";
import {
  bookmarks,
  copyText,
  history,
  navigate,
  openInNewTab,
  removeBookmark,
  saveBookmark,
} from "../../store/app";
import type { Bookmark } from "../../ipc/bridge";
import { hostOf } from "../../utils/downloads";
import { Icon, type IconName } from "../ui/Icon";

interface BookmarkDraft {
  id: string | null;
  title: string;
  url: string;
}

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
  const [selected, setSelected] = useState(-1);
  const [draft, setDraft] = useState<BookmarkDraft | null>(null);
  const [errors, setErrors] = useState<BookmarkErrors>({});
  const [saving, setSaving] = useState(false);
  const [dialogSeq, setDialogSeq] = useState(0);
  const [menu, setMenu] = useState<BookmarkMenuState | null>(null);
  const titleRef = useRef<HTMLInputElement>(null);
  const saved = bookmarks.value;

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

  const query = value.trim().toLowerCase();
  const suggestions = query
    ? [...bookmarks.value, ...history.value]
        .filter(
          (item, index, all) =>
            all.findIndex((other) => other.url === item.url) === index &&
            (item.title.toLowerCase().includes(query) || item.url.toLowerCase().includes(query)),
        )
        .slice(0, 5)
    : [];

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
    const item = saved.find((entry) => entry.id === menu?.id);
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
            <span>LUPIN</span>
          </div>

          <form
            class="newtab-search"
            onSubmit={(event) => {
              event.preventDefault();
              const target =
                selected >= 0 && suggestions[selected] ? suggestions[selected].url : value.trim();
              if (!target) return;
              setValue("");
              setSelected(-1);
              void navigate(target);
            }}
          >
            <div class="newtab-search-row">
              <Icon name="search" size={18} />
              <input
                class="newtab-search-input"
                type="text"
                placeholder="Введите адрес или запрос"
                value={value}
                autocomplete="off"
                spellcheck={false}
                aria-label="Поиск на новой вкладке"
                onInput={(event) => {
                  setValue((event.target as HTMLInputElement).value);
                  setSelected(-1);
                }}
                onKeyDown={(event) => {
                  if (event.key === "ArrowDown" && suggestions.length > 0) {
                    event.preventDefault();
                    setSelected((index) => Math.min(index + 1, suggestions.length - 1));
                  } else if (event.key === "ArrowUp" && selected >= 0) {
                    event.preventDefault();
                    setSelected((index) => Math.max(index - 1, -1));
                  } else if (event.key === "Escape") {
                    setSelected(-1);
                  }
                }}
              />
              <kbd>/</kbd>
            </div>

            {suggestions.length > 0 && (
              <div class="newtab-suggestions">
                {suggestions.map((item, index) => (
                  <button
                    key={item.id}
                    type="button"
                    class={`newtab-suggestion${index === selected ? " is-selected" : ""}`}
                    onMouseEnter={() => setSelected(index)}
                    onClick={() => {
                      setValue("");
                      setSelected(-1);
                      void navigate(item.url);
                    }}
                  >
                    <Icon name="search" size={13} />
                    <span>{item.title || hostOf(item.url)}</span>
                    <small>{hostOf(item.url)}</small>
                  </button>
                ))}
              </div>
            )}
          </form>

          <section class="newtab-bookmarks" aria-label="Закладки">
            <h2 class="newtab-bookmarks-title">Закладки</h2>
            <div class="bookmark-grid">
              {saved.map((item) => (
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
                      {item.favicon ? (
                        <img src={item.favicon} alt="" draggable={false} />
                      ) : (
                        initialOf(item)
                      )}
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
              <button
                class="bookmark-tile bookmark-tile-add"
                type="button"
                onClick={() => openDialog()}
              >
                <span class="bookmark-tile-add-label">+ Добавить</span>
              </button>
            </div>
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
        <div class="bookmark-dialog-backdrop" onClick={() => setDraft(null)}>
          <div
            class="bookmark-dialog"
            role="dialog"
            aria-modal="true"
            aria-label={draft.id ? "Изменить закладку" : "Добавить закладку"}
            onClick={(event) => event.stopPropagation()}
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
