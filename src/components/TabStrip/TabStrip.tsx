import { computed } from "@preact/signals";
import { memo } from "preact/compat";
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import appIcon from "../../../app-icon-128.png";
import type { TabMeta } from "../../ipc/bridge";
import {
  activeTabId,
  addTab,
  closeTab,
  downloadsOpen,
  menuOpen,
  moveTab,
  paletteOpen,
  selectTab,
  tabMenu,
  tabs,
} from "../../store/app";
import { Icon } from "../ui/Icon";
import { Favicon } from "../ui/Favicon";

/** Совпадает с --dur в app.css: столько живёт анимация закрытия. */
const CLOSE_MS = 140;
/** Перетаскивание начинается только после такого сдвига, чтобы клик оставался кликом. */
const DRAG_START_PX = 5;
/** Соседние вкладки расступаются за это же время. */
const DRAG_SETTLE_MS = 150;
/** Клик, пришедший сразу после перетаскивания, не должен выбирать вкладку. */
const DRAG_CLICK_GUARD_MS = 250;

function prefersReducedMotion(): boolean {
  return window.matchMedia("(prefers-reduced-motion: reduce)").matches;
}

// Изменение заголовка или иконки не меняет порядок и ширину вкладок.
const tabLayout = computed(() => JSON.stringify(tabs.value.map(({ id, pinned }) => [id, pinned])));

/** Первая буква хоста, если у сайта нет иконки. */
function tabMark(tab: TabMeta): string {
  try {
    const host = new URL(tab.url).hostname.replace(/^www\./, "");
    return host.charAt(0).toUpperCase() || "?";
  } catch {
    return "?";
  }
}

interface TabSlot {
  index: number;
  left: number;
  element: HTMLDivElement;
}

interface DragState {
  id: string;
  pointerId: number;
  element: HTMLDivElement;
  strip: HTMLDivElement;
  startX: number;
  startY: number;
  vertical: boolean;
  layout?: {
    slots: TabSlot[];
    origin: TabSlot;
    target: TabSlot;
    shift: number;
    minLeft: number;
    maxLeft: number;
  };
}

