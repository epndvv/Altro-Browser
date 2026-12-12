import type { Suggestion } from "../ipc/bridge";

/** Адрес в том виде, в котором его удобно дописывать: без схемы и хвостового слэша. */
export function displayTarget(url: string): string {
  if (url.startsWith("altro://")) return url;
  try {
    const parsed = new URL(url);
    const path = parsed.pathname.replace(/\/+$/, "");
    return `${parsed.host}${path}${parsed.search}${parsed.hash}`;
  } catch {
    return url;
  }
}

/**
 * Хвост, который можно дописать к введённому тексту.
 * Пустая строка — подсказка не продолжает ввод (например, совпала только по названию).
 */
export function inlineSuffix(typed: string, suggestion: Suggestion | undefined): string {
  const value = typed.trim();
  if (!suggestion || !value || typed !== value) return "";

  // Если пользователь уже начал со схемы, дописываем полный URL.
  const target = /^[a-z][a-z0-9+.-]*:\/\//i.test(value)
    ? suggestion.url
    : displayTarget(suggestion.url);
  if (target.length <= value.length) return "";
  if (!target.toLowerCase().startsWith(value.toLowerCase())) return "";
  return target.slice(value.length);
}
