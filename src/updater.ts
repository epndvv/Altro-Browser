import { signal } from "@preact/signals";
import { getVersion } from "@tauri-apps/api/app";
import { invoke } from "@tauri-apps/api/core";
import { check, type Update } from "@tauri-apps/plugin-updater";
import { isDesktop } from "./ipc/bridge";

type Phase = "idle" | "checking" | "downloading" | "ready" | "installing" | "installed" | "current" | "error";
export const updatePhase = signal<Phase>("idle");
const updateVersion = signal("");
export const runningVersion = signal("");
const updateError = signal("");
export const updateNoticeOpen = signal(false);
export const whatsNewOpen = signal(false);
let verified: Update | undefined;
let inFlight: Promise<void> | undefined;
const pendingKey = "altro.update.expected";
const lastVersionKey = "altro.update.lastVersion";

// The updater sets expected before restart. Manual installations only
// have the previous version, and a fresh profile has neither.
export function shouldShowChanges(version: string, previous: string | null, expected: string | null) {
  if (expected) return expected === version;
  if (!previous || !/^\d+\.\d+\.\d+$/.test(previous)) return false;
  const old = previous.split(".").map(Number);
  const current = version.split(".").map(Number);
  const changed = current.findIndex((part, i) => part !== old[i]);
  return changed >= 0 && current[changed] > old[changed];
}

function record(stage: string, code: string) {
  return invoke("update_diagnostic", { stage, code, version: updateVersion.value }).catch(() => {});
}

export function updateStatusText(): string {
  switch (updatePhase.value) {
    case "checking": return "Проверяем обновления…";
    case "downloading": return `Скачиваем и проверяем версию ${updateVersion.value}…`;
    case "ready": return `Пакет ${updateVersion.value} скачан, подпись проверена.`;
    case "installing": return "Сохраняем вкладки и перезапускаем браузер для обновления…";
    case "installed": return `Запущена обновлённая версия ${runningVersion.value}.`;
    case "current": return "У вас последняя версия";
    case "error": return updateError.value;
    default: return "Обновления проверяются автоматически";
  }
}

function failed(stage: string, error: unknown) {
  const reason = String(error);
  let code = "installer";
  if (/signature|signed|pubkey|minisign|base64/i.test(reason)) code = "signature";
  else if (/target|channel|package|platform/i.test(reason)) code = "package";
  else if (stage === "check") code = "feed";
  else if (stage === "download") code = "transfer";
  const message: Record<string, string> = {
    signature: "Подпись или версия пакета не подтверждена. Установка остановлена.",
    package: "В релизе нет подходящего пакета для этой установки.",
    feed: "Не удалось получить описание релиза. Проверьте подключение и повторите проверку.",
    transfer: "Не удалось полностью скачать и проверить пакет. Повторите проверку.",
    installer: "Не удалось начать установку. Проверьте свободное место, права и повторите попытку.",
  };
  updateError.value = message[code];
  updatePhase.value = "error";
  void record(stage, code);
}

export function dismissUpdateNotice() { updateNoticeOpen.value = false; }

export function checkForUpdates({ automatic = false } = {}): Promise<void> {
  if (!isDesktop || updatePhase.value === "installing") return Promise.resolve();
  if (inFlight) return inFlight;
  if (verified) {
    if (!automatic) updateNoticeOpen.value = true;
    return Promise.resolve();
  }
  updatePhase.value = "checking";
  inFlight = (async () => {
    let update: Update | null = null;
    let stage = "check";
    try {
      const target = await invoke<string>("update_target");
      update = await check({ target, timeout: 20000 });
      if (!update) { updatePhase.value = "current"; return; }
      // Require a static, channel-specific release entry (no universal EXE).
      const platforms = update.rawJson.platforms as Record<string, { url?: string; signature?: string }> | undefined;
      const asset = platforms?.[target];
      if ("url" in update.rawJson || "signature" in update.rawJson ||
          !asset?.signature || !asset.url || new URL(asset.url).protocol !== "https:") throw Error("package");
      updateVersion.value = update.version;
      stage = "download";
      updatePhase.value = "downloading";
      await update.download(undefined, { timeout: 180000 });
      verified = update;
      update = null;
      updatePhase.value = "ready";
      updateNoticeOpen.value = true;
      void record(stage, "verified");
    } catch (error) {
      failed(stage, error);
    } finally {
      await update?.close().catch(() => {});
      inFlight = undefined;
    }
  })();
  return inFlight;
}

export async function restartForUpdate() {
  if (!verified || updatePhase.value === "installing") return;
  updatePhase.value = "installing";
  try {
    await invoke("prepare_update");
    localStorage.setItem(pendingKey, verified.version);
    await record("install", "requested");
    await verified.install({ restartAfterInstall: true });
  } catch (error) {
    await verified.close().catch(() => {});
    verified = undefined;
    failed("install", error);
    localStorage.removeItem(pendingKey);
  }
}

export function startUpdateChecks(): () => void {
  if (!isDesktop) return () => {};
  void getVersion().then(version => {
    runningVersion.value = version;
    const expected = localStorage.getItem(pendingKey);
    const previous = localStorage.getItem(lastVersionKey);
    whatsNewOpen.value = shouldShowChanges(version, previous, expected);
    localStorage.setItem(lastVersionKey, version);
    if (!expected) return;
    localStorage.removeItem(pendingKey);
    updateVersion.value = expected;
    const matches = version === expected;
    updatePhase.value = matches ? "installed" : "error";
    if (!matches) updateError.value = `Установка не подтверждена: запущена ${version}, ожидалась ${expected}. Повторите проверку.`;
    updateNoticeOpen.value = !matches;
    void record("restart", matches ? "confirmed" : "version-mismatch");
  }).catch(() => void record("restart", "unavailable"));
  const auto = () => { if (!updateNoticeOpen.value) void checkForUpdates({ automatic: true }); };
  const initial = window.setTimeout(auto, 3000);
  const timer = window.setInterval(auto, 4 * 60 * 60 * 1000);
  return () => { window.clearTimeout(initial); window.clearInterval(timer); };
}
