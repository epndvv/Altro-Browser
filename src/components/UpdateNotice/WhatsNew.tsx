import { useLayoutEffect, useRef } from "preact/hooks";
import { runningVersion, whatsNewOpen } from "../../updater";
import { Icon, type IconName } from "../ui/Icon";

// Update these highlights when preparing each release. Bundled for offline use.
const changes: [IconName, string, string][] = [
  ["shield", "Локальный менеджер паролей", "В настройках можно искать, добавлять и менять пароли. Записи шифруются средствами Windows."],
  ["enter", "Вход на сайты", "После отправки формы Altro предложит сохранить или обновить пароль. При следующем входе выберите логин на панели браузера."],
  ["plus", "Генератор паролей", "При регистрации нажмите «Сгенерировать пароль». Altro подставит его и в поле подтверждения."],
];

export function WhatsNew() {
  const dialog = useRef<HTMLDialogElement>(null);
  useLayoutEffect(() => {
    const element = dialog.current!;
    element.showModal();
    return () => element.close();
  }, []);

  const close = () => { whatsNewOpen.value = false; };
  return (
    <dialog ref={dialog} class="confirm-dialog welcome whats-new" aria-labelledby="changes-title"
      onCancel={event => { event.preventDefault(); close(); }}>
      <h2 class="confirm-title" id="changes-title">Что нового в Altro {runningVersion.value}</h2>
      <ul>
        {changes.map(([icon, title, detail]) => (
          <li key={icon}>
            <Icon name={icon} size={17} />
            <div><strong>{title}</strong><p>{detail}</p></div>
          </li>
        ))}
      </ul>
      <div class="confirm-actions">
        <button type="button" class="confirm-btn transfer" autofocus onClick={close}>Понятно</button>
      </div>
    </dialog>
  );
}
