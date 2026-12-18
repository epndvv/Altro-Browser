import type { DownloadEntry } from "../ipc/bridge";

function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} Б`;
  const units = ["КБ", "МБ", "ГБ"];
  let value = bytes / 1024;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${value >= 10 ? value.toFixed(0) : value.toFixed(1)} ${units[unit]}`;
}

export function hostOf(url: string): string {
  try {
    return new URL(url).hostname.replace(/^www\./, "");
  } catch {
    return url;
  }
}

/** Ключ общего кэша иконок: домен без `www.` в нижнем регистре. */
export function faviconKeyOf(url: string): string {
  return hostOf(url).toLowerCase();
}

function formatSpeed(bytesPerSecond: number): string {
  return `${formatBytes(bytesPerSecond)}/с`;
}

export function statusOf(item: DownloadEntry): string {
  if (item.state === "active") {
    const speed = item.speed && item.speed > 0 ? ` · ${formatSpeed(item.speed)}` : "";
    if (item.progress !== null && item.totalBytes) {
      return `${Math.round(item.progress)}% · ${formatBytes(item.receivedBytes)} / ${formatBytes(item.totalBytes)}${speed}`;
    }
    return `${formatBytes(item.receivedBytes)} · Загружается…${speed}`;
  }
  if (item.state === "paused") {
    if (item.totalBytes) {
      return `Пауза · ${formatBytes(item.receivedBytes)} / ${formatBytes(item.totalBytes)}`;
    }
    return `Пауза · ${formatBytes(item.receivedBytes)}`;
  }
  if (item.state === "cancelled") return "Отменено";
  if (item.state === "failed") {
    switch (item.failureReason) {
      case "antivirus": return "Загрузка заблокирована антивирусом";
      case "diskFull": return "Недостаточно места на диске";
      case "accessDenied": return "Нет доступа к файлу";
      case "securityCheck": return "Не удалось проверить безопасность файла";
      case "offline": return "Соединение с сетью потеряно";
      case "timeout": return "Сервер не ответил вовремя";
    }
    return item.canResume ? "Прервано · можно продолжить" : "Не удалось загрузить";
  }
  if (item.deleted) return "Файл удалён с устройства";
  return `Завершено · ${formatBytes(item.receivedBytes)}`;
}

const downloadTime = new Intl.DateTimeFormat("ru-RU", {
  day: "numeric",
  month: "short",
  hour: "2-digit",
  minute: "2-digit",
});

export function timeOf(timestamp: number): string {
  return downloadTime.format(timestamp * 1000);
}
