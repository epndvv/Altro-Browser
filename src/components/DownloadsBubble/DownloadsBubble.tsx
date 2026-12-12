import {
  clearDownloads,
  downloads,
  downloadsOpen,
  openInNewTab,
  removeDownload,
} from "../../store/app";
import { hostOf, statusOf } from "../../utils/downloads";
import { DownloadActions } from "../ui/DownloadActions";
import { DownloadProgress } from "../ui/DownloadProgress";
import { Icon } from "../ui/Icon";

export function DownloadsBubble() {
  if (!downloadsOpen.value) return null;

  const items = downloads.value.slice().reverse().slice(0, 6);
  const activeCount = downloads.value.filter(
    (item) => item.state === "active" || item.state === "paused",
  ).length;

  const close = () => {
    downloadsOpen.value = false;
  };

  return (
    <div class="downloads-backdrop" onClick={close}>
      <div
        class="downloads-panel"
        role="dialog"
        aria-label="Загрузки"
        onClick={(event) => event.stopPropagation()}
      >
        <div class="downloads-panel-head">
          <strong>Загрузки{activeCount > 0 ? ` · ${activeCount}` : ""}</strong>
          <button
            class="text-btn"
            type="button"
            onClick={() => void clearDownloads()}
            disabled={downloads.value.length === 0}
          >
            Очистить
          </button>
          <button class="icon-btn downloads-close" type="button" aria-label="Закрыть" onClick={close}>
            <Icon name="close" size={13} />
          </button>
        </div>

        {items.length === 0 ? (
          <div class="downloads-empty">
            <Icon name="download" size={22} />
            <span>Загрузок пока нет</span>
          </div>
        ) : (
          <div class="downloads-list">
            {items.map((item) => (
              <div key={item.id} class="download-row">
                <span class={`download-mark is-${item.state}`}>
                  <Icon
                    name={
                      item.state === "completed"
                        ? "check"
                        : item.state === "failed" || item.state === "cancelled"
                          ? "close"
                          : "download"
                    }
                    size={13}
                  />
                </span>
                <div class="download-body">
                  <div class="download-title-row">
                    <strong title={item.fileName}>{item.fileName}</strong>
                    <button
                      class="download-remove"
                      type="button"
                      aria-label="Убрать из списка"
                      onClick={() => void removeDownload(item.id)}
                    >
                      <Icon name="close" size={11} />
                    </button>
                  </div>
                  <small>{hostOf(item.url)}</small>
                  <DownloadProgress item={item} />
                  <span class={`download-status is-${item.state}`}>{statusOf(item)}</span>
                  <DownloadActions item={item} />
                </div>
              </div>
            ))}
          </div>
        )}

        <button
          class="downloads-all"
          type="button"
          onClick={() => {
            close();
            void openInNewTab("altro://downloads");
          }}
        >
          Все загрузки
          <Icon name="arrowRight" size={13} />
        </button>
      </div>
    </div>
  );
}
