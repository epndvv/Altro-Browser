import { invoke } from "@tauri-apps/api/core";
import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { copyText } from "../../utils/dom";
import { Icon } from "../ui/Icon";
import { InspectorModel, type DomNode } from "./inspectorModel";
import { Styles } from "./Styles";

type Props = { model: InspectorModel };
const voidTags = new Set("area base br col embed hr img input link meta param source track wbr".split(" "));

function tag(node: DomNode) {
  return node.localName || node.nodeName.toLowerCase();
}

function Markup({ node, expanded }: { node: DomNode; expanded: boolean }) {
  if (node.nodeType === 10) return <span class="dom-note">&lt;!DOCTYPE {node.nodeName}&gt;</span>;
  if (node.nodeType === 8) return <span class="dom-note">&lt;!--{node.nodeValue.slice(0, 500)}--&gt;</span>;
  if (node.nodeType !== 1) return <>{node.nodeValue.slice(0, 2000)}</>;
  const name = tag(node);
  const attrs = node.attributes ?? [];
  const text = node.children?.length === 1 && node.children[0].nodeType === 3 ? node.children[0].nodeValue : "";
  return <>
    <span class="dom-tag">&lt;{name}</span>
    {attrs.map((attr, i) => i % 2 === 0 && <span key={i} class="dom-attribute"> {attr}
      {attrs[i + 1] && <span class="dom-value">="{attrs[i + 1].length > 160 ? attrs[i + 1].slice(0, 160) + "…" : attrs[i + 1]}"</span>}
    </span>)}
    <span class="dom-tag">&gt;</span>
    {!expanded && !voidTags.has(name) && <>
      {text ? text.slice(0, 150) : node.childNodeCount ? "…" : ""}
      <span class="dom-tag">&lt;/{name}&gt;</span>
    </>}
  </>;
}

function Tree({ model }: Props) {
  // The protocol mutates individual node records, batched into one paint per frame.
  model.revision.value;
  const selected = model.selected.value;
  const rows = [];
  const stack = (model.root.value?.children ?? []).map(node => ({ node, depth: 0, end: false })).reverse();
  while (stack.length) {
    const { node, depth, end } = stack.pop()!;
    const id = node.nodeId;
    const branch = !!node.childNodeCount;
    const expanded = branch && model.expanded.has(id);
    rows.push(
      <div key={id + (end ? "-end" : "")} data-end={end ? "yes" : undefined} role="treeitem" aria-level={depth + 1}
        aria-selected={id === selected && !end} aria-expanded={!end && branch ? expanded : undefined}
        class={"dom-row" + (id === selected && !end ? " selected" : "")}
        style={{ paddingLeft: 4 + depth * 14 }}
        onMouseEnter={() => model.highlight(node.nodeType === 1 ? id : undefined)}
        onClick={() => { model.selected.value = id; }}
        onDblClick={() => { if (branch) model.toggle(node); }}>
        {branch && !end ? <button class="dom-toggle" title={expanded ? "Свернуть" : "Развернуть"}
          onClick={e => { e.stopPropagation(); model.toggle(node); }}>
          <Icon name="chevronLeft" class={expanded ? "find-down" : "point-right"} size={14} />
        </button> : <span class="dom-toggle" />}
        {end ? <span class="dom-tag">&lt;/{tag(node)}&gt;</span> : <Markup node={node} expanded={expanded} />}
      </div>
    );
    if (!end && expanded) {
      stack.push({ node, depth, end: true });
      const children = node.children ?? [];
      for (let i = children.length - 1; i >= 0; i--) stack.push({ node: children[i], depth: depth + 1, end: false });
    }
  }
  return <div class="dom-tree" role="tree" aria-label="HTML" tabIndex={0}
    onMouseLeave={() => model.highlight()}
    onKeyDown={event => {
      const current = model.nodes.get(selected);
      if (!current) return;
      const open = model.expanded.has(selected);
      if (event.key === "ArrowRight" && current.childNodeCount && !open) model.toggle(current);
      else if (event.key === "ArrowLeft" && open) model.toggle(current);
      else if (event.key === "ArrowDown" || event.key === "ArrowUp") {
        const nodes = [...event.currentTarget.querySelectorAll<HTMLElement>(".dom-row:not([data-end])")];
        const next = nodes[nodes.findIndex(n => n.classList.contains("selected")) + (event.key === "ArrowUp" ? -1 : 1)];
        next?.click();
        next?.scrollIntoView({ block: "nearest" });
      } else return;
      event.preventDefault();
    }}>
    {rows.length ? rows : <div class="ins-status">Загрузка HTML…</div>}
  </div>;
}

