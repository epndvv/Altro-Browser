import { useLayoutEffect, useRef } from "preact/hooks";
import { runningVersion, whatsNewOpen } from "../../updater";
import { Icon, type IconName } from "../ui/Icon";
// Update these highlights when preparing each release. Bundled for offline use.
const changes: [IconName, string, string][] = [
  ["maximize", "Видео на весь экран", "Вкладки и адресная строка скрываются при просмотре видео. F11 разворачивает браузер на весь экран."],
  ["command", "Горячие клавиши", "F5 обновляет страницу, Ctrl+F5 загружает её без кэша. Полный список сочетаний есть в настройках."],
  ["reload", "Очистка кэша", "В разделе «Данные» можно очистить кэш сайтов, сохранив историю, пароли и файлы cookie."],
  ["shield", "Altro Shield на YouTube", "Браузер скрывает рекламные карточки и нажимает кнопку пропуска, когда она доступна."],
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
