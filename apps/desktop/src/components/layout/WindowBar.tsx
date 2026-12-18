import { useEffect, useLayoutEffect, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { Copy, Minus, Square, X } from "lucide-react";
import { Tooltip } from "@/components/ui/tooltip";

/**
 * The title bar, drawn by the app where the platform's own bar is turned off
 * (Windows: tauri.windows.conf.json). It is the window's drag handle, and
 * double-clicking it maximizes, as a native bar does; minimize, maximize and
 * close sit at its end. Elsewhere the native bar stays and this renders nothing.
 */
export function WindowBar() {
  const [shown, setShown] = useState(
    () =>
      "__TAURI_INTERNALS__" in window &&
      document.documentElement.hasAttribute("data-window-bar"),
  );
  const [maximized, setMaximized] = useState(false);
  useLayoutEffect(() => {
    if (!("__TAURI_INTERNALS__" in window)) return;
    if (shown) document.documentElement.dataset.windowBar = "";
    else delete document.documentElement.dataset.windowBar;
    return () => {
      delete document.documentElement.dataset.windowBar;
    };
  }, [shown]);
  useEffect(() => {
    if (!("__TAURI_INTERNALS__" in window)) return;
    const win = getCurrentWindow();
    let active = true;
    let unlisten: (() => void) | undefined;
    const sync = () =>
      void win.isMaximized().then((value) => {
        if (active) setMaximized(value);
      });
    void win
      .isDecorated()
      .then((decorated) => {
        if (!active) return;
        if (decorated) {
          setShown(false);
          return;
        }
        setShown(true);
        sync();
        return win.onResized(sync).then((stop) => {
          if (active) unlisten = stop;
          else stop();
        });
      })
      .catch(() => {
        // No native window to ask: keep whatever bar the platform draws.
      });
    return () => {
      active = false;
      unlisten?.();
    };
  }, []);
  if (!shown) return null;
  const win = getCurrentWindow();
  return (
    <div className="window-bar" data-tauri-drag-region>
      <div className="window-controls">
        <Tooltip content="Minimize" side="bottom">
          <button
            type="button"
            aria-label="Minimize"
            onClick={() => void win.minimize()}
          >
            <Minus aria-hidden="true" />
          </button>
        </Tooltip>
        <Tooltip content={maximized ? "Restore" : "Maximize"} side="bottom">
          <button
            type="button"
            aria-label={maximized ? "Restore" : "Maximize"}
            onClick={() => void win.toggleMaximize()}
          >
            {maximized ? (
              <Copy aria-hidden="true" />
            ) : (
              <Square aria-hidden="true" />
            )}
          </button>
        </Tooltip>
        <Tooltip content="Close" side="bottom">
          <button
            type="button"
            aria-label="Close"
            data-close=""
            onClick={() => void win.close()}
          >
            <X aria-hidden="true" />
          </button>
        </Tooltip>
      </div>
    </div>
  );
}