function Elements({ model }: Props) {
  model.revision.value;
  const selected = model.nodes.get(model.selected.value);
  const path = [];
  let node = selected;
  while (node && node.nodeType !== 9) {
    const current = node;
    const attrs = current.attributes ?? [];
    const id = attrs.findIndex((a, i) => !(i % 2) && a === "id");
    path.unshift(<button key={current.nodeId} onClick={() => {
      model.selected.value = current.nodeId;
      requestAnimationFrame(() => document.querySelector(".dom-row.selected")?.scrollIntoView({ block: "nearest" }));
    }}>{tag(current)}{id >= 0 ? "#" + attrs[id + 1] : ""}</button>);
    node = model.parents.get(current.nodeId);
  }
  const trail = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => { if (trail.current) trail.current.scrollLeft = trail.current.scrollWidth; }, [selected]);
  return <>
    <Tree model={model} />
    <div class="dom-path">
      <div ref={trail}>{path}</div>
      {selected && <button class="icon-btn" title="Копировать HTML" onClick={async () => {
        try {
          const result = await model.call<{ outerHTML: string }>("DOM.getOuterHTML", { nodeId: selected.nodeId });
          await copyText(result.outerHTML);
        } catch { model.error.value = "Не удалось скопировать HTML"; }
      }}><Icon name="copy" size={14} /></button>}
    </div>
    <Styles model={model} node={selected} />
  </>;
}

function Console({ model }: Props) {
  const [command, setCommand] = useState("");
  const input = useRef<HTMLInputElement>(null);
  const history = useRef<string[]>([]);
  const index = useRef(0);
  const messages = model.messages.value;
  const log = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => { input.current?.focus(); }, []);
  useLayoutEffect(() => {
    if (log.current) log.current.scrollTop = log.current.scrollHeight;
  }, [messages]);
  return <>
    <div class="ins-log" ref={log} role="log">
      {messages.map(m => <div key={m.key} class={"log-line " + m.level}>{m.text}</div>)}
    </div>
    <label class="console-command">
      <Icon name="chevronLeft" class="point-right" />
      <input ref={input} spellcheck={false} autoComplete="off" placeholder="JavaScript" aria-label="Выполнить JavaScript"
        value={command} onInput={e => setCommand(e.currentTarget.value)}
        onKeyDown={e => {
          if (e.isComposing) return;
          if (e.key === "Enter" && command.trim()) {
            history.current.push(command);
            index.current = history.current.length;
            void model.evaluate(command);
            setCommand("");
          } else if (e.key === "ArrowUp" || e.key === "ArrowDown") {
            e.preventDefault();
            index.current = Math.min(history.current.length, Math.max(0, index.current + (e.key === "ArrowUp" ? -1 : 1)));
            setCommand(history.current[index.current] ?? "");
          }
        }} />
    </label>
  </>;
}

let dockWidth = 440;
export function Inspector({ id, onClose }: { id: string; onClose: () => void }) {
  const [model] = useState(() => new InspectorModel(id));
  const [panel, setPanel] = useState<"elements" | "console">("elements");
  const dock = useRef<HTMLElement>(null);
  const [width, setWidth] = useState(dockWidth);
  useLayoutEffect(() => {
    const resize = (width: number) => invoke("page_dock", { id, width })
      .catch(() => { model.error.value = "Не удалось изменить размер страницы"; });
    const observer = new ResizeObserver(() => {
      if (dock.current) void resize(dock.current.offsetWidth);
    });
    observer.observe(dock.current!);
    return () => { observer.disconnect(); void resize(0); };
  }, [id]);
  useEffect(() => {
    void model.connect();
    return () => model.dispose();
  }, [model]);
  const picking = model.picking.value;
  return <aside ref={dock} class="inspector" aria-label="Инструменты разработчика" style={{ width }}>
    <div class="ins-resize" role="separator" aria-orientation="vertical" title="Изменить ширину"
      onPointerDown={e => { if (e.button === 0) e.currentTarget.setPointerCapture(e.pointerId); }}
      onPointerMove={e => {
        if (e.currentTarget.hasPointerCapture(e.pointerId))
          setWidth(dockWidth = Math.max(320, Math.min(window.innerWidth - 300, window.innerWidth - e.clientX)));
      }} onDblClick={() => setWidth(dockWidth = 440)} />
    <div class="ins-head">
      <button class={"icon-btn" + (picking ? " is-on" : "")} title="Выбрать элемент на странице" aria-pressed={picking}
        onClick={() => { setPanel("elements"); void model.pick(!picking); }}>
        <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round">
          <path d="M8 20H4V4h16v4M10 10l11 4-5 2-2 5zM16 16l5 5" />
        </svg>
      </button>
      <button class="ins-tab" aria-pressed={panel === "elements"} onClick={() => setPanel("elements")}>Элементы</button>
      <button class="ins-tab" aria-pressed={panel === "console"} onClick={() => {
        if (picking) void model.pick(false);
        model.highlight();
        setPanel("console");
      }}>Консоль</button>
      <span class="ins-fill" />
      {panel === "elements" ? <button class="icon-btn" title="Обновить дерево" onClick={() => void model.refresh()}>
        <Icon name="reload" size={14} /></button> : <button class="icon-btn" title="Очистить консоль"
          onClick={() => { model.messages.value = []; }}><Icon name="trash" size={14} /></button>}
      <button class="icon-btn" title="Закрыть · F12" onClick={onClose}><Icon name="close" /></button>
    </div>
    {model.error.value && <div role="alert" class="ins-status">{model.error.value}
      <button class="icon-btn" title="Скрыть" onClick={() => { model.error.value = ""; }}><Icon name="close" size={13} /></button>
    </div>}
    {panel === "elements" ? <Elements model={model} /> : <Console model={model} />}
  </aside>;
}
