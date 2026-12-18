import { getCurrentWindow } from "@tauri-apps/api/window";
import { useEffect, useState } from "preact/hooks";
import { isDesktop } from "../../ipc/bridge";
import { Icon } from "../ui/Icon";

const appWindow = isDesktop ? getCurrentWindow() : null;

export function toggleMaximizeWindow(): void {
  if (!appWindow) return;
  void appWindow.toggleMaximize();
}

export function WindowControls() {
  const [maximized, setMaximized] = useState(false);

  useEffect(() => {
    const win = appWindow;
    if (!win) return;

    let disposed = false;
    let unlisten: (() => void) | undefined;

    void (async () => {
      try {
        const initial = await win.isMaximized();
        if (disposed) return;
        setMaximized(initial);
        unlisten = await win.onResized(() => {
          void win.isMaximized().then((value) => {
            if (!disposed) setMaximized(value);
          });
        });
        if (disposed) unlisten();
      } catch {
        // Обычный браузер без Tauri: кнопки просто остаются неактивными.
      }
    })();

    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  return (
    <div class="window-controls" aria-label="Управление окном">
      <button
        class="window-control"
        type="button"
        title="Свернуть"
        aria-label="Свернуть окно"
        onClick={() => {
          if (appWindow) void appWindow.minimize();
        }}
      >
        <Icon name="minimize" size={12} />
      </button>
      <button
        class="window-control"
        type="button"
        title={maximized ? "Восстановить" : "Развернуть"}
        aria-label={maximized ? "Восстановить окно" : "Развернуть окно"}
        onClick={() => {
          const win = appWindow;
          if (!win) return;
          void win.toggleMaximize().then(() => void win.isMaximized().then(setMaximized));
        }}
      >
        <Icon name={maximized ? "restore" : "maximize"} size={12} />
      </button>
      <button
        class="window-control is-close"
        type="button"
        title="Закрыть"
        aria-label="Закрыть окно"
        onClick={() => {
          if (appWindow) void appWindow.close();
        }}
      >
        <Icon name="close" size={13} />
      </button>
    </div>
  );
}
