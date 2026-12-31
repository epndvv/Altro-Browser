import { signal } from "@preact/signals";
import { invoke } from "@tauri-apps/api/core";
import { useEffect, useRef, useState } from "preact/hooks";
import { isDesktop } from "../../ipc/bridge";
import { activeTab, navReload, openInNewTab, settingsSection, shieldOpen } from "../../store/app";
import { Icon } from "../ui/Icon";
import "./shield.css";

const available = isDesktop && /Windows/.test(navigator.userAgent);
const features = [
  ["ads", "Реклама и баннеры", "Реклама"],
  ["trackers", "Трекеры", "Трекеры"],
  ["popups", "Окна без клика", "Окна"],
] as const;
type Feature = typeof features[number][0];
type Status = Record<Feature, boolean> & {
  host: string;
  enabled: boolean;
  counts: Record<Feature, number>;
  versions: number[];
};
type Change = Partial<Record<Feature, boolean>> | { site: { host: string; on: boolean } };

const status = signal<Status | null>(null);
const error = signal("");
const saving = signal(false);
let request = 0;

async function sync(id: string, change?: Change) {
  if (saving.value && change) return;
  const sequence = ++request;
  if (change) saving.value = true;
  try {
    const next = await invoke<Status>("shield_status", { id, change });
    if (sequence !== request || id !== activeTab.value?.id) return false;
    status.value = next;
    if (change || error.value === "Защита недоступна") error.value = "";
    return true;
  } catch {
    if (sequence === request) error.value = change ? "Не удалось сохранить настройку" : "Защита недоступна";
    return false;
  } finally {
    if (change) saving.value = false;
  }
}

export function ShieldButton() {
  const tab = activeTab.value;
  const web = /^https?:\/\//.test(tab?.url ?? "");
  const open = shieldOpen.value;
  useEffect(() => {
    if (!available) return;
    ++request;
    if (!web) shieldOpen.value = false;
    status.value = null;
    error.value = "";
    if (!tab || (!web && tab.url !== "altro://settings")) return;
    void sync(tab.id);
  }, [tab?.id, tab?.url, tab?.loading]);
  useEffect(() => {
    if (!open || !tab || !available) return;
    const refresh = () => { if (!saving.value) void sync(tab.id); };
    refresh();
    const timer = window.setInterval(refresh, 1000);
    return () => clearInterval(timer);
  }, [tab?.id, open]);
  if (!available || !web) return null;
  const s = status.value;
  const off = s && (!s.enabled || !features.some(([name]) => s[name]));
  return (
    <button class={'icon-btn shield-button' + (open ? ' is-on' : '')} type="button"
      title={off ? "Altro Shield выключен" : "Altro Shield"} aria-label="Altro Shield"
      aria-expanded={open} aria-haspopup="dialog" onClick={() => (shieldOpen.value = !open)}>
      <Icon name={off ? "shieldOff" : "shield"} size={17} />
    </button>
  );
}

function Switch({ label, checked, onChange }: { label: string; checked: boolean; onChange: () => void }) {
  return (
    <button type="button" class="shield-switch" role="switch" aria-label={label}
      aria-checked={checked} disabled={saving.value} onClick={onChange} />
  );
}

function Options({ change }: { change: (value: Change) => void }) {
  const s = status.value;
  return s && <>{features.map(([name, label]) => (
    <div key={name} class="settings-row">
      <span><strong>{label}</strong></span>
      <Switch label={label} checked={s[name]} onChange={() => change({ [name]: !s[name] })} />
    </div>
  ))}</>;
}

function close() { shieldOpen.value = false; }

export function ShieldMenu() {
  const tab = activeTab.value;
  const s = status.value;
  const [changed, setChanged] = useState(false);
  const closeButton = useRef<HTMLButtonElement>(null);
  useEffect(() => { closeButton.current?.focus(); }, []);
  if (!tab) return null;
  const change = async (value: Change) => {
    if (await sync(tab.id, value)) setChanged(true);
  };
  return (
    <div class="downloads-backdrop" onClick={close}>
      <div class="downloads-panel shield-panel" role="dialog" aria-label="Altro Shield"
        onClick={(event) => event.stopPropagation()}>
        <div class="downloads-panel-head">
          <Icon name="shield" /><strong>Altro Shield</strong>
          <button ref={closeButton} class="icon-btn downloads-close" type="button" aria-label="Закрыть" onClick={close}>
            <Icon name="close" size={13} />
          </button>
        </div>
        {s?.host ? (
          <div class="shield-content">
            <div class="settings-row">
              <span>
                <strong title={s.host}>{s.host}</strong>
                <small>{!s.enabled ? "Защита сайта выключена" : features.some(([key]) => s[key])
                  ? "Защита сайта включена" : "Все фильтры выключены"}{tab.private && " · до закрытия вкладки"}</small>
              </span>
              <Switch label="Защита сайта" checked={s.enabled}
                onChange={() => void change({ site: { host: s.host, on: !s.enabled } })} />
            </div>
            <div class="shield-stats" aria-label="Заблокировано на странице">
              {features.map(([key, , label]) => (
                <div key={key}><strong>{s.counts[key]}</strong>{label}</div>
              ))}
            </div>
            <div class="shield-caption">Блокировать на всех сайтах</div>
            <Options change={change} />
            {changed && <button class="secondary-btn shield-reload" type="button" onClick={() => {
              close();
              void navReload(tab.id);
            }}>Обновить страницу для применения</button>}
          </div>
        ) : !error.value && <div class="shield-message">{s ? "Защита страницы недоступна" : "Проверка защиты…"}</div>}
        {error.value && <div class="shield-message" role="alert">{error.value}</div>}
        <button class="downloads-all" type="button" onClick={() => {
          close();
          settingsSection.value = "shield";
          void openInNewTab("altro://settings");
        }}>Настройки защиты <Icon name="arrowRight" size={13} /></button>
      </div>
    </div>
  );
}

function date(version: number) {
  const text = String(version);
  return text.slice(6, 8) + "." + text.slice(4, 6) + "." + text.slice(0, 4);
}

export function ShieldSettings() {
  const tab = activeTab.value;
  if (!available || !tab) return null;
  const versions = status.value?.versions;
  return (
    <section class="settings-section">
      <h2>Altro Shield</h2>
      <Options change={(value) => void sync(tab.id, value)} />
      {error.value && <p role="alert">{error.value}</p>}
      <p class="settings-about">Изменения действуют при следующей загрузке страницы.
        Чтобы отключить защиту для отдельного сайта, нажмите на щит рядом с адресом.</p>
      <div class="settings-row"><span>
        <strong>Фильтры обновляются автоматически раз в сутки</strong>
        {versions && <small>{["EasyList", "RU AdList", "EasyPrivacy"].map((name, i) =>
          name + " · " + date(versions[i])).join("   /   ")}</small>}
      </span></div>
      <details class="shield-credits">
        <summary>Источники и лицензии</summary>
        <p>EasyList и EasyPrivacy — The EasyList authors (https://easylist.to/), CC BY-SA 3.0
          (https://creativecommons.org/licenses/by-sa/3.0/).</p>
        <p>RU AdList — Akuma, Lain_13, dimisa и участники проекта (https://forums.lanik.us/viewforum.php?f=102),
          CC BY 3.0 (https://creativecommons.org/licenses/by/3.0/).</p>
        <p>Правила скомпилированы для Altro с помощью adblock-rust (https://github.com/brave/adblock-rust, MPL 2.0).</p>
      </details>
    </section>
  );
}
