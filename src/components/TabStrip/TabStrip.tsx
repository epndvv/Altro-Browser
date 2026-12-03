import { useEffect, useRef, useState } from "preact/hooks";
import appIcon from "../../../app-icon-128.png";
import type { TabMeta } from "../../ipc/bridge";
import {
  activeTabId,
  addTab,
  closeTab,
  downloadsOpen,
  menuOpen,
  paletteOpen,
  selectTab,
  tabMenu,
  tabs,
} from "../../store/app";
import { Icon } from "../ui/Icon";

function isNewTab(tab: TabMeta): boolean {
  return tab.url === "lumen://newtab";
}

/** Монохромная метка вкладки: первая буква хоста вместо цветного фавикона. */
function tabMark(tab: TabMeta): string {
  try {
    const host = new URL(tab.url).hostname.replace(/^www\./, "");
    return host.charAt(0).toUpperCase() || "?";
  } catch {
    return "?";
  }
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
  const [narrow, setNarrow] = useState<Set<string>>(() => new Set());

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
  }, [tabs.value]);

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
              class={`tab${isActive ? " is-active" : ""}${tab.loading ? " is-loading" : ""}${tab.pinned ? " is-pinned" : ""}${isNarrow ? " is-narrow" : ""}`}
              role="tab"
              aria-selected={isActive}
              tabIndex={0}
              title={`${tab.title} — ${tab.url}`}
              onClick={() => void selectTab(tab.id)}
              onContextMenu={(event) => openMenu(event, tab)}
              onMouseDown={(event) => {
                // Средняя кнопка в WebView2 включает автопрокрутку.
                if (event.button === 1) event.preventDefault();
              }}
              onAuxClick={(event) => {
                if (event.button !== 1) return;
                event.preventDefault();
                void closeTab(tab.id);
              }}
              onKeyDown={(event) => {
                if (event.key === "Enter" || event.key === " ") {
                  event.preventDefault();
                  void selectTab(tab.id);
                }
              }}
            >
              <span class="tab-favicon" aria-hidden="true">
                {tab.favicon ? (
                  <img src={tab.favicon} alt="" draggable={false} />
                ) : isNewTab(tab) ? (
                  <img class="tab-app-icon" src={appIcon} alt="" draggable={false} />
                ) : tab.pinned ? (
                  <Icon name="lupin" size={12} />
                ) : (
                  tabMark(tab)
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
                    void closeTab(tab.id);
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
