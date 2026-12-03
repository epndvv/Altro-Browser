import type { DownloadEntry } from "../../ipc/bridge";

/** Полоса загрузки: точная ширина, если WebView2 прислал Content-Length. */
export function DownloadProgress({ item }: { item: DownloadEntry }) {
  const exact = item.totalBytes !== null && item.totalBytes > 0;

  return (
    <div class="download-progress-track">
      <div
        class={`download-progress-bar is-${item.state}${exact ? " has-progress" : ""}`}
        style={exact ? { width: `${Math.max(0, Math.min(100, item.progress ?? 0))}%` } : undefined}
      />
    </div>
  );
}
