import {
  clearDownloads,
  downloads,
  removeDownload,
} from "../../store/app";
import { hostOf, statusOf, timeOf } from "../../utils/downloads";
import { DownloadActions } from "../ui/DownloadActions";
import { DownloadProgress } from "../ui/DownloadProgress";
import { Icon } from "../ui/Icon";

export function DownloadsPage() {
  const items = downloads.value.slice().reverse();

  return (
    <main class="internal-page">
      <div class="internal-inner">
        <div class="internal-heading">
          <Icon name="download" size={20} />
          <h1>Загрузки</h1>
          {items.length > 0 && (
            <button class="text-btn" type="button" onClick={() => void clearDownloads()}>
              Очистить список
            </button>
          )}
        </div>

        {items.length === 0 ? (
          <div class="empty-state">
            <Icon name="download" size={28} />
            <p>Загрузок пока нет</p>
          </div>
        ) : (
          <div class="downloads-page-list">
            {items.map((item) => (
              <div key={item.id} class="download-page-row">
                <span class={`entry-mark is-${item.state}`}>
                  <Icon name={item.state === "completed" ? "check" : "download"} size={14} />
                </span>
                <div class="entry-text">
                  <strong title={item.fileName}>{item.fileName}</strong>
                  <small>{hostOf(item.url)}</small>
                  <DownloadProgress item={item} />
                  <span class={`download-status is-${item.state}`}>{statusOf(item)}</span>
                  <DownloadActions item={item} />
                  {item.path && <span class="download-path" title={item.path}>{item.path}</span>}
                </div>
                <time>{timeOf(item.finishedAt ?? item.startedAt)}</time>
                <button
                  class="download-remove"
                  type="button"
                  aria-label="Убрать из списка"
                  onClick={() => void removeDownload(item.id)}
                >
                  <Icon name="close" size={12} />
                </button>
              </div>
            ))}
          </div>
        )}
      </div>
    </main>
  );
}