export function TabStrip({vertical = false}: {vertical?: boolean}) {
  const openMenu = useCallback((event: MouseEvent, tab: TabMeta) => {
    event.preventDefault();
    event.stopPropagation();
    const rect = document.querySelector(".app")?.getBoundingClientRect();
    menuOpen.value = false;
    paletteOpen.value = false;
    downloadsOpen.value = false;
    tabMenu.value = {
      tabId: tab.id,
      x: event.clientX - (rect?.left ?? 0),
      y: event.clientY - (rect?.top ?? 0),
    };
  }, []);

  const stripRef = useRef<HTMLDivElement>(null);
  const tabRefs = useRef(new Map<string, HTMLDivElement>());
  const positions = useRef(new Map<string, number>());
  const closeTimers = useRef(new Map<string, number>());
  const previousActive = useRef(activeTabId.value);
  const dragRef = useRef<DragState | null>(null);
  const settleTimer = useRef<number | null>(null);
  const settlingRef = useRef(false);
  const finishingRef = useRef(false);
  const dragClickGuard = useRef(0);
  const [narrow, setNarrow] = useState<Set<string>>(() => new Set());
  const [closing, setClosing] = useState<Set<string>>(() => new Set());

  /** Снимает все inline-стили перетаскивания и возвращает обычные transition. */
  const clearDragVisuals = () => {
    settlingRef.current = false;
    finishingRef.current = false;
    tabRefs.current.forEach((element) => {
      element.style.transition = "";
      element.style.transform = "";
      element.classList.remove("is-dragging", "is-settling");
    });
    stripRef.current?.classList.remove("is-sorting");
    document.body.classList.remove("tab-dragging");
  };

  const beginDragCandidate = useCallback((event: PointerEvent, tab: TabMeta) => {
    if (event.button !== 0 || settlingRef.current || dragRef.current) return;
    if ((event.target as HTMLElement | null)?.closest(".tab-close")) return;

    const element = tabRefs.current.get(tab.id);
    const strip = stripRef.current;
    if (!element || !strip) return;

    dragRef.current = {
      id: tab.id,
      pointerId: event.pointerId,
      element,
      strip,
      startX: event.clientX,
      startY: event.clientY,
      vertical,
    };
  }, [vertical]);

  /** Доводит вкладку до новой позиции и только потом меняет порядок в состоянии. */
  const settleDrag = (drag: DragState, canceled: boolean) => {
    dragRef.current = null;
    try {
      if (drag.element.hasPointerCapture(drag.pointerId)) {
        drag.element.releasePointerCapture(drag.pointerId);
      }
    } catch {
      /* pointer уже отпущен */
    }
    if (!drag.layout) return;
    const { origin, slots } = drag.layout;
    const target = canceled ? origin : drag.layout.target;
    const finalDx = target.left - origin.left;

    dragClickGuard.current = performance.now() + DRAG_CLICK_GUARD_MS;
    settlingRef.current = true;
    drag.element.classList.remove("is-dragging");
    drag.element.classList.add("is-settling");
    drag.element.style.transition = `transform ${DRAG_SETTLE_MS}ms var(--ease)`;
    drag.element.style.transform = `translate${drag.vertical ? "Y" : "X"}(${finalDx}px)`;

    if (canceled) {
      for (const slot of slots) {
        if (slot !== origin) slot.element.style.transform = "";
      }
    }

    const complete = () => {
      if (target === origin) {
        clearDragVisuals();
        return;
      }
      // Разметка переставится, а layout-effect снимет transform до отрисовки —
      // поэтому вкладка не прыгает из-под курсора в старую позицию.
      finishingRef.current = true;
      void moveTab(drag.id, target.index).catch((error) => {
        console.error("Не удалось переставить вкладку", error);
        clearDragVisuals();
      });
    };

    if (prefersReducedMotion()) complete();
    else {
      if (settleTimer.current !== null) window.clearTimeout(settleTimer.current);
      settleTimer.current = window.setTimeout(() => {
        settleTimer.current = null;
        complete();
      }, DRAG_SETTLE_MS);
    }
  };

  /** Глобальные pointer-события: перетаскивание продолжается и за пределами вкладки. */
  useEffect(() => {
    const onPointerMove = (event: PointerEvent) => {
      const drag = dragRef.current;
      if (!drag || event.pointerId !== drag.pointerId) return;

      const dx = event.clientX - drag.startX;
      const dy = event.clientY - drag.startY;

      if (!drag.layout) {
        if (Math.hypot(dx, dy) < DRAG_START_PX) return;
        // Считываем геометрию один раз за перетаскивание и ни разу при обычном клике.
        const list = tabs.value;
        const pinned = list.find((tab) => tab.id === drag.id)?.pinned;
        const slots: TabSlot[] = [];
        list.forEach((tab, index) => {
          if (tab.pinned !== pinned) return;
          const element = tabRefs.current.get(tab.id);
          if (element) { const rect = element.getBoundingClientRect(); slots.push({ index, left: drag.vertical ? rect.top : rect.left, element }); }
        });
        const origin = slots.find((slot) => slot.element === drag.element);
        if (!origin) return;
        const style = getComputedStyle(drag.strip);
        const gap = Number.parseFloat(drag.vertical ? style.rowGap : style.columnGap) || 0;
        const lefts = slots.map((slot) => slot.left);
        drag.layout = {
          slots, origin, target: origin, shift: (drag.vertical ? drag.element.getBoundingClientRect().height : drag.element.getBoundingClientRect().width) + gap,
          minLeft: Math.min(...lefts), maxLeft: Math.max(...lefts),
        };
        dragClickGuard.current = performance.now() + DRAG_CLICK_GUARD_MS;
        try {
          drag.element.setPointerCapture(event.pointerId);
        } catch {
          /* WebView2 мог уже отпустить pointer. */
        }
        drag.element.classList.add("is-dragging");
        drag.strip.classList.add("is-sorting");
        document.body.classList.add("tab-dragging");
        drag.element.style.transition = "none";
      }
      if (event.cancelable) event.preventDefault();

      const { slots, origin, shift, minLeft, maxLeft } = drag.layout;
      const left = Math.min(Math.max(origin.left + (drag.vertical ? dy : dx), minLeft), maxLeft);
      drag.element.style.transform = `translate${drag.vertical ? "Y" : "X"}(${left - origin.left}px)`;

      // Ближайший слот и есть новая позиция: так крайняя вкладка доезжает
      // до самого края панели, а не останавливается на полпути.
      let target = origin;
      let best = Number.POSITIVE_INFINITY;
      for (const slot of slots) {
        const distance = Math.abs(slot.left - left);
        if (distance < best) {
          best = distance;
          target = slot;
        }
      }
      if (drag.layout.target === target) return;
      drag.layout.target = target;
      for (const { index, element } of slots) {
        if (index === origin.index) continue;
        let offset = 0;
        if (index > origin.index && index <= target.index) offset = -shift;
        if (index < origin.index && index >= target.index) offset = shift;
        element.style.transform = offset ? `translate${drag.vertical ? "Y" : "X"}(${offset}px)` : "";
      }
    };

    // Захват может пропасть без pointerup (например, вкладку убрал хром):
    // тогда перетаскивание аккуратно отменяется.
    const onPointerEnd = (event: PointerEvent) => {
      const drag = dragRef.current;
      if (!drag || event.pointerId !== drag.pointerId) return;
      settleDrag(drag, event.type !== "pointerup");
    };

    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      const drag = dragRef.current;
      if (!drag?.layout) return;
      event.preventDefault();
      event.stopPropagation();
      settleDrag(drag, true);
    };

    window.addEventListener("pointermove", onPointerMove);
    window.addEventListener("pointerup", onPointerEnd);
    window.addEventListener("pointercancel", onPointerEnd);
    window.addEventListener("lostpointercapture", onPointerEnd);
    window.addEventListener("keydown", onKeyDown, true);
    return () => {
      window.removeEventListener("pointermove", onPointerMove);
      window.removeEventListener("pointerup", onPointerEnd);
      window.removeEventListener("pointercancel", onPointerEnd);
      window.removeEventListener("lostpointercapture", onPointerEnd);
      window.removeEventListener("keydown", onKeyDown, true);
      if (settleTimer.current !== null) {
        window.clearTimeout(settleTimer.current);
        settleTimer.current = null;
      }
      clearDragVisuals();
    };
    // Обработчики работают только с refs; пересоздавать их на каждый рендер не нужно.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  /** Сначала fade-out вкладки, потом реальное закрытие. */
  const requestClose = useCallback((id: string) => {
    if (prefersReducedMotion()) {
      void closeTab(id);
      return;
    }
    if (closeTimers.current.has(id)) return;
    setClosing((previous) => {
      const next = new Set(previous);
      next.add(id);
      return next;
    });
    const timer = window.setTimeout(() => {
      closeTimers.current.delete(id);
      void closeTab(id);
    }, CLOSE_MS);
    closeTimers.current.set(id, timer);
  }, []);

  useEffect(() => {
    const timers = closeTimers.current;
    return () => {
      timers.forEach((timer) => clearTimeout(timer));
      timers.clear();
    };
  }, []);

  /** FLIP: соседние вкладки плавно доезжают до новых мест при добавлении и закрытии. */
  useLayoutEffect(() => {
    const current = new Map<string, number>();
    tabRefs.current.forEach((element, id) => current.set(id, vertical ? element.offsetTop : element.offsetLeft));
    const previous = positions.current;
    positions.current = current;

    // Снимаем отметку закрытия с вкладок, которых уже нет в списке.
    setClosing((prev) => {
      if (!prev.size) return prev;
      const next = new Set<string>();
      prev.forEach((id) => {
        if (current.has(id)) next.add(id);
      });
      return next.size === prev.size ? prev : next;
    });

    // Перестановка после drop уже анимирована вручную: FLIP здесь не нужен.
    if (finishingRef.current) {
      clearDragVisuals();
      return;
    }

    const reduce = prefersReducedMotion();
    const moved: HTMLDivElement[] = [];
    if (previous.size !== current.size && !reduce) {
      tabRefs.current.forEach((element, id) => {
        const before = previous.get(id);
        const after = current.get(id);
        if (before === undefined || after === undefined) return;
        const delta = before - after;
        if (Math.abs(delta) < 0.5) return;
        element.style.transition = "none";
        element.style.transform = `translate${vertical ? "Y" : "X"}(${delta}px)`;
        moved.push(element);
      });
    }

    if (!moved.length) return;

    // Два кадра: фиксируем сдвиг, затем отпускаем transform с transition.
    let innerFrame: number | null = null;
    const outerFrame = requestAnimationFrame(() => {
      innerFrame = requestAnimationFrame(() => {
        moved.forEach((element) => {
          element.style.transition = "";
          element.style.transform = "";
        });
      });
    });
    return () => {
      cancelAnimationFrame(outerFrame);
      if (innerFrame !== null) cancelAnimationFrame(innerFrame);
    };
  }, [tabLayout.value, vertical]);

  // При выборе вкладки фон меняется сразу, без фейда.
  useLayoutEffect(() => {
    if (previousActive.current === activeTabId.value) return;
    const previous = previousActive.current;
    const current = activeTabId.value;
    previousActive.current = current;
    const before = previous ? tabRefs.current.get(previous) : undefined;
    const after = current ? tabRefs.current.get(current) : undefined;
    before?.classList.add("no-color-transition");
    after?.classList.add("no-color-transition");
    const clear = () => {
      before?.classList.remove("no-color-transition");
      after?.classList.remove("no-color-transition");
    };
    const frame = requestAnimationFrame(clear);
    return () => { cancelAnimationFrame(frame); clear(); };
  }, [activeTabId.value]);

  const scrollActiveIntoView = () => {
    const strip = stripRef.current;
    const id = activeTabId.value;
    const element = id ? tabRefs.current.get(id) : undefined;
    if (!strip || !element) return;
    const stripRect = strip.getBoundingClientRect();
    const tabRect = element.getBoundingClientRect();
    if (vertical) {
      if (tabRect.top < stripRect.top) strip.scrollTop -= stripRect.top - tabRect.top + 8;
      else if (tabRect.bottom > stripRect.bottom) strip.scrollTop += tabRect.bottom - stripRect.bottom + 8;
      return;
    }
    if (tabRect.left < stripRect.left) {
      strip.scrollLeft -= stripRect.left - tabRect.left + 8;
    } else if (tabRect.right > stripRect.right) {
      strip.scrollLeft += tabRect.right - stripRect.right + 8;
    }
  };

  useEffect(() => {
    const strip = stripRef.current;
    if (!strip) return;
    const onWheel = (event: WheelEvent) => {
      if (vertical || strip.scrollWidth <= strip.clientWidth) return;
      const delta =
        Math.abs(event.deltaX) > Math.abs(event.deltaY) ? event.deltaX : event.deltaY;
      if (!delta) return;
      event.preventDefault();
      strip.scrollLeft += delta;
    };
    strip.addEventListener("wheel", onWheel, { passive: false });
    return () => strip.removeEventListener("wheel", onWheel);
  }, []);

  useEffect(() => {
    const measure = () => {
      const next = new Set<string>();
      tabRefs.current.forEach((element, id) => {
        if (!vertical && element.offsetWidth <= 84) next.add(id);
      });
      setNarrow((previous) => {
        if (previous.size === next.size && [...next].every((id) => previous.has(id))) {
          return previous;
        }
        return next;
      });
      scrollActiveIntoView();
    };
    const observer = new ResizeObserver(measure);
    if (stripRef.current) observer.observe(stripRef.current);
    tabRefs.current.forEach((element) => observer.observe(element));
    measure();
    return () => observer.disconnect();
  }, [tabLayout.value]);

  useEffect(() => {
    const frame = requestAnimationFrame(scrollActiveIntoView);
    return () => cancelAnimationFrame(frame);
  }, [activeTabId.value, tabs.value.length]);

  return (
    <>
      <div class="tabstrip" ref={stripRef} role="tablist" aria-orientation={vertical ? "vertical" : "horizontal"} aria-label="Вкладки">
        {tabs.value.map((tab) => (
          <TabButton key={tab.id} tab={tab} isActive={tab.id === activeTabId.value}
            vertical={vertical} isNarrow={narrow.has(tab.id) && !tab.pinned} isClosing={closing.has(tab.id)}
            tabRefs={tabRefs} dragClickGuard={dragClickGuard} openMenu={openMenu}
            beginDragCandidate={beginDragCandidate} requestClose={requestClose} />
        ))}
      </div>

      <button
        class="tab-add"
        type="button"
        title="Новая вкладка · Ctrl+T"
        aria-label="Новая вкладка"
        onClick={() => void addTab()}
      >
        <Icon name="plus" size={15} />
      </button>
    </>
  );
}

interface TabButtonProps {
  tab: TabMeta;
  isActive: boolean;
  vertical: boolean;
  isNarrow: boolean;
  isClosing: boolean;
  tabRefs: { current: Map<string, HTMLDivElement> };
  dragClickGuard: { current: number };
  openMenu: (event: MouseEvent, tab: TabMeta) => void;
  beginDragCandidate: (event: PointerEvent, tab: TabMeta) => void;
  requestClose: (id: string) => void;
}

const TabButton = memo(function TabButton({
  tab, isActive, vertical, isNarrow, isClosing, tabRefs, dragClickGuard, openMenu, beginDragCandidate, requestClose,
}: TabButtonProps) {
  return (
    <div
      ref={(element) => {
        if (element) tabRefs.current.set(tab.id, element);
        else tabRefs.current.delete(tab.id);
      }}
      class={`tab${isActive ? " is-active" : ""}${tab.loading ? " is-loading" : ""}${tab.pinned ? " is-pinned" : ""}${isNarrow ? " is-narrow" : ""}${tab.private ? " is-private" : ""}${isClosing ? " is-closing" : ""}`}
      role="tab"
      aria-selected={isActive}
      aria-busy={tab.loading}
      tabIndex={0}
      title={`${tab.private ? "Приватная вкладка · " : ""}${tab.title} — ${tab.url}`}
      onClick={() => {
        if (performance.now() < dragClickGuard.current) return;
        void selectTab(tab.id);
      }}
      onContextMenu={(event) => openMenu(event, tab)}
      onPointerDown={(event) => beginDragCandidate(event, tab)}
      onMouseDown={(event) => {
        // Средняя кнопка в WebView2 включает автопрокрутку.
        if (event.button === 1) event.preventDefault();
      }}
      onAuxClick={(event) => {
        if (event.button !== 1) return;
        event.preventDefault();
        if (!tab.pinned) requestClose(tab.id);
      }}
      onKeyDown={(event) => {
        if (event.key === "Enter" || event.key === " ") {
          event.preventDefault();
          void selectTab(tab.id);
        }
      }}
    >
      <span class="tab-favicon" aria-hidden="true">
        {tab.loading ? (
          <svg class="tab-spinner" viewBox="0 0 16 16" width="16" height="16" fill="none">
            <circle cx="8" cy="8" r="6" stroke="currentColor" stroke-width="2"
              stroke-linecap="round" stroke-dasharray="26 12" />
          </svg>
        ) : tab.url === "altro://history" ? (
          <Icon name="history" />
        ) : tab.url === "altro://downloads" ? (
          <Icon name="download" />
        ) : tab.url.startsWith("altro://") ? (
          <Favicon src={appIcon} fallback="A" />
        ) : (
          <Favicon src={tab.favicon} fallback={tabMark(tab)} />
        )}
      </span>
      {(!tab.pinned || vertical) && <span class="tab-title">{tab.title}</span>}
      {!tab.pinned && (
        <button
          class="tab-close"
          type="button"
          aria-label={`Закрыть вкладку «${tab.title}»`}
          onClick={(event) => {
            event.stopPropagation();
            requestClose(tab.id);
          }}
        >
          <Icon name="close" size={12} />
        </button>
      )}
    </div>
  );
});
