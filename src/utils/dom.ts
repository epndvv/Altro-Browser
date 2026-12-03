export function focusOmnibox(): void {
  document.querySelector<HTMLInputElement>("#omnibox")?.focus();
}

/** Копирует адрес вкладки; fallback нужен для WebView2 без Clipboard API. */
export async function copyText(text: string): Promise<void> {
  if (navigator.clipboard?.writeText) {
    try {
      await navigator.clipboard.writeText(text);
      return;
    } catch {
      /* пробуем старый способ ниже */
    }
  }
  const area = document.createElement("textarea");
  area.value = text;
  area.style.position = "fixed";
  area.style.opacity = "0";
  document.body.appendChild(area);
  area.select();
  document.execCommand("copy");
  area.remove();
}
