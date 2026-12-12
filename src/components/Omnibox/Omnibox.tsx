import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { activeTab, activeTabId, navigate, suggestOpen, creatingBlank } from "../../store/app";
import { SuggestionList } from "../SearchSuggest/SuggestionList";
import { useSearchSuggest } from "../SearchSuggest/useSearchSuggest";
import { Icon } from "../ui/Icon";

function displayUrl(url: string | undefined): string {
  return !url || url === "altro://newtab" ? "" : url;
}

export function Omnibox() {
  const url = displayUrl(activeTab.value?.url);
  const [value, setValue] = useState(url);
  const inputRef = useRef<HTMLInputElement>(null);

  const search = useSearchSuggest({
    value,
    onValueChange: setValue,
    onSubmit: (target) => {
      void navigate(target);
      inputRef.current?.blur();
    },
    inputRef,
  });

  const preparing = useRef(false);
  useLayoutEffect(() => {
    const field = inputRef.current;
    if (!field) return;
    // MoveFocus and the host shortcut travel through different WebView2 queues.
    // Track only the part of this field edited since chrome regained focus.
    let returned = false;
    let untouched: { prefix: string; suffix: string } | undefined;
    const leave = () => { returned = true; untouched = undefined; };
    const beforeEdit = () => {
      if (returned && !untouched) {
        untouched = {
          prefix: field.value.slice(0, field.selectionStart ?? 0),
          suffix: field.value.slice(field.selectionEnd ?? field.value.length),
        };
      }
    };
    const begin = (event: Event) => {
      let draft = "";
      if ((event as CustomEvent).detail?.fromPage && untouched) {
        const { prefix, suffix } = untouched;
        draft = field.value.startsWith(prefix) && field.value.endsWith(suffix)
          ? field.value.slice(prefix.length, field.value.length - suffix.length) : field.value;
      }
      returned = false;
      untouched = undefined;
      preparing.current = true;
      setValue(draft);
      search.reset(true);
      field.value = draft;
      field.focus({ preventScroll: true });
      field.setSelectionRange(draft.length, draft.length);
    };
    field.addEventListener("beforeinput", beforeEdit);
    window.addEventListener("blur", leave);
    window.addEventListener("altro:blank-input", begin);
    return () => {
      window.removeEventListener("altro:blank-input", begin);
      window.removeEventListener("blur", leave);
      field.removeEventListener("beforeinput", beforeEdit);
    };
  }, []);

  useLayoutEffect(() => {
    if (preparing.current) {
      if (creatingBlank.value) return;
      preparing.current = false;
      if (activeTab.value?.url === "altro://newtab") return;
    }
    setValue(url);
    search.reset(true);
    if (activeTab.value?.url === "altro://newtab") inputRef.current?.focus({ preventScroll: true });
  }, [activeTabId.value, url, creatingBlank.value]);

  // Подсказки выходят за 84px хрома: поднимаем хром над WebView страницы.
  useEffect(() => {
    suggestOpen.value = search.open;
    return () => {
      suggestOpen.value = false;
    };
  }, [search.open]);

  return (
    <div class="omnibox-slot">
      <label class="omnibox">
        <Icon name="search" size={15} class="omnibox-icon" />
        <input
          ref={inputRef}
          id="omnibox"
          class="omnibox-input"
          type="text"
          placeholder="Поиск или адрес сайта"
          value={value + search.suffix}
          autocomplete="off"
          autocapitalize="off"
          spellcheck={false}
          aria-label="Адресная строка"
          role="combobox"
          aria-autocomplete="list"
          aria-expanded={search.open}
          onInput={(event) => search.change((event.target as HTMLInputElement).value)}
          onFocus={(event) => {
            // MoveFocus can refocus this input while tab_new is finishing.
            // Select a displayed address, never the user's new-tab draft.
            if (!preparing.current && url && value === url) {
              (event.target as HTMLInputElement).select();
            }
            search.focus();
          }}
          onBlur={search.blur}
          onKeyDown={search.keyDown}
        />
      </label>
      {search.open && (
        <SuggestionList
          suggestions={search.suggestions}
          selected={search.selected}
          variant="omnibox"
          onHover={search.select}
          onPick={search.pick}
        />
      )}
    </div>
  );
}
