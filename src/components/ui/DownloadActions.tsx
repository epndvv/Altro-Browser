import { useState } from "preact/hooks";
import { ipc, type DownloadEntry } from "../../ipc/bridge";
import {
  cancelDownload,
  deleteDownload,
  openDownload,
  openInNewTab,
  pauseDownload,
  removeDownload,
  resumeDownload,
  showDownloadInFolder,
  tabs,
} from "../../store/app";
import { ConfirmDialog } from "./ConfirmDialog";
import { Icon } from "./Icon";

/**
 * Действия с загрузкой. Активной можно поставить паузу или отменить её,
 * завершённой — открыть, показать в папке или удалить файл в корзину.
 */
export function DownloadActions({ item }: { item: DownloadEntry }) {
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  if (item.state === "failed" && item.failureReason === "antivirus") {
    const url = URL.canParse(item.url) ? new URL(item.url) : null;
    const retryable = url && ["http:", "https:"].includes(url.protocol) && !url.username && !url.password;
    async function run(action: () => Promise<void>, failure: string) {
      if (busy) return;
      setBusy(true);
      setError("");
      try {
        await action();
      } catch {
        setError(failure);
      } finally {
        setBusy(false);
      }
    }

    return (
      <>
        <span class="download-status">Файл может представлять угрозу для компьютера.</span>
        <div class="download-actions download-blocked-actions">
          {retryable && (
            <button class="download-open" type="button" disabled={busy}
              title="Открыть ссылку заново. Антивирус снова проверит файл."
              onClick={() => void run(() => {
                const source = tabs.peek().find((tab) => tab.id === item.tabId);
                return openInNewTab(url.href, source ? !!source.private : true);
              }, "Не удалось открыть ссылку. Повторите загрузку с сайта.")}>
              Повторить загрузку
            </button>
          )}
          <button class="download-open" type="button" disabled={busy}
            title="Открыть журнал защиты Windows"
            onClick={() => void run(() => ipc.openProtectionHistory(), "Не удалось открыть журнал защиты Windows.")}>
            Подробнее
          </button>
          <button class="download-show is-danger" type="button" disabled={busy}
            title="Удалить из списка" aria-label="Удалить из списка"
            onClick={() => void run(() => removeDownload(item.id), "Не удалось удалить запись.")}>
            <Icon name="trash" size={13} />
          </button>
        </div>
        {!retryable && <span class="download-status">Повторите загрузку с исходного сайта.</span>}
        {error && <span role="alert" class="download-status is-failed">{error}</span>}
      </>
    );
  }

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
