import { activeTab, canBack, canForward, navBack, navForward, navReload, navStop } from "../../store/app";
import { Icon } from "../ui/Icon";

export function NavBar() {
  const loading = activeTab.value?.loading;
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
        title={loading ? "Остановить загрузку · Esc" : "Обновить · Ctrl+R"}
        aria-label={loading ? "Остановить загрузку" : "Обновить"}
        onClick={() => void (loading ? navStop() : navReload())}
      >
        <Icon name={loading ? "close" : "reload"} size={loading ? 18 : 15} />
      </button>
    </div>
  );
}
