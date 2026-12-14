interface Props {
  title: string;
  message: string;
  confirmLabel: string;
  onConfirm: () => void;
  onCancel: () => void;
}

/** Небольшое подтверждение поверх страницы: без нативных диалогов. */
export function ConfirmDialog({ title, message, confirmLabel, onConfirm, onCancel }: Props) {
  return (
    <div class="confirm-backdrop" onClick={onCancel}>
      <div
        class="confirm-dialog"
        role="dialog"
        aria-modal="true"
        aria-label={title}
        onClick={(event) => event.stopPropagation()}
      >
        <strong class="confirm-title">{title}</strong>
        <p class="confirm-message">{message}</p>
        <div class="confirm-actions">
          <button class="confirm-btn" type="button" autofocus onClick={onCancel}>
            Отмена
          </button>
          <button class="confirm-btn is-danger" type="button" onClick={onConfirm}>
            {confirmLabel}
          </button>
        </div>
      </div>
    </div>
  );
}
