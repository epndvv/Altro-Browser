import { canBack, canForward, navBack, navForward, navReload } from "../../store/app";
import { Icon } from "../ui/Icon";

export function NavBar() {
  return (
    <div class="navbar" aria-label="Навигация">
      <button
        class="icon-btn"
        type="button"
        title="Назад · Alt+←"
        aria-label="Назад"
        disabled={!canBack.value}
        onClick={() => void navBack()}
      >
        <Icon name="arrowLeft" size={16} />
      </button>
      <button
        class="icon-btn"
        type="button"
        title="Вперёд · Alt+→"
        aria-label="Вперёд"
        disabled={!canForward.value}
        onClick={() => void navForward()}
      >
        <Icon name="arrowRight" size={16} />
      </button>
      <button
        class="icon-btn"
        type="button"
        title="Обновить · Ctrl+R"
        aria-label="Обновить"
        onClick={() => void navReload()}
      >
        <Icon name="reload" size={15} />
      </button>
    </div>
  );
}
