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
 * подсказки из Rust, inline-дополнение, стрелки, Esc и Backspace.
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
  const [suffix, setSuffix] = useState("");
  const [open, setOpen] = useState(false);
  const request = useRef(0);
  const query = value.trim();
  const suggestions = result?.query === query ? result.list : EMPTY;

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
  }, [focused, value, suggestions.length]);

  // Первая подсказка дописывается только когда пользователь сам ничего не выбрал.
  useEffect(() => {
    if (!open || selected >= 0 || !value.trim()) {
      setSuffix("");
      return;
    }
    setSuffix(inlineSuffix(value, suggestions[0]));
  }, [open, selected, suggestions, value]);

  useLayoutEffect(() => {
    const input = inputRef.current;
    if (!input || !suffix || document.activeElement !== input) return;
    input.setSelectionRange(value.length, value.length + suffix.length);
  }, [inputRef, suffix, value]);

  const reset = () => {
    ++request.current;
    setSuffix("");
    setSelected(-1);
    setOpen(false);
  };

  /** Открывает выбранную подсказку или введённый текст. */
  const submit = () => {
    const target =
      selected >= 0
        ? suggestions[selected]?.url
        : suffix && suggestions[0]
          ? suggestions[0].url
          : value.trim();
    if (!target) return;
    reset();
    onSubmit(target);
  };

  const change = (next: string) => {
    // Ответ на старый запрос не должен перебить только что введённый текст.
    request.current += 1;
    onValueChange(next);
    setResult(undefined);
    setSuffix("");
    setSelected(-1);
    setOpen(!!next.trim());
  };

  const keyDown = (event: KeyboardEvent) => {
    const input = inputRef.current;

    if (event.key === "ArrowDown") {
      if (!suggestions.length) return;
      event.preventDefault();
      setOpen(true);
      setSuffix("");
      setSelected((index) => (index < suggestions.length - 1 ? index + 1 : 0));
      return;
    }

    if (event.key === "ArrowUp") {
      if (!suggestions.length) return;
      event.preventDefault();
      setSuffix("");
      setSelected((index) => (index <= 0 ? -1 : index - 1));
      return;
    }

    if (event.key === "Escape") {
      if (!open && !suffix) return;
      event.preventDefault();
      reset();
      return;
    }

    if (event.key === "Backspace" && suffix) {
      const start = input?.selectionStart ?? 0;
      const end = input?.selectionEnd ?? 0;
      if (start <= value.length && end >= value.length + suffix.length) {
        event.preventDefault();
        setSuffix("");
        setSelected(-1);
        requestAnimationFrame(() => input?.setSelectionRange(value.length, value.length));
        return;
      }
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
