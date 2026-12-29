import { signal } from "@preact/signals";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { ipc } from "../../ipc/bridge";
import { Icon } from "../ui/Icon";
import "./tools.css";

export const findTab = signal<string | null>(null);
export const inspectorTab = signal<string | null>(null);

export function openFind(id: string) {
  findTab.value = id;
  const field = document.querySelector<HTMLInputElement>(".page-find input");
  field?.focus();
  field?.select();
}

export function closeFind() {
  findTab.value = null;
  void ipc.uiFocusTab();
}

type Matches = { id: string; current: number; total: number };

export function FindBar({ id, url }: { id: string; url: string }) {
  const input = useRef<HTMLInputElement>(null);
  const [query, setQuery] = useState("");
  const [matches, setMatches] = useState<Matches | null>(null);
  const [error, setError] = useState(false);
  const [ready, setReady] = useState(false);
  const run = (text: string, direction = 0) =>
    invoke("page_find", { id, query: text, direction });

  useLayoutEffect(() => { input.current?.focus(); }, []);
  useEffect(() => {
    let disposed = false;
    const subscription = listen<Matches>("altro://matches", ({ payload }) => {
      if (!disposed && payload.id === id) setMatches(payload);
    }, { target: "chrome" });
    void subscription.then(() => { if (!disposed) setReady(true); });
    return () => {
      disposed = true;
      void subscription.then(remove => remove());
      void run("").catch(() => {});
    };
  }, [id]);

  useEffect(() => {
    setError(false);
    setMatches(null);
    if (!ready) return;
    let cancelled = false;
    const timer = window.setTimeout(() => {
      void run(query).catch(() => { if (!cancelled && query) setError(true); });
    }, query ? 65 : 0);
    return () => { cancelled = true; clearTimeout(timer); };
  }, [query, ready, url]);

  const move = (direction: number) => {
    if (query && matches?.total) void run(query, direction).catch(() => setError(true));
    input.current?.focus();
  };
  useEffect(() => {
    const handler = (event: Event) => move((event as CustomEvent<number>).detail);
    window.addEventListener("altro:find-move", handler);
    return () => window.removeEventListener("altro:find-move", handler);
  }, [id, query, matches]);
  return (
    <div class="page-find" role="search" aria-label="Поиск на странице">
      <Icon name="search" size={14} />
      <input ref={input} value={query} placeholder="Найти на странице" aria-label="Найти на странице"
        spellcheck={false} autoComplete="off"
        onInput={e => setQuery(e.currentTarget.value)}
        onKeyDown={e => {
          if (e.isComposing || e.key !== "Enter") return;
          e.preventDefault();
          move(e.shiftKey ? -1 : 1);
        }} />
      <span role="status" class={query && matches?.total === 0 ? "miss" : ""} title={error ? "Поиск недоступен" : ""}>
        {error ? "Ошибка" : !query ? "" : matches ? `${matches.current} / ${matches.total}` : "…"}
      </span>
      <button class="icon-btn" title="Назад · Shift+Enter" disabled={!query || !matches?.total}
        onClick={() => move(-1)}><Icon name="chevronLeft" class="find-up" /></button>
      <button class="icon-btn" title="Вперёд · Enter" disabled={!query || !matches?.total}
        onClick={() => move(1)}><Icon name="chevronLeft" class="find-down" /></button>
      <button class="icon-btn" title="Закрыть · Esc" onClick={closeFind}><Icon name="close" /></button>
    </div>
  );
}
