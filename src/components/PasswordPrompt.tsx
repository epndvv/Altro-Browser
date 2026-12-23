import { computed, signal } from "@preact/signals";
import { useEffect, useState } from "preact/hooks";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { activeTabId, activeUrl } from "../store/app";
import { generate } from "../utils/password";

type Offer = {
  token: number;
  tab: string;
  site: string;
  login: string;
  kind: "save" | "update" | "focus" | "new";
  accounts: { id: number; login: string }[];
};

const current = signal<Offer | null>(null);
export const passwordDialog = computed(() => {
  const item = current.value;
  return !!item && item.tab === activeTabId.value && (item.kind === "save" || item.kind === "update");
});

export function PasswordPrompt() {
  const item = current.value;
  const [error, setError] = useState("");
  const [selected, setSelected] = useState(0);
  const tab = activeTabId.value;
  const url = activeUrl.value;
  useEffect(() => {
    let latest = 0;
    const stop = listen<[number,string]>("altro://password-offer", async ({payload: [token, source]}) => {
      latest = token;
      const offer = await invoke<Offer | null>("password_offer", {token}).catch(() => null);
      if (latest !== token) return;
      setSelected(0);
      setError("");
      current.value = offer && activeTabId.value === source ? {...offer, token, tab:source} : null;
      if (!current.value) void invoke("password_action",{token,action:"dismiss"}).catch(() => {});
    });
    return () => { void stop.then(fn => fn()); };
  }, []);

  async function act(action: string) {
    if (!item) return;
    current.value = null;
    try {
      await invoke("password_action", {
        token:item.token, action, id:item.accounts[selected]?.id ?? null,
        generated:action === "generate" ? generate() : null,
      });
    } catch {
      if (action !== "dismiss") setError("Не удалось выполнить действие");
    }
  }

  useEffect(() => {
    if (!item) return;
    const dismiss = () => { if (current.value === item) void act("dismiss"); };
    if (item.tab !== tab || (!passwordDialog.value && !url.startsWith(item.site + "/"))) {
      dismiss();
      return;
    }
    const timer = window.setTimeout(dismiss, 30000);
    const escape = (e: KeyboardEvent) => { if (e.key === "Escape") dismiss(); };
    window.addEventListener("keydown", escape);
    return () => { window.clearTimeout(timer); window.removeEventListener("keydown", escape); };
  }, [item, tab, url]);

  if (error) return <button class="secondary-btn" onClick={() => setError("")}>{error} ×</button>;
  if (!item || item.tab !== tab) return null;
  if (passwordDialog.value) return <>
    <div class="password-dismiss" onClick={() => void act("dismiss")} />
    <div class="password-dialog" role="dialog" aria-label="Менеджер паролей">
      <strong>{item.kind === "update" ? "Обновить пароль?" : "Сохранить пароль?"}</strong>
      <span>{item.site}</span>
      <bdi>{item.login}</bdi>
      <div>
        <button class="secondary-btn" onClick={() => void act("dismiss")}>Не сейчас</button>
        <button class="secondary-btn" onClick={() => void act("save")}>
          {item.kind === "update" ? "Обновить" : "Сохранить"}
        </button>
      </div>
      <button class="text-btn" onClick={() => void act("never")}>Никогда для этого сайта</button>
    </div>
  </>;

  return <div class="password-tools">
    {item.accounts.length > 1 && <select class="engine-select" aria-label="Выберите логин"
      value={selected} onChange={e => setSelected(Number(e.currentTarget.value))}>
      {item.accounts.map((account, i) => <option value={i} key={account.id}>{account.login}</option>)}
    </select>}
    {item.accounts.length > 0 && <button class="secondary-btn" title={item.site}
      onClick={() => void act("fill")}>Заполнить {item.accounts.length === 1 && item.accounts[0].login}</button>}
    <button class="secondary-btn" title="Создать и подставить случайный пароль из 24 символов"
      onClick={() => void act("generate")}>Сгенерировать пароль</button>
    <button class="icon-btn" aria-label="Закрыть подсказку" onClick={() => void act("dismiss")}>×</button>
  </div>;
}
