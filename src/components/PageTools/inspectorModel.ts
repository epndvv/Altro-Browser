import { batch, signal } from "@preact/signals";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export interface DomNode {
  nodeId: number;
  nodeType: number;
  nodeName: string;
  localName: string;
  nodeValue: string;
  attributes?: string[];
  childNodeCount?: number;
  children?: DomNode[];
}
interface Mutation {
  nodeId: number;
  parentId: number;
  parentNodeId: number;
  backendNodeId: number;
  previousNodeId: number;
  node: DomNode;
  nodes: DomNode[];
  childNodeCount: number;
  name: string;
  value: string;
  characterData: string;
}
interface Remote {
  type: string;
  description?: string;
  unserializableValue?: string;
  value?: unknown;
  preview?: { properties: { name: string; value?: string; type: string }[]; overflow: boolean };
}
interface Exception { text: string; exception?: Remote }
interface ConsoleEvent {
  type: string;
  args: Remote[];
  exceptionDetails?: Exception;
}
interface Evaluation { result: Remote; exceptionDetails?: Exception }
interface Message { level: string; text: string; key: number }

const highlightConfig = {
  showInfo: true,
  contentColor: { r: 95, g: 166, b: 240, a: 0.4 },
  paddingColor: { r: 128, g: 199, b: 87, a: 0.4 },
  borderColor: { r: 246, g: 204, b: 77, a: 0.55 },
  marginColor: { r: 245, g: 164, b: 85, a: 0.45 },
};

function describe(item: Remote): string {
  if (item.preview?.properties.length) {
    const props = item.preview.properties.slice(0, 12).map(p => p.name + ": " + (p.value ?? p.type));
    return (item.description ?? "") + " { " + props.join(", ") + (item.preview.overflow ? ", …" : "") + " }";
  }
  if ("value" in item) return String(item.value);
  return item.unserializableValue ?? item.description ?? item.type;
}

function exception(detail: Exception) {
  return detail.exception?.description ?? detail.text;
}

// The engine only sends changes for nodes requested by the inspector.
// Keep the IDs here, never insert page markup into the browser's own DOM.
export class InspectorModel {
  readonly root = signal<DomNode | null>(null);
  readonly selected = signal(0);
  readonly revision = signal(0);
  readonly picking = signal(false);
  readonly error = signal("");
  readonly messages = signal<Message[]>([]);
  readonly expanded = new Set<number>();
  readonly nodes = new Map<number, DomNode>();
  readonly parents = new Map<number, DomNode>();
  private unlisten?: () => void;
  private disposed = false;
  private serial = 0;
  private frame = 0;
  private version = 0;
  private started = false;

  constructor(readonly id: string) {}

  async call<T = void>(method: string, params: object = {}): Promise<T> {
    if (this.disposed) throw new Error("Инспектор закрыт");
    const result = await invoke<string>("inspect_page", { id: this.id, method, params });
    return JSON.parse(result || "{}") as T;
  }

  async connect() {
    try {
      const remove = await listen<[string, string, string]>("altro://inspector", ({ payload }) => {
        const [id, event, raw] = payload;
        if (this.disposed || this.id !== id) return;
        const data = JSON.parse(raw);
        if (event.startsWith("Runtime.")) this.consoleEvent(data);
        else this.mutation(event, data);
      }, { target: "chrome" });
      if (this.disposed) { remove(); return; }
      this.unlisten = remove;
      this.started = true;
      await this.call("DOM.enable");
      await Promise.all([this.call("CSS.enable"), this.call("Overlay.enable"), this.call("Runtime.enable")]);
      await this.refresh();
    } catch { this.error.value = "Не удалось подключиться к странице"; }
  }

  dispose() {
    this.disposed = true;
    cancelAnimationFrame(this.frame);
    this.unlisten?.();
    if (this.started) void invoke("inspect_page", {
      id: this.id, method: "disconnect", params: {},
    }).catch(() => {});
  }

  private redraw() {
    if (this.frame || this.disposed) return;
    this.frame = requestAnimationFrame(() => { this.frame = 0; this.revision.value++; });
  }

  private index(node: DomNode, parent?: DomNode) {
    this.nodes.set(node.nodeId, node);
    if (parent) this.parents.set(node.nodeId, parent);
    for (const child of node.children ?? []) this.index(child, node);
  }

  private forget(node: DomNode) {
    this.nodes.delete(node.nodeId);
    this.parents.delete(node.nodeId);
    this.expanded.delete(node.nodeId);
    for (const child of node.children ?? []) this.forget(child);
  }

  async refresh() {
    const version = ++this.version;
    this.error.value = "";
    try {
      const { root } = await this.call<{ root: DomNode }>("DOM.getDocument", { depth: 3 });
      if (version !== this.version || this.disposed) return;
      this.nodes.clear();
      this.parents.clear();
      this.expanded.clear();
      this.index(root);
      const html = root.children?.find(n => n.nodeType === 1);
      const body = html?.children?.find(n => n.localName === "body");
      if (html) this.expanded.add(html.nodeId);
      if (body) this.expanded.add(body.nodeId);
      batch(() => {
        this.root.value = root;
        this.selected.value = body?.nodeId ?? html?.nodeId ?? 0;
        this.revision.value++;
      });
    } catch {
      if (version === this.version) this.error.value = "Не удалось прочитать документ";
    }
  }

