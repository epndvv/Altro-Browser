import { invoke } from "@tauri-apps/api/core";
import { useEffect, useRef, useState } from "preact/hooks";
import "./passwords.css";

type Account = { id: number; site: string; login: string };

import { generate } from "../../utils/password";

export function Passwords() {
  const [open, setOpen] = useState(false);
  return (
    <section class="settings-section vault">
      <h2>Пароли</h2>
      <div class="settings-row">
        <span>
          <strong>Менеджер паролей</strong>
          <small>Только на этом устройстве · Шифрование Windows</small>
        </span>
        <button class="secondary-btn" aria-expanded={open} onClick={() => setOpen(!open)}>
          {open ? "Закрыть" : "Открыть"}
        </button>
      </div>
      {open && <Vault />}
    </section>
  );
}

function Vault() {
  const [rows, setRows] = useState<Account[]>([]);
  const [query, setQuery] = useState("");
  const [edit, setEdit] = useState<Account | "new" | null>(null);
  const [busy, setBusy] = useState(true);
  const [message, setMessage] = useState("");
  const alive = useRef(true);

  async function run(action: () => Promise<void>) {
    setBusy(true);
    setMessage("");
    try {
      await action();
    } catch (error) {
      setMessage(typeof error === "string" ? error : "Не удалось выполнить действие.");
    } finally {
      setBusy(false);
    }
  }

  async function refresh() {
    setRows(await invoke<Account[]>("password_list"));
  }

  useEffect(() => {
    alive.current = true;
    void run(refresh);
    return () => { alive.current = false; };
  }, []);

  const filtered = rows.filter(row =>
    [row.site, row.login].some(s => s.toLowerCase().includes(query.trim().toLowerCase()))
  );

  return (
    <div class="vault-body" aria-busy={busy}>
      {edit ? <Editor account={edit === "new" ? null : edit} busy={busy}
        cancel={() => { setEdit(null); setMessage(""); }}
        commit={(command, args) => void run(async () => {
          await invoke(command, args);
          setEdit(null);
          setQuery("");
          setRows([]);
          await refresh();
          setMessage(command === "password_save" ? "Сохранено" : "Запись удалена");
        })} /> : <>
        <div class="vault-actions">
          <input class="engine-select" type="search" autoComplete="off" aria-label="Поиск по сайту или логину"
            placeholder="Найти сайт или логин" value={query}
            onInput={e => { setMessage(""); setQuery(e.currentTarget.value); }} />
          <button class="secondary-btn" disabled={busy} onClick={() => { setMessage(""); setEdit("new"); }}>Добавить</button>
        </div>
        <div class="vault-list">
          {filtered.map(row => <div class="settings-row" key={row.id}>
            <span><strong dir="auto">{row.site}</strong><small dir="auto">{row.login}</small></span>
            <button class="secondary-btn" disabled={busy} onClick={() => void run(async () => {
              const password = await invoke<string>("password_read", { id: row.id });
              if (!alive.current || !document.hasFocus()) return;
              await navigator.clipboard.writeText(password);
              setMessage("Пароль скопирован в системный буфер обмена.");
            })}>Копировать пароль</button>
            <button class="secondary-btn" disabled={busy} onClick={() => { setMessage(""); setEdit(row); }}>Изменить</button>
          </div>)}
        </div>
        {!busy && !filtered.length && !message && <small>{rows.length ? "Совпадений нет" : "Сохранённых паролей пока нет"}</small>}
      </>}
      {!edit && <button class="text-btn" disabled={busy} onClick={() => void run(async () => {
        await invoke("password_reset_exceptions");
        setMessage("Подсказки снова включены для всех сайтов.");
      })}>Сбросить исключения для сайтов</button>}
      <small role="status">{message}</small>
    </div>
  );
}

type EditorProps = {
  account: Account | null;
  busy: boolean;
  cancel: () => void;
  commit: (command: string, args: Record<string, unknown>) => void;
};

function Editor({ account, busy, cancel, commit }: EditorProps) {
  const [site, setSite] = useState(account?.site ?? "");
  const [login, setLogin] = useState(account?.login ?? "");
  const [password, setPassword] = useState("");
  const [visible, setVisible] = useState(false);
  const [saved, setSaved] = useState("");
  const [confirm, setConfirm] = useState(false);
  const [error, setError] = useState("");
  const request = useRef(0);

  function hide() {
    request.current++;
    setVisible(false);
    setSaved("");
  }

  useEffect(() => {
    window.addEventListener("blur", hide);
    return () => { request.current++; window.removeEventListener("blur", hide); };
  }, []);
  useEffect(() => {
    if (!visible) return;
    const timer = window.setTimeout(hide, 15000);
    return () => window.clearTimeout(timer);
  }, [visible]);

  async function reveal() {
    if (visible) return hide();
    if (account && !password) {
      const current = ++request.current;
      try {
        const value = await invoke<string>("password_read", { id: account.id });
        if (current !== request.current) return;
        setSaved(value);
      } catch {
        setError("Не удалось прочитать пароль.");
        return;
      }
    }
    setVisible(true);
  }

  if (confirm && account) return <div>
    <p>Удалить пароль для {account.login} на {account.site}?</p>
    <div class="vault-actions">
      <button class="secondary-btn" disabled={busy} onClick={() => setConfirm(false)}>Отмена</button>
      <button class="secondary-btn" disabled={busy} onClick={() => commit("password_delete", { id: account.id })}>Удалить пароль</button>
    </div>
  </div>;

  return <form autoComplete="off" onSubmit={event => {
    event.preventDefault();
    hide();
    commit("password_save", { id: account?.id ?? null, site, login, password: password || null });
  }}>
    <label>Сайт
      <input class="engine-select" required placeholder="example.com" value={site} spellcheck={false}
        onInput={e => setSite(e.currentTarget.value)} />
    </label>
    <label>Логин
      <input class="engine-select" required value={login} spellcheck={false} onInput={e => setLogin(e.currentTarget.value)} />
    </label>
    <label>{account ? "Новый пароль" : "Пароль"}
      <input class="engine-select" type={visible ? "text" : "password"} required={!account}
        autoComplete="new-password" spellcheck={false} value={saved || password}
        placeholder={account ? "Оставьте пустым, чтобы сохранить текущий" : ""}
        onInput={e => { request.current++; setSaved(""); setPassword(e.currentTarget.value); }} />
    </label>
    <div class="vault-actions">
      <button class="secondary-btn" type="button" disabled={!account && !password} onClick={reveal}>{visible ? "Скрыть" : "Показать"}</button>
      <button class="secondary-btn" type="button" onClick={() => { hide(); setPassword(generate()); }}>Сгенерировать</button>
    </div>
    {error && <small role="alert">{error}</small>}
    <div class="vault-actions">
      {account && <button class="secondary-btn" type="button" disabled={busy} onClick={() => { hide(); setConfirm(true); }}>Удалить</button>}
      <button class="secondary-btn" type="button" disabled={busy} onClick={cancel}>Отмена</button>
      <button class="secondary-btn" type="submit" disabled={busy}>Сохранить</button>
    </div>
  </form>;
}
