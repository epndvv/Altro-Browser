import type { DownloadEntry } from "../../ipc/bridge";
import { openDownload, showDownloadInFolder } from "../../store/app";
import { Icon } from "./Icon";

/** Кнопки завершённой загрузки — как в Chrome: «Открыть» и «Показать в папке». */
export function DownloadActions({ item }: { item: DownloadEntry }) {
  if (item.state !== "completed" || !item.path) return null;

  return (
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
    </div>
  );
}
