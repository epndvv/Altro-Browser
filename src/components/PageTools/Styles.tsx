import { useEffect, useState } from "preact/hooks";
import type { DomNode, InspectorModel } from "./inspectorModel";

type Property = { name: string; value: string; disabled?: boolean; implicit?: boolean; range?: object };
type Rule = { selectorList: { text: string }; style: { cssProperties: Property[] }; origin: string };
type Matched = { matchedCSSRules?: { rule: Rule }[] };
type Computed = { computedStyle: Property[] };

function Declarations({ properties, filter }: { properties: Property[]; filter: string }) {
  return <>{properties.map(({ name, value, disabled, implicit }, i) => {
    if (implicit || disabled || (filter && !(name + ": " + value).toLowerCase().includes(filter))) return null;
    return <div key={i} class="css-property"><span class="dom-attribute">{name}</span>: {value};</div>;
  })}</>;
}

export function Styles({ model, node }: { model: InspectorModel; node?: DomNode }) {
  model.revision.value;
  const [mode, setMode] = useState<"css" | "computed" | "html">("css");
  const [filter, setFilter] = useState("");
  const [rules, setRules] = useState<Rule[]>([]);
  const [computed, setComputed] = useState<Property[]>([]);
  const [html, setHtml] = useState("");
  const [draft, setDraft] = useState("");
  const [error, setError] = useState(false);
  const target = node?.nodeType === 1 ? node : model.parents.get(node?.nodeId ?? 0);
  const attrs = target?.attributes ?? [];
  const style = attrs.findIndex((a, i) => i % 2 === 0 && a === "style");
  const inline = style === -1 ? "" : attrs[style + 1];
  const signature = JSON.stringify(attrs);
  const nodeId = target?.nodeId;
  useEffect(() => { setDraft(inline); }, [nodeId, inline]);
  useEffect(() => {
    let stale = false;
    setError(false);
    setComputed([]);
    setRules([]);
    setHtml("");
    if (!nodeId) return;
    async function read() {
      if (mode === "html") {
        const response = await model.call<{ outerHTML: string }>("DOM.getOuterHTML", { nodeId });
        if (!stale) setHtml(response.outerHTML);
      } else if (mode === "computed") {
        const response = await model.call<Computed>("CSS.getComputedStyleForNode", { nodeId });
        if (!stale) setComputed(response.computedStyle.sort((a, b) => a.name.localeCompare(b.name)));
      } else {
        const response = await model.call<Matched>("CSS.getMatchedStylesForNode", { nodeId });
        if (!stale) setRules((response.matchedCSSRules ?? []).map(item => item.rule).reverse());
      }
    }
    void read().catch(() => { if (!stale) setError(true); });
    return () => { stale = true; };
  }, [nodeId, mode, mode === "html" ? "" : signature]);
  const save = async () => {
    try {
      if (mode === "html") {
        await model.call("DOM.setOuterHTML", { nodeId, outerHTML: html });
        setMode("css");
      } else {
        await model.call("DOM.setAttributeValue", { nodeId, name: "style", value: draft });
      }
    } catch { setError(true); }
  };
  const search = filter.trim().toLowerCase();
  return <section class="ins-styles">
    <div class="ins-head">
      <button class="ins-tab" aria-pressed={mode === "css"} onClick={() => setMode("css")}>Стили</button>
      <button class="ins-tab" aria-pressed={mode === "computed"} onClick={() => setMode("computed")}>Вычислено</button>
      <button class="ins-tab" aria-pressed={mode === "html"} onClick={() => setMode("html")}>HTML</button>
      <span class="ins-fill" />
      {mode === "html" ? <button class="ins-apply" disabled={!nodeId || !html.trim()} onClick={() => void save()}>Применить</button>
        : <input class="css-filter" placeholder="Фильтр" aria-label="Фильтр CSS" value={filter}
            onInput={e => setFilter(e.currentTarget.value)} />}
    </div>
    {error ? <div class="ins-status">Элемент недоступен. Выберите другой элемент.</div>
      : !nodeId ? null : mode === "html" ?
        <textarea class="html-source" aria-label="HTML элемента" spellcheck={false} value={html}
          onInput={e => setHtml(e.currentTarget.value)} onKeyDown={e => {
            if (e.ctrlKey && e.key === "Enter" && html.trim()) void save();
          }} />
      : <div class="css-content" key={nodeId}>
        {mode === "css" ? <>
          <div class="css-rule">
            <div class="css-selector">element.style {"{"}</div>
            <input spellcheck={false} aria-label="Стили элемента" placeholder="Добавить свойство…" value={draft}
              onInput={e => setDraft(e.currentTarget.value)}
              onKeyDown={e => {
                if (e.key === "Enter") void save();
                if (e.key === "Escape") { e.stopPropagation(); setDraft(inline); }
              }} />
            {draft !== inline && <button class="ins-apply" onClick={() => void save()}>Применить</button>}
            <div>{"}"}</div>
          </div>
          {rules.map(({ selectorList, style, origin }, i) => {
            // CDP includes both source declarations and expanded values.
            const source = style.cssProperties.filter(p => p.range);
            const properties = source.length ? source : style.cssProperties;
            if (search && !properties.some(p => (p.name + ": " + p.value).toLowerCase().includes(search))) return null;
            return <div key={i} class="css-rule">
              {origin === "user-agent" && <span class="css-origin">браузер</span>}
              <div class="css-selector">{selectorList.text} {"{"}</div>
              <Declarations properties={properties} filter={search} />
              {"}"}
            </div>;
          })}
        </> : <Declarations properties={computed} filter={search} />}
      </div>}
  </section>;
}
