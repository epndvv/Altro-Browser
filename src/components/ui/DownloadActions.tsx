import { useState } from "preact/hooks";
import type { DownloadEntry } from "../../ipc/bridge";
import {
  cancelDownload,
  deleteDownload,
  openDownload,
  pauseDownload,
  resumeDownload,
  showDownloadInFolder,
} from "../../store/app";
import { ConfirmDialog } from "./ConfirmDialog";
import { Icon } from "./Icon";

/**
 * Действия с загрузкой. Активной можно поставить паузу или отменить её,
 * завершённой — открыть, показать в папке или удалить файл в корзину.
 */
export function DownloadActions({ item }: { item: DownloadEntry }) {
  const [confirmDelete, setConfirmDelete] = useState(false);

  if (item.state === "active" || item.state === "paused") {
    return (
      <div class="download-actions">
        <button
          class="download-open"
          type="button"
          onClick={() => void (item.state === "paused" ? resumeDownload(item.id) : pauseDownload(item.id))}
        >
          {item.state === "paused" ? "Продолжить" : "Пауза"}
        </button>
        <button
          class="download-show is-danger"
          type="button"
          title="Отменить загрузку"
          aria-label="Отменить загрузку"
          onClick={() => void cancelDownload(item.id)}
        >
          <Icon name="close" size={13} />
        </button>
      </div>
    );
  }

  // Прерванную загрузку можно продолжить, если WebView2 это разрешает.
  if (item.state === "failed" && item.canResume) {
    return (
      <div class="download-actions">
        <button class="download-open" type="button" onClick={() => void resumeDownload(item.id)}>
          Продолжить
        </button>
        <button
          class="download-show is-danger"
          type="button"
          title="Отменить загрузку"
          aria-label="Отменить загрузку"
          onClick={() => void cancelDownload(item.id)}
        >
          <Icon name="close" size={13} />
        </button>
      </div>
    );
  }

  if (item.state !== "completed" || !item.path) return null;

  return (
    <>
      <div class="download-actions">
        <button
          class="download-open"
          type="button"
          title={item.path}
          onClick={() => void openDownload(item.id)}
        >
          Открыть
        </button>
        <button
          class="download-show"
          type="button"
          title="Показать в папке"
          aria-label="Показать в папке"
          onClick={() => void showDownloadInFolder(item.id)}
        >
          <Icon name="folder" size={13} />
        </button>
        <button
          class="download-show is-danger"
          type="button"
          title="Удалить с устройства"
          aria-label="Удалить с устройства"
          onClick={() => setConfirmDelete(true)}
        >
          <Icon name="trash" size={13} />
        </button>
      </div>
      {confirmDelete && (
        <ConfirmDialog
          title="Удалить файл?"
          message={`«${item.fileName}» будет перемещён в корзину. Запись останется в списке загрузок.`}
          confirmLabel="Удалить"
          onCancel={() => setConfirmDelete(false)}
          onConfirm={() => {
            setConfirmDelete(false);
            void deleteDownload(item.id);
          }}
        />
      )}
    </>
  );
}
