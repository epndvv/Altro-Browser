import {
  dismissUpdateNotice,
  restartForUpdate,
  updateStatusText,
  updateNoticeOpen,
  updatePhase,
} from "../../updater";
import { Icon } from "../ui/Icon";

/** Уведомление поверх страницы: обновление скачано и ждёт перезапуска. */
export function UpdateNotice() {
  if (!updateNoticeOpen.value) return null;

  const ready = updatePhase.value === "ready";

  return (
    <div class="update-notice" role="status" aria-live="polite">
      <div class="update-notice-text">
        <strong>Обновление Altro</strong>
        <span>{updateStatusText()}</span>
      </div>
      {ready && (
        <button
          class="update-notice-action"
          type="button"
          onClick={() => void restartForUpdate()}
        >
          Установить и перезапустить
        </button>
      )}
      <button
        class="update-notice-close"
        type="button"
        aria-label="Скрыть уведомление"
        onClick={dismissUpdateNotice}
      >
        <Icon name="close" size={12} />
      </button>
    </div>
  );
}