  toggle(node: DomNode) {
    if (!this.expanded.delete(node.nodeId)) {
      this.expanded.add(node.nodeId);
      if (!node.children) void this.call("DOM.requestChildNodes", { nodeId: node.nodeId })
        .catch(() => { this.error.value = "Элемент изменился. Обновите дерево"; });
    }
    this.redraw();
  }

  private mutation(event: string, data: Mutation) {
    const node = this.nodes.get(data.nodeId);
    switch (event) {
      case "DOM.documentUpdated":
        this.picking.value = false;
        this.messages.value = [];
        void this.refresh();
        return;
      case "DOM.setChildNodes": {
        const parent = this.nodes.get(data.parentId);
        if (!parent) return;
        parent.children = data.nodes;
        parent.childNodeCount = data.nodes.length;
        data.nodes.forEach(child => this.index(child, parent));
        break;
      }
      case "DOM.childNodeInserted": {
        const parent = this.nodes.get(data.parentNodeId);
        if (!parent) return;
        const children = parent.children ??= [];
        const at = children.findIndex(child => child.nodeId === data.previousNodeId);
        children.splice(at + 1, 0, data.node);
        parent.childNodeCount = children.length;
        this.index(data.node, parent);
        break;
      }
      case "DOM.childNodeRemoved": {
        const parent = this.nodes.get(data.parentNodeId);
        if (!parent || !node) return;
        parent.children = parent.children?.filter(child => child !== node);
        parent.childNodeCount = parent.children?.length ?? 0;
        this.forget(node);
        if (!this.nodes.has(this.selected.value)) this.selected.value = parent.nodeId;
        break;
      }
      case "DOM.childNodeCountUpdated":
        if (node) node.childNodeCount = data.childNodeCount;
        break;
      case "DOM.attributeModified":
      case "DOM.attributeRemoved": {
        if (!node) return;
        const attrs = node.attributes ??= [];
        const i = attrs.findIndex((a, i) => i % 2 === 0 && a === data.name);
        if (event === "DOM.attributeRemoved") {
          if (i !== -1) attrs.splice(i, 2);
        } else if (i === -1) attrs.push(data.name, data.value);
        else attrs[i + 1] = data.value;
        break;
      }
      case "DOM.characterDataModified":
        if (node) node.nodeValue = data.characterData;
        break;
      case "Overlay.inspectModeCanceled":
        this.picking.value = false;
        return;
      case "Overlay.inspectNodeRequested":
        void this.reveal(data.backendNodeId);
        return;
      default: return;
    }
    this.redraw();
  }

  async pick(enabled: boolean) {
    this.picking.value = enabled;
    try {
      await this.call("Overlay.setInspectMode", {
        mode: enabled ? "searchForNode" : "none", highlightConfig,
      });
      if (!enabled) this.highlight();
    } catch {
      this.picking.value = false;
      this.error.value = "Выбор элемента недоступен";
    }
  }

  private async reveal(backendNodeId: number) {
    await this.pick(false);
    try {
      const { nodeIds } = await this.call<{ nodeIds: number[] }>(
        "DOM.pushNodesByBackendIdsToFrontend", { backendNodeIds: [backendNodeId] });
      // Ancestors arrive via DOM.setChildNodes, independently of the reply.
      requestAnimationFrame(() => {
        const id = nodeIds[0];
        let parent = this.parents.get(id);
        while (parent) {
          this.expanded.add(parent.nodeId);
          parent = this.parents.get(parent.nodeId);
        }
        this.selected.value = id;
        this.revision.value++;
        requestAnimationFrame(() => document.querySelector(".dom-row.selected")?.scrollIntoView({ block: "nearest" }));
      });
    } catch { this.error.value = "Элемент больше недоступен"; }
  }

  highlight(nodeId?: number) {
    if (this.picking.value) return;
    void (nodeId ? this.call("Overlay.highlightNode", { nodeId, highlightConfig })
      : this.call("Overlay.hideHighlight")).catch(() => {});
  }

  private log(level: string, text: string) {
    this.messages.value = [...this.messages.value.slice(-499), { level, text: text.slice(0, 16000), key: ++this.serial }];
  }

  private consoleEvent(event: ConsoleEvent) {
    if (event.exceptionDetails) this.log("error", exception(event.exceptionDetails));
    else if (event.type === "clear") this.messages.value = [];
    else this.log(event.type, event.args.map(describe).join(" "));
  }

  async evaluate(expression: string) {
    this.log("command", expression);
    try {
      const { result, exceptionDetails } = await this.call<Evaluation>("Runtime.evaluate", {
        expression, objectGroup: "altro-console", generatePreview: true, includeCommandLineAPI: true,
        awaitPromise: true, replMode: true, timeout: 5000,
      });
      if (exceptionDetails) this.log("error", exception(exceptionDetails));
      else this.log("result", describe(result));
    } catch { this.log("error", "Не удалось выполнить выражение"); }
  }
}
