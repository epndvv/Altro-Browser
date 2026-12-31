import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { ipc, type Suggestion } from "../../ipc/bridge";
import { inlineSuffix } from "../../utils/suggest";

interface Options {
  /** Введённый текст без inline-дополнения. */
  value: string;
  onValueChange: (value: string) => void;
  onSubmit: (url: string) => void;
  inputRef: { current: HTMLInputElement | null };
}

const EMPTY: Suggestion[] = [];

/**
 * Общее поведение адресной строки и поиска на новой вкладке:
 * подсказки из Rust, inline-дополнение и управление с клавиатуры.
 */
export function useSearchSuggest({
  value,
  onValueChange,
  onSubmit,
  inputRef,
}: Options) {
  const [result, setResult] = useState<{ query: string; list: Suggestion[] }>();
  const [focused, setFocused] = useState(false);
  const [selected, setSelected] = useState(-1);
  const [inlineValue, setInlineValue] = useState<string>();
  const [open, setOpen] = useState(false);
  const request = useRef(0);
  const query = value.trim();
  const suggestions = result?.query === query ? result.list : EMPTY;
  const pendingList = open && query && result?.query !== query ? result?.list ?? EMPTY : EMPTY;

  let suffix = "";
  let inlineUrl: string | undefined;
  // Пока Rust уточняет выдачу, продолжаем подходящий адрес из предыдущей.
  if (open && selected < 0 && inlineValue === value && result
      && query.toLowerCase().startsWith(result.query.toLowerCase())) {
    for (const item of result.list) {
      const ending = inlineSuffix(value, item);
      if (ending === undefined) continue;
      suffix = ending;
      if (suffix) inlineUrl = item.url;
      break;
    }
  }

  useEffect(() => {
    // Смена адреса фонового поля не должна запускать поиск по истории.
    if (!query) setOpen(false);
    if (!focused || !query) {
      if (result?.query !== query) setResult(undefined);
      return;
    }
    if (suggestions.length) return;
    const id = ++request.current;
    const timer = window.setTimeout(() => {
      if (id !== request.current) return;
      void ipc
        .suggest(query)
        .then((list) => {
          if (id !== request.current) return;
          // Пока шёл запрос, пользователь мог переместить курсор или выделить текст.
          setInlineValue((typed) => {
            const input = inputRef.current;
            return typed !== undefined && input && document.activeElement === input
              && input.selectionStart === typed.length && input.selectionEnd === input.value.length
              ? typed : undefined;
          });
          setResult({ query, list });
          setSelected(-1);
          setOpen(list.length > 0);
        })
        .catch((error) => {
          if (id !== request.current) return;
          console.error("Не удалось получить подсказки", error);
          setResult(undefined);
          setOpen(false);
        });
    }, 70);

    return () => {
      ++request.current;
      window.clearTimeout(timer);
    };
  }, [focused, query, suggestions.length]);

  useLayoutEffect(() => {
    const input = inputRef.current;
    if (!input || !suffix || document.activeElement !== input) return;
    input.setSelectionRange(value.length, value.length + suffix.length);
  }, [inputRef, suffix, value]);

  const reset = () => {
    ++request.current;
    setInlineValue(undefined);
    setSelected(-1);
    setOpen(false);
  };

  /** Открывает выбранную подсказку или введённый текст. */
  const submit = () => {
    const target = selected >= 0 ? suggestions[selected]?.url : inlineUrl ?? query;
    if (!target) return;
    reset();
    onSubmit(target);
  };

  const change = (event: InputEvent) => {
    const input = inputRef.current;
    if (!input) return;
    const next = input.value;
    const nextQuery = next.trim();
    // Ответ на старый запрос не должен перебить только что введённый текст.
    if (nextQuery !== query) ++request.current;
    const canComplete = !event.isComposing && (!event.inputType || event.inputType === "insertText")
      && input.selectionStart === next.length && input.selectionEnd === next.length;
    setInlineValue(canComplete ? next : undefined);
    onValueChange(next);
    setSelected(-1);
    setOpen(!!nextQuery);
  };

  const keyDown = (event: KeyboardEvent) => {
    if (event.isComposing) return;

    if (event.key === "ArrowDown") {
      if (!suggestions.length) return;
      event.preventDefault();
      setOpen(true);
      setSelected((index) => (index < suggestions.length - 1 ? index + 1 : 0));
      return;
    }

    if (event.key === "ArrowUp") {
      if (!suggestions.length) return;
      event.preventDefault();
      setSelected((index) => (index <= 0 ? -1 : index - 1));
      return;
    }

    if (event.key === "Escape") {
      if (!open && !suffix) return;
      event.preventDefault();
      reset();
      return;
    }

    if (event.key === "Backspace" || event.key === "Delete") {
      const input = inputRef.current;
      if (!suffix) setInlineValue(undefined);
      else if (input?.selectionStart === value.length && input.selectionEnd === value.length + suffix.length) {
        event.preventDefault();
        setInlineValue(undefined);
      }
      return;
    }

    if (event.key === "Enter") {
      event.preventDefault();
      submit();
    }
  };

  const pick = (index: number) => {
    const item = suggestions[index];
    if (!item) return;
    reset();
    onSubmit(item.url);
  };

  const focus = () => {
    setFocused(true);
    if (suggestions.length) setOpen(true);
  };

  const blur = () => {
    setFocused(false);
    reset();
  };

  return {
    suggestions,
    pendingList,
    selected,
    suffix,
    open,
    reset,
    change,
    submit,
    keyDown,
    pick,
    focus,
    blur,
    select: setSelected,
  };
}
