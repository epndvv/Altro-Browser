import { computed } from "@preact/signals";
import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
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

interface DragState {
  id: string;
  pointerId: number;
  element: HTMLDivElement;
  strip: HTMLDivElement;
  startX: number;
  startY: number;
  started: boolean;
  fromIndex: number;
  pinned: boolean;
  pinnedCount: number;
  order: string[];
  /** Натуральные левые края до начала перетаскивания, без transform. */
  lefts: Map<string, number>;
  width: number;
  gap: number;
  targetIndex: number;
}

export function TabStrip() {
  const openMenu = (event: MouseEvent, tab: TabMeta) => {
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
  };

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

  /** Сдвигает соседей на ширину перетаскиваемой вкладки, освобождая место. */
  const applyNeighborOffsets = (drag: DragState, target: number) => {
    const shift = drag.width + drag.gap;
    drag.order.forEach((id, index) => {
      if (index === drag.fromIndex) return;
      const element = tabRefs.current.get(id);
      if (!element) return;
      let offset = 0;
      if (target > drag.fromIndex && index > drag.fromIndex && index <= target) {
        offset = -shift;
      } else if (target < drag.fromIndex && index >= target && index < drag.fromIndex) {
        offset = shift;
      }
      element.style.transform = offset ? `translateX(${offset}px)` : "";
    });
  };

  const beginDragCandidate = (event: PointerEvent, tab: TabMeta) => {
    if (event.button !== 0 || settlingRef.current || dragRef.current) return;
    if ((event.target as HTMLElement | null)?.closest(".tab-close")) return;

    const element = tabRefs.current.get(tab.id);
    const strip = stripRef.current;
    if (!element || !strip) return;

    const order = tabs.value.map((item) => item.id);
    const fromIndex = order.indexOf(tab.id);
    if (fromIndex < 0) return;

    const lefts = new Map<string, number>();
    order.forEach((id) => {
      const node = tabRefs.current.get(id);
      if (node) lefts.set(id, node.getBoundingClientRect().left);
    });
    const rect = element.getBoundingClientRect();
    const gap = Number.parseFloat(getComputedStyle(strip).columnGap) || 0;
    const pinnedCount = tabs.value.filter((item) => item.pinned).length;

    dragRef.current = {
      id: tab.id,
      pointerId: event.pointerId,
      element,
      strip,
      startX: event.clientX,
      startY: event.clientY,
      started: false,
      fromIndex,
      pinned: tab.pinned,
      pinnedCount,
      order,
      lefts,
      width: rect.width,
      gap,
      targetIndex: fromIndex,
    };
  };

  /** Доводит вкладку до новой позиции и только потом меняет порядок в состоянии. */
  const settleDrag = (drag: DragState, canceled: boolean) => {
    const target = canceled ? drag.fromIndex : drag.targetIndex;
    const startLeft = drag.lefts.get(drag.id);
    const targetId = drag.order[target];
    const targetLeft = targetId === undefined ? undefined : drag.lefts.get(targetId);
    const finalDx =
      target === drag.fromIndex || startLeft === undefined || targetLeft === undefined
        ? 0
        : targetLeft - startLeft;

    dragClickGuard.current = performance.now() + DRAG_CLICK_GUARD_MS;
    settlingRef.current = true;
    drag.element.classList.remove("is-dragging");
    drag.element.classList.add("is-settling");
    drag.element.style.transition = `transform ${DRAG_SETTLE_MS}ms var(--ease)`;
    drag.element.style.transform = `translateX(${finalDx}px)`;

    if (canceled) {
      drag.order.forEach((id, index) => {
        if (index === drag.fromIndex) return;
        const element = tabRefs.current.get(id);
        if (element) element.style.transform = "";
      });
    }

    const complete = () => {
      if (target === drag.fromIndex) {
        clearDragVisuals();
        return;
      }
      // Разметка переставится, а layout-effect снимет transform до отрисовки —
      // поэтому вкладка не прыгает из-под курсора в старую позицию.
      finishingRef.current = true;
      void moveTab(drag.id, target).catch((error) => {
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

      if (!drag.started) {
        if (Math.hypot(dx, dy) < DRAG_START_PX) return;
        drag.started = true;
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

      // Вкладка едет только по горизонтали и не выезжает за свою группу:
      // закреплённые остаются слева, обычные — справа.
      const groupStart = drag.pinned ? 0 : drag.pinnedCount;
      const groupEnd = drag.pinned
        ? Math.max(0, drag.pinnedCount - 1)
        : drag.order.length - 1;
      const slots: Array<{ index: number; left: number }> = [];
      for (let index = groupStart; index <= groupEnd; index += 1) {
        const left = drag.lefts.get(drag.order[index]);
        if (left !== undefined) slots.push({ index, left });
      }
      if (!slots.length) return;

      const naturalLeft = drag.lefts.get(drag.id) ?? drag.element.getBoundingClientRect().left;
      const minLeft = Math.min(...slots.map((slot) => slot.left));
      const maxLeft = Math.max(...slots.map((slot) => slot.left));
      const left = Math.min(Math.max(naturalLeft + dx, minLeft), maxLeft);
      drag.element.style.transform = `translateX(${left - naturalLeft}px)`;

      // Ближайший слот и есть новая позиция: так крайняя вкладка доезжает
      // до самого края панели, а не останавливается на полпути.
      let insertAt = groupStart;
      let best = Number.POSITIVE_INFINITY;
      slots.forEach((slot) => {
        const distance = Math.abs(slot.left - left);
        if (distance < best) {
          best = distance;
          insertAt = slot.index;
        }
      });
      drag.targetIndex = insertAt;
      applyNeighborOffsets(drag, drag.targetIndex);
    };

    const onPointerUp = (event: PointerEvent) => {
      const drag = dragRef.current;
      if (!drag || event.pointerId !== drag.pointerId) return;
      dragRef.current = null;
      try {
        if (drag.element.hasPointerCapture(event.pointerId)) {
          drag.element.releasePointerCapture(event.pointerId);
        }
      } catch {
        /* pointer уже отпущен */
      }
      if (drag.started) settleDrag(drag, false);
    };

    const onPointerCancel = (event: PointerEvent) => {
      const drag = dragRef.current;
      if (!drag || event.pointerId !== drag.pointerId) return;
      dragRef.current = null;
      if (drag.started) settleDrag(drag, true);
    };

    // Захват может пропасть без pointerup (например, вкладку убрал хром):
    // тогда перетаскивание аккуратно отменяется.
    const onLostPointerCapture = (event: PointerEvent) => {
      const drag = dragRef.current;
      if (!drag || event.pointerId !== drag.pointerId) return;
      dragRef.current = null;
      if (drag.started) settleDrag(drag, true);
    };

    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      const drag = dragRef.current;
      if (!drag?.started) return;
      event.preventDefault();
      event.stopPropagation();
      dragRef.current = null;
      try {
        if (drag.element.hasPointerCapture(drag.pointerId)) {
          drag.element.releasePointerCapture(drag.pointerId);
        }
      } catch {
        /* pointer уже отпущен */
      }
      settleDrag(drag, true);
    };

    window.addEventListener("pointermove", onPointerMove);
    window.addEventListener("pointerup", onPointerUp);
    window.addEventListener("pointercancel", onPointerCancel);
    window.addEventListener("lostpointercapture", onLostPointerCapture);
    window.addEventListener("keydown", onKeyDown, true);
    return () => {
      window.removeEventListener("pointermove", onPointerMove);
      window.removeEventListener("pointerup", onPointerUp);
      window.removeEventListener("pointercancel", onPointerCancel);
      window.removeEventListener("lostpointercapture", onLostPointerCapture);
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
  const requestClose = (id: string) => {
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
  };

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
    tabRefs.current.forEach((element, id) => current.set(id, element.offsetLeft));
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
        element.style.transform = `translateX(${delta}px)`;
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
  }, [tabLayout.value]);

  // При выборе вкладки фон меняется сразу, без фейда.
  useLayoutEffect(() => {
    if (previousActive.current === activeTabId.value) return;
    previousActive.current = activeTabId.value;
    const elements = [...tabRefs.current.values()];
    elements.forEach((element) => element.classList.add("no-color-transition"));
    const frame = requestAnimationFrame(() => {
      elements.forEach((element) => element.classList.remove("no-color-transition"));
    });
    return () => cancelAnimationFrame(frame);
  }, [activeTabId.value]);

  const scrollActiveIntoView = () => {
    const strip = stripRef.current;
    const id = activeTabId.value;
    const element = id ? tabRefs.current.get(id) : undefined;
    if (!strip || !element) return;
    const stripRect = strip.getBoundingClientRect();
    const tabRect = element.getBoundingClientRect();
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
      if (strip.scrollWidth <= strip.clientWidth) return;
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
        if (element.offsetWidth <= 84) next.add(id);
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
      <div class="tabstrip" ref={stripRef} role="tablist" aria-label="Вкладки">
        {tabs.value.map((tab) => {
          const isActive = tab.id === activeTabId.value;
          const isNarrow = narrow.has(tab.id) && !tab.pinned;
          return (
            <div
              key={tab.id}
              ref={(element) => {
                if (element) tabRefs.current.set(tab.id, element);
                else tabRefs.current.delete(tab.id);
              }}
              class={`tab${isActive ? " is-active" : ""}${tab.loading ? " is-loading" : ""}${tab.pinned ? " is-pinned" : ""}${isNarrow ? " is-narrow" : ""}${tab.private ? " is-private" : ""}${closing.has(tab.id) ? " is-closing" : ""}`}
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
                requestClose(tab.id);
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
              {!tab.pinned && <span class="tab-title">{tab.title}</span>}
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
        })}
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
