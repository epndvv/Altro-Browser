import { useEffect, useState } from "preact/hooks";
import { activeTab, activeTabId, navigate } from "../../store/app";
import { Icon } from "../ui/Icon";

function displayUrl(url: string | undefined): string {
  return !url || url === "lumen://newtab" ? "" : url;
}

export function Omnibox() {
  const url = displayUrl(activeTab.value?.url);
  const [value, setValue] = useState(url);

  useEffect(() => {
    setValue(displayUrl(activeTab.value?.url));
  }, [activeTabId.value, url]);

  return (
    <div class="omnibox-slot">
      <label class="omnibox">
        <Icon name="search" size={15} class="omnibox-icon" />
        <input
          id="omnibox"
          class="omnibox-input"
          type="text"
          placeholder="Поиск или адрес сайта"
          value={value}
          autocomplete="off"
          autocapitalize="off"
          spellcheck={false}
          aria-label="Адресная строка"
          onInput={(event) => setValue((event.target as HTMLInputElement).value)}
          onFocus={(event) => {
            if (value) (event.target as HTMLInputElement).select();
          }}
          onKeyDown={(event) => {
            if (event.key !== "Enter") return;
            event.preventDefault();
            void navigate(value);
            (event.target as HTMLInputElement).blur();
          }}
        />
      </label>
    </div>
  );
}
