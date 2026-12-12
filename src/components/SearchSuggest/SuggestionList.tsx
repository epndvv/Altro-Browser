import type { Suggestion } from "../../ipc/bridge";
import { Icon } from "../ui/Icon";

interface Props {
  suggestions: Suggestion[];
  selected: number;
  variant: "omnibox" | "newtab";
  onHover: (index: number) => void;
  onPick: (index: number) => void;
}

/** Список подсказок под полем ввода: общий для адресной строки и новой вкладки. */
export function SuggestionList({ suggestions, selected, variant, onHover, onPick }: Props) {
  if (!suggestions.length) return null;

  const listClass = variant === "omnibox" ? "omnibox-suggestions" : "newtab-suggestions";
  const itemClass = variant === "omnibox" ? "omnibox-suggestion" : "newtab-suggestion";

  return (
    <div class={listClass} role="listbox" aria-label="Подсказки">
      {suggestions.map((item, index) => (
        <button
          key={item.url}
          type="button"
          role="option"
          aria-selected={index === selected}
          class={`${itemClass}${index === selected ? " is-selected" : ""}`}
          // Не даём полю потерять фокус до клика: иначе список закроется раньше.
          onMouseDown={(event) => event.preventDefault()}
          onMouseEnter={() => onHover(index)}
          onClick={() => onPick(index)}
        >
          <Icon name={item.bookmark ? "star" : "search"} size={13} />
          <span>{item.title || item.host}</span>
          <small>{item.host}</small>
        </button>
      ))}
    </div>
  );
}
