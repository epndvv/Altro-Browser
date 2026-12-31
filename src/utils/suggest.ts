import type { Suggestion } from "../ipc/bridge";

/** Адрес в том виде, в котором его удобно дописывать: без схемы и хвостового слэша. */
function displayTarget(url: string): string {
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
 * Пустая строка — полное совпадение. undefined — совпадения с адресом нет.
 */
export function inlineSuffix(typed: string, suggestion: Suggestion | undefined): string | undefined {
  const value = typed.trim();
  if (!suggestion || !value || typed !== value) return undefined;

  // Если пользователь уже начал со схемы, дописываем полный URL.
  const withScheme = /^[a-z][a-z0-9+.-]*:\/\//i.test(value);
  const target = withScheme ? suggestion.url : displayTarget(suggestion.url);
  const prefix = value.toLowerCase();
  if (target.toLowerCase().startsWith(prefix)) return target.slice(value.length);
  if (withScheme) return undefined;

  // Поиск по истории считает www. необязательным префиксом домена.
  const bare = target.replace(/^www\./i, "");
  return bare.toLowerCase().startsWith(prefix) ? bare.slice(value.length) : undefined;
}
