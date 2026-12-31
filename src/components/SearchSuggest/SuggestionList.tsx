import type { Suggestion } from "../../ipc/bridge";
import { Icon } from "../ui/Icon";

interface Props {
  suggestions: Suggestion[];
  pendingList: Suggestion[];
  selected: number;
  variant: "omnibox" | "newtab";
  onHover: (index: number) => void;
  onPick: (index: number) => void;
}

/** Список подсказок под полем ввода: общий для адресной строки и новой вкладки. */
export function SuggestionList({ suggestions, pendingList, selected, variant, onHover, onPick }: Props) {
  // Пока обновляется выдача, сохраняем список без выбора старых адресов.
  const pending = pendingList.length > 0;
  const items = pending ? pendingList : suggestions;
  if (!items.length) return null;

  const listClass = variant === "omnibox" ? "omnibox-suggestions" : "newtab-suggestions";
  const itemClass = variant === "omnibox" ? "omnibox-suggestion" : "newtab-suggestion";

  return (
    <div class={listClass} role="listbox" aria-busy={pending} aria-label="Подсказки">
      {items.map((item, index) => (
        <button
          key={item.url}
          type="button"
          role="option"
          aria-selected={index === selected}
          class={`${itemClass}${index === selected ? " is-selected" : ""}`}
          // Не даём полю потерять фокус до клика: иначе список закроется раньше.
          onMouseDown={(event) => event.preventDefault()}
          aria-disabled={pending}
          onMouseMove={() => !pending && onHover(index)}
          onClick={() => !pending && onPick(index)}
        >
          <Icon name={item.bookmark ? "star" : "search"} size={13} />
          <span>{item.title || item.host}</span>
          <small>{item.host}</small>
        </button>
      ))}
    </div>
  );
}
